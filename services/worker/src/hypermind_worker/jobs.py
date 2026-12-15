"""Job loop: claim a queued item, extract, chunk, embed, store in Neon then Qdrant
(docs/05-ingestion.md section 1, docs/architecture/03-data-model.md sections 4 and 6)."""

from __future__ import annotations

import os
import json
import logging
import threading
import time
from dataclasses import dataclass
from datetime import datetime
from urllib.parse import urlsplit

import psycopg
from psycopg.rows import dict_row
from psycopg.types.json import Json
from qdrant_client import QdrantClient, models

from hypermind_worker.embeddings import Embedder
from hypermind_worker.extract import (
    Extracted,
    Part,
    extract_web,
    map_document,
    metadata_part,
    split_paragraphs,
    split_sections,
)
from hypermind_worker import github, maintenance, media, pipeline, social, storage, usage
from hypermind_worker.links import FetchError, classify_url, fetch, normalize_url, url_hash

log = logging.getLogger("hypermind.jobs")

# QDRANT_COLLECTION_SUFFIX lets dev, staging and test environments share one Qdrant cluster (docs/18 section 8.6).
_SUFFIX = os.environ.get("QDRANT_COLLECTION_SUFFIX", "")
CHUNKS, ITEMS, IMAGES = f"chunks_v1{_SUFFIX}", f"items_v1{_SUFFIX}", f"images_v1{_SUFFIX}"
MAX_ATTEMPTS = 3
BACKOFF = {1: "30 seconds", 2: "2 minutes"}
WEB_TYPES = {"article", "docs", "page"}
MEDIA_TYPES = {"reel", "video"}

CLAIM_SQL = """
UPDATE items SET status = 'processing', locked_at = now(), attempts = attempts + 1
WHERE id = (
  SELECT id FROM items
  WHERE (status = 'queued' AND (next_attempt_at IS NULL OR next_attempt_at <= now()))
     OR (status = 'processing' AND locked_at < now() - interval '10 minutes')
  ORDER BY created_at
  FOR UPDATE SKIP LOCKED
  LIMIT 1
)
RETURNING *
"""


class UnsupportedType(Exception):
    pass


def team_filter(team_id: str, item_id: str | None = None) -> models.Filter:
    must = [models.FieldCondition(key="team_id", match=models.MatchValue(value=team_id))]
    if item_id:
        must.append(models.FieldCondition(key="item_id", match=models.MatchValue(value=item_id)))
    return models.Filter(must=must)


def claim(conn: psycopg.Connection) -> dict | None:
    with conn.transaction():
        return conn.execute(CLAIM_SQL).fetchone()


def extract_item(conn: psycopg.Connection | None, item: dict, cfg: pipeline.TeamConfig | None = None) -> tuple[Extracted, str | None]:
    """Returns the extraction and the normalised final URL (None for text and uploads)."""
    cfg = cfg or pipeline.TeamConfig()
    if item["source_kind"] == "text":
        text = item["shared_text"] or ""
        if not text.strip():
            return Extracted("page", None, None, None, [], "failed", "The text was empty"), None
        language = (item.get("source_meta") or {}).get("language") if isinstance(item.get("source_meta"), dict) else None
        return pipeline.extract_text(text, item["type_hint"], cfg, language), None
    if item["source_kind"] == "upload":
        if conn is None or not item.get("upload_id"):
            raise UnsupportedType("Upload is missing")
        up = conn.execute("SELECT storage_key, filename, content_type FROM uploads WHERE id = %s AND team_id = %s AND completed",
                          (item["upload_id"], item["team_id"])).fetchone()
        if up is None:
            raise UnsupportedType("The uploaded file was not found")
        if not storage.enabled():
            raise UnsupportedType("File storage is not configured on the server")
        return pipeline.extract_upload(up, cfg, item.get("note")), None
    norm = item["url_normalized"] or normalize_url(item["url"])
    item_type = item["type_hint"] or classify_url(norm)
    host = urlsplit(norm).hostname or ""
    if item_type in MEDIA_TYPES or (item_type == "social_post" and host == "instagram.com"):
        # Instagram /p/ posts become reels when the post is a video (05 section 3, stage 1).
        return pipeline.extract_reel(norm, "reel" if item_type == "social_post" else item_type, cfg), norm
    if item_type == "audio":
        return pipeline.extract_audio_url(norm, cfg), norm
    if item_type == "repo":
        return github.extract_repo(norm), norm
    if item_type == "social_post" and social.is_social(norm):
        return social.extract_social(norm), norm
    if item_type is not None and item_type not in WEB_TYPES:
        raise UnsupportedType(f"Links of type '{item_type}' are not processed yet")
    res = fetch(norm)
    if "html" not in res.content_type:
        raise UnsupportedType("Only web pages are processed so far")
    html = res.body.decode("utf-8", errors="replace")
    final_norm = normalize_url(res.final_url)
    ex = extract_web(html, final_norm, item_type)
    if cfg.llm and cfg.summaries and ex.parts:
        ex = pipeline._finish(ex, cfg, ex.item_type, "\n".join(p.content for p in ex.parts)[:30_000], [ex.error] if ex.error else [])
    return ex, final_norm

def extract_skill(markdown: str) -> Extracted:
    """Skill file saved as text: one skill_section chunk per heading (05 section 4.3)."""
    sections = split_sections(markdown)
    title = next((ln.lstrip("# ").strip() for ln in markdown.splitlines() if ln.startswith("# ")), None)
    parts = [Part("skill_section", piece, heading) for heading, body in sections for piece in split_paragraphs(body)]
    if not parts and markdown.strip():
        parts = [Part("skill_section", markdown.strip())]
    return Extracted("skill", title or note_title(markdown), None, None, parts, "full" if parts else "failed")


def note_title(text: str, limit: int = 80) -> str | None:
    """Title for a text note: its first non-empty line, cut at a word boundary."""
    line = next((ln.strip() for ln in text.splitlines() if ln.strip()), "")
    if len(line) <= limit:
        return line or None
    cut = line[:limit].rsplit(" ", 1)[0]
    return (cut or line[:limit]) + "…"


# Chunk kinds that need a migration, and their stand-in on an older schema.
KIND_FALLBACK = {8: {}, 7: {"segment": "transcript", "summary": "body"},
                 6: {"segment": "transcript", "summary": "body", "visual": "body"}}
TYPE_FALLBACK = {"audio": "page", "note": "page", "snippet": "page"}


def build_parts(item: dict, ex: Extracted, domain: str | None) -> list[Part]:
    parts = list(ex.parts)
    parts.append(metadata_part(ex.title, domain, ex.author, item["tags"] or [], item["note"],
                               item["shared_text"] if item["source_kind"] != "text" else None))
    return [p for p in parts if p.content.strip()]


def qdrant_meta(ex: Extracted, published: datetime | None) -> dict:
    """Filterable reel / audio details copied to every point (docs/16 section 8, V36)."""
    m = ex.source_meta or {}
    out = {"published_ts": int(published.timestamp()) if published else None,
           "creator": (m.get("creator_handle") or m.get("creator") or ex.author or None),
           "hashtags": m.get("hashtags") or None, "has_music": m.get("has_music"), "language": m.get("language")}
    return {k: v for k, v in out.items() if v is not None}


def store(conn: psycopg.Connection, qdrant: QdrantClient, embedder: Embedder, item: dict,
          ex: Extracted, final_norm: str | None) -> int:
    team, item_id = str(item["team_id"]), str(item["id"])
    level = pipeline.schema_level(conn)
    domain = urlsplit(final_norm).hostname if final_norm else None
    parts = build_parts(item, ex, domain)
    kinds = KIND_FALLBACK.get(min(level, 8), KIND_FALLBACK[6])  # levels above 8 only add columns
    item_type = TYPE_FALLBACK.get(ex.item_type, ex.item_type) if level < 8 else ex.item_type
    chunk_vecs = embedder.embed_documents([(p.heading + "\n" if p.heading else "") + p.content for p in parts])
    item_vec = embedder.embed_documents([map_document(ex.title, item["note"], parts)])[0]
    frame_vecs = embedder.embed_images([str(f.path) for f in ex.frames])

    # Files before the database transaction: frames, cover, raw JSON, kept original.
    use_storage = storage.enabled()
    frame_keys: list[str | None] = [None] * len(ex.frames)
    cover_key = raw_key = original_key = None
    if use_storage:
        frame_keys = []
        for f in ex.frames:
            ext = f.path.suffix.lstrip(".") or "jpg"
            key = storage.new_key(team, item_id, ext)
            storage.upload(key, f.path, "image/webp" if ext == "webp" else "image/jpeg")
            frame_keys.append(key)
        if ex.cover:
            cover_key = storage.new_key(team, item_id, "webp")
            storage.upload(cover_key, ex.cover, "image/webp")
        if ex.raw:
            raw_key = storage.new_key(team, item_id, "json")
            storage.upload_bytes(raw_key, json.dumps(ex.raw, default=str, ensure_ascii=False).encode())
        if ex.keep_file:
            path, ctype = ex.keep_file
            original_key = storage.new_key(team, item_id, path.suffix.lstrip(".") or "bin")
            storage.upload(original_key, path, ctype)
    original_key = original_key or ex.original_key
    thumbnail_key = cover_key or next((k for k in frame_keys if k), None)
    published = _date(ex.published_at)
    source_meta = {**(ex.source_meta or {}), **({"raw_key": raw_key} if raw_key else {})}

    # 1. Neon rows (replace earlier chunks of this item on retry).
    with conn.transaction():
        conn.execute("DELETE FROM chunks WHERE item_id = %s AND team_id = %s", (item_id, team))
        chunk_ids = []
        for i, p in enumerate(parts):
            kind = kinds.get(p.kind, p.kind)
            if level >= 8:
                row = conn.execute(
                    "INSERT INTO chunks (item_id, team_id, ord, kind, heading, content, start_ms, end_ms, speaker) "
                    "VALUES (%s, %s, %s, %s, %s, %s, %s, %s, %s) RETURNING id",
                    (item_id, team, i, kind, p.heading, p.content, p.start_ms, p.end_ms, p.speaker)).fetchone()
            else:
                row = conn.execute(
                    "INSERT INTO chunks (item_id, team_id, ord, kind, heading, content, start_ms, end_ms) "
                    "VALUES (%s, %s, %s, %s, %s, %s, %s, %s) RETURNING id",
                    (item_id, team, i, kind, p.heading, p.content, p.start_ms, p.end_ms)).fetchone()
            chunk_ids.append(row["id"])
        old_keys = [r["storage_key"] for r in conn.execute(
            "SELECT storage_key FROM images WHERE item_id = %s AND team_id = %s AND storage_key IS NOT NULL", (item_id, team))]
        old_keys += [r["thumbnail_key"] for r in conn.execute(
            "SELECT thumbnail_key FROM items WHERE id = %s AND team_id = %s AND thumbnail_key IS NOT NULL", (item_id, team))]
        if level >= 8:
            old = conn.execute("SELECT source_meta->>'raw_key' AS k FROM items WHERE id = %s AND team_id = %s",
                               (item_id, team)).fetchone()
            old_keys += [old["k"]] if old and old["k"] else []
        conn.execute("DELETE FROM images WHERE item_id = %s AND team_id = %s", (item_id, team))
        if level >= 10:  # migration 0010: what each frame looks like (visual.py)
            image_ids = [
                str(conn.execute(
                    "INSERT INTO images (item_id, team_id, role, storage_key, frame_ms, width, height, ocr_text, description, "
                    "visual_tags, visual_caption) VALUES (%s, %s, 'frame', %s, %s, %s, %s, %s, %s, %s, %s) RETURNING id",
                    (item_id, team, key, f.frame_ms, f.width, f.height, f.ocr_text or None, f.description,
                     list(getattr(f, "visual_tags", [])), getattr(f, "visual_caption", None)),
                ).fetchone()["id"])
                for f, key in zip(ex.frames, frame_keys)
            ]
        else:
            image_ids = [
                str(conn.execute(
                    "INSERT INTO images (item_id, team_id, role, storage_key, frame_ms, width, height, ocr_text, description) "
                    "VALUES (%s, %s, 'frame', %s, %s, %s, %s, %s, %s) RETURNING id",
                    (item_id, team, key, f.frame_ms, f.width, f.height, f.ocr_text or None, f.description),
                ).fetchone()["id"])
                for f, key in zip(ex.frames, frame_keys)
            ]
        common = (item_type, ex.title, ex.author, published, domain, ex.duration_ms, thumbnail_key,
                  ex.summary, Json(ex.card) if ex.card else None)
        if level >= 8:
            conn.execute(
                """UPDATE items SET type = %s, title = %s, author = %s, published_at = %s, source_domain = %s, duration_ms = %s,
                       thumbnail_key = %s, summary = %s, card = %s, source_meta = %s, original_key = COALESCE(%s, original_key),
                       url_normalized = COALESCE(url_normalized, %s), url_hash = COALESCE(url_hash, %s)
                   WHERE id = %s AND team_id = %s""",
                (*common, Json(source_meta), original_key, final_norm, url_hash(final_norm) if final_norm else None, item_id, team))
        else:
            conn.execute(
                """UPDATE items SET type = %s, title = %s, author = %s, published_at = %s, source_domain = %s, duration_ms = %s,
                       thumbnail_key = %s, summary = %s, card = %s,
                       url_normalized = COALESCE(url_normalized, %s), url_hash = COALESCE(url_hash, %s)
                   WHERE id = %s AND team_id = %s""",
                (*common, final_norm, url_hash(final_norm) if final_norm else None, item_id, team))

    # 2. Qdrant points: delete this item's old points first, so retries never duplicate.
    base = {"team_id": team, "item_id": item_id, "item_type": item_type, "saved_by": item["saved_by"],
            "created_ts": int(item["created_at"].timestamp()), **qdrant_meta(ex, published)}
    for col in (CHUNKS, ITEMS, IMAGES):
        qdrant.delete(col, points_selector=models.FilterSelector(filter=team_filter(team, item_id)), wait=True)
    qdrant.upsert(CHUNKS, wait=True, points=[
        models.PointStruct(id=cid, vector={"text": vec},
                           payload={**base, "kind": kinds.get(p.kind, p.kind), "text": (p.heading + "\n" if p.heading else "") + p.content,
                                    **({"start_ms": p.start_ms} if p.start_ms is not None else {}),
                                    **({"speaker": p.speaker} if p.speaker else {})})
        for cid, vec, p in zip(chunk_ids, chunk_vecs, parts)
    ])
    if image_ids:
        qdrant.upsert(IMAGES, wait=True, points=[
            models.PointStruct(id=iid, vector={"image": vec}, payload={**base, "kind": "frame", "frame_ms": f.frame_ms})
            for iid, vec, f in zip(image_ids, frame_vecs, ex.frames)
        ])
    qdrant.upsert(ITEMS, wait=True, points=[models.PointStruct(id=item_id, vector={"text": item_vec}, payload=base)])

    keep = set(frame_keys) | {cover_key, raw_key, original_key}
    storage.delete([k for k in old_keys if k and k not in keep])  # files from an earlier run of this item

    # 3. Ready + event for SSE.
    with conn.transaction():
        conn.execute(
            """UPDATE items SET status = 'ready', extraction_status = %s, error = %s, indexed_at = now(),
                   processed_at = now(), updated_at = now(), locked_at = NULL, next_attempt_at = NULL
               WHERE id = %s AND team_id = %s""",
            (ex.extraction_status, ex.error, item_id, team),
        )
        conn.execute("INSERT INTO events (team_id, kind, item_id) VALUES (%s, 'item.updated', %s)", (team, item_id))
    return len(parts)

def _date(value: str | None) -> datetime | None:
    try:
        return datetime.fromisoformat(value) if value else None
    except ValueError:
        return None


def fail(conn: psycopg.Connection, item: dict, message: str, retry: bool) -> None:
    team, item_id = str(item["team_id"]), str(item["id"])
    with conn.transaction():
        if retry and item["attempts"] < MAX_ATTEMPTS:
            conn.execute(
                f"UPDATE items SET status = 'queued', locked_at = NULL, error = %s, updated_at = now(), "
                f"next_attempt_at = now() + interval '{BACKOFF[item['attempts']]}' WHERE id = %s AND team_id = %s",
                (message, item_id, team),
            )
        else:
            conn.execute(
                "UPDATE items SET status = 'failed', extraction_status = 'failed', error = %s, locked_at = NULL, "
                "updated_at = now() WHERE id = %s AND team_id = %s",
                (message, item_id, team),
            )
            conn.execute("INSERT INTO events (team_id, kind, item_id) VALUES (%s, 'item.updated', %s)", (team, item_id))


def _is_media(item: dict) -> bool:
    """Will this item need the video / audio pipeline? Decided from the link (or the upload's type) before any download."""
    url = item.get("url")
    if url:
        try:
            return classify_url(url) in MEDIA_TYPES
        except Exception:  # noqa: BLE001 - an odd link is not a reason to stop
            return False
    return False


def process_one(conn: psycopg.Connection, qdrant: QdrantClient, embedder: Embedder) -> str | None:
    """Claims and processes at most one item. Returns its id, or None if the queue is empty."""
    item = claim(conn)
    if item is None:
        return None
    item_id = str(item["id"])
    ex = None
    try:
        cfg = pipeline.team_config(conn, str(item["team_id"]))
        if _is_media(item):
            usage.check_video_minutes(conn, str(item["team_id"]))  # before the expensive download and transcription
        ex, final_norm = extract_item(conn, item, cfg)
        if ex.extraction_status == "failed":
            fail(conn, item, ex.error or "Nothing could be extracted", retry=False)
        else:
            n = store(conn, qdrant, embedder, item, ex, final_norm)
            log.info("item %s ready: %s, %d chunks, %s", item_id, ex.item_type, n, ex.extraction_status)
            if ex.duration_ms and ex.item_type in ("reel", "video", "audio"):
                usage.record(conn, str(item["team_id"]), "video_minutes", max(ex.duration_ms / 60000, 0.1), item_id,
                             item.get("saved_by"), {"type": ex.item_type})
            described = sum(1 for f in (ex.frames or []) if getattr(f, "description", None))
            if described:
                usage.record(conn, str(item["team_id"]), "vision_call", described, item_id, item.get("saved_by"))
            place_on_map(conn, qdrant, str(item["team_id"]), item_id)
    except usage.QuotaExceeded as e:
        fail(conn, item, e.user_message, retry=False)
    except UnsupportedType as e:
        fail(conn, item, str(e), retry=False)
    except FetchError as e:
        fail(conn, item, e.user_message, retry=e.retryable)
    except psycopg.errors.UniqueViolation:
        fail(conn, item, "Already saved in this team", retry=False)
    except Exception:
        log.exception("item %s failed", item_id)
        fail(conn, item, "Processing failed; will retry", retry=True)
    finally:
        if ex is not None and ex.workdir:
            media.cleanup(ex.workdir)
    return item_id


def place_on_map(conn: psycopg.Connection, qdrant: QdrantClient, team: str, item_id: str) -> None:
    """New ready item: show it on the team map right away (nearest neighbours, doc 10 section 3)."""
    from hypermind_worker import map as team_map

    try:
        placed = team_map.place_new(conn, qdrant, team, item_id)
        if placed:
            log.info("item %s placed on map: %s", item_id, placed)
    except Exception:  # the item is ready either way; the next full map run places it
        log.exception("placing item %s on the map failed", item_id)


def refresh_maps(conn: psycopg.Connection, qdrant: QdrantClient) -> None:
    from hypermind_worker import map as team_map

    for team in team_map.due(conn):
        try:
            log.info("map for team %s: %s", team, team_map.run(conn, qdrant, team))
        except Exception:  # a failed map must not stop ingestion
            log.exception("map for team %s failed", team)


def run_forever(database_url: str, qdrant: QdrantClient, embedder: Embedder, stop: threading.Event,
                poll_seconds: float = 2.0) -> None:
    from hypermind_worker import knowledge, qdrant_setup

    try:
        created = qdrant_setup.ensure_indexes(qdrant)  # additive, idempotent (V36)
        if created:
            log.info("created Qdrant payload indexes: %s", created)
    except Exception:  # noqa: BLE001 - filters work without indexes, only slower
        log.warning("could not check Qdrant payload indexes", exc_info=True)
    last_knowledge = 0.0
    last_maintenance = 0.0
    while not stop.is_set():
        try:
            with psycopg.connect(database_url, row_factory=dict_row, autocommit=True) as conn:
                last_map_check = 0.0
                while not stop.is_set():
                    if process_one(conn, qdrant, embedder) is None:
                        # Queue empty: at most once a minute, refresh maps that are due (doc 10 section 4).
                        if time.time() - last_map_check > 60:
                            last_map_check = time.time()
                            refresh_maps(conn, qdrant)
                        # Housekeeping of personal data (retention), hourly.
                        if time.time() - last_maintenance > 3600:
                            last_maintenance = time.time()
                            maintenance.run(conn)
                        # Topic pages, recaps, review cards (docs/17), at most every 15 minutes.
                        if time.time() - last_knowledge > knowledge.CHECK_EVERY_S:
                            last_knowledge = time.time()
                            knowledge.run(conn)
                        stop.wait(poll_seconds)
        except psycopg.Error:
            # Connection lost, or the schema changed under a cached plan (a migration added a column while this
            # connection was open: "cached plan must not change result type"). A fresh connection fixes both.
            log.exception("database error in the job loop; reconnecting")
            stop.wait(5)
        except Exception:  # noqa: BLE001 - the job loop must never die; a dead loop leaves every item queued forever
            log.exception("unexpected error in the job loop; restarting it")
            stop.wait(10)
