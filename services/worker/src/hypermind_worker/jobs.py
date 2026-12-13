"""Job loop: claim a queued item, extract, chunk, embed, store in Neon then Qdrant
(docs/05-ingestion.md section 1, docs/architecture/03-data-model.md sections 4 and 6)."""

from __future__ import annotations

import logging
import threading
import time
from dataclasses import dataclass
from datetime import datetime
from urllib.parse import urlsplit

import psycopg
from psycopg.rows import dict_row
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
from hypermind_worker import github, llm, media, social, storage
from hypermind_worker.links import FetchError, classify_url, fetch, normalize_url, url_hash

log = logging.getLogger("hypermind.jobs")

CHUNKS, ITEMS, IMAGES = "chunks_v1", "items_v1", "images_v1"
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


@dataclass
class VisionSetting:
    """The team's choice in Settings: describe reel frames with this provider and model."""
    provider: str
    model: str


def team_vision(conn: psycopg.Connection, team_id: str) -> VisionSetting | None:
    """Frame descriptions are on only if the team enabled them and picked a provider and model."""
    try:
        row = conn.execute(
            "SELECT llm_provider, llm_model FROM team_settings "
            "WHERE team_id = %s AND frame_descriptions AND llm_provider IS NOT NULL AND llm_model IS NOT NULL",
            (team_id,),
        ).fetchone()
    except psycopg.errors.UndefinedTable:  # migration 0007 not applied yet
        return None
    return VisionSetting(row["llm_provider"], row["llm_model"]) if row else None


def describe_frames(frames: list, caption: str | None, vision: VisionSetting, notes: list[str]) -> int:
    """Fills `frame.description` for each frame. A failing provider never fails the item: the
    first error stops further calls and is noted on the item. Returns how many were described."""
    done = 0
    for f in frames:
        try:
            f.description = llm.describe_frame(vision.provider, vision.model, f.path, caption)
            done += 1
        except llm.LlmError as e:
            notes.append(f"Frame descriptions skipped: {e}")
            break
        except Exception:
            log.exception("describing frame %s failed", f.path.name)
            notes.append("Frame descriptions skipped after an error")
            break
    return done


def team_filter(team_id: str, item_id: str | None = None) -> models.Filter:
    must = [models.FieldCondition(key="team_id", match=models.MatchValue(value=team_id))]
    if item_id:
        must.append(models.FieldCondition(key="item_id", match=models.MatchValue(value=item_id)))
    return models.Filter(must=must)


def claim(conn: psycopg.Connection) -> dict | None:
    with conn.transaction():
        return conn.execute(CLAIM_SQL).fetchone()


def extract_item(item: dict, vision: VisionSetting | None = None) -> tuple[Extracted, str | None]:
    """Returns the extraction and the normalised final URL (None for text-only items)."""
    if item["source_kind"] == "text":
        text = item["shared_text"] or ""
        if item["type_hint"] == "skill":
            return extract_skill(text), None
        return Extracted("page", note_title(text), None, None, [], "full" if text else "failed"), None
    if item["source_kind"] != "url":
        raise UnsupportedType("Uploaded files are not processed yet")
    norm = item["url_normalized"] or normalize_url(item["url"])
    item_type = item["type_hint"] or classify_url(norm)
    host = urlsplit(norm).hostname or ""
    if item_type in MEDIA_TYPES or (item_type == "social_post" and host == "instagram.com"):
        # Instagram /p/ posts become reels when the post is a video (05 section 3, stage 1).
        return extract_media(norm, "reel" if item_type == "social_post" else item_type, vision), norm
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
    return extract_web(html, final_norm, item_type), final_norm


def extract_media(url: str, item_type: str, vision: VisionSetting | None = None) -> Extracted:
    """Reel or video: caption, transcript windows with timestamps, OCR of frames (05 sections 4.4-4.5),
    and, when the team turned it on in Settings, a vision-model description of each frame."""
    try:
        m, workdir = media.fetch_media(url, item_type)
    except media.MediaError as e:
        if e.retryable:
            raise FetchError(e.user_message, retryable=True) from e
        # Keep what the share gave us (shared text, note) in the metadata chunk: partial, not failed.
        return Extracted(item_type, None, None, None, [], "partial", e.user_message)
    if not m.has_video:
        item_type = "social_post"  # an Instagram photo post, not a reel
    window = media.VIDEO_WINDOW_S if item_type == "video" else media.REEL_WINDOW_S
    parts: list[Part] = []
    if m.description and m.description.strip():
        parts += [Part("caption", c) for c in split_paragraphs(m.description.strip())]
    parts += [Part("transcript", w.text, None, w.start_ms, w.end_ms) for w in media.windows(m.cues, window)]
    seen: set[str] = set()
    for f in m.frames:  # one OCR chunk per frame, repeated on-screen text only once
        text = f.ocr_text.strip()
        if sum(ch.isalpha() for ch in text) >= 3 and text not in seen:  # skip noise like "000000"
            seen.add(text)
            parts.append(Part("ocr", text, None, f.frame_ms, f.frame_ms))
    notes = list(m.notes)
    described = describe_frames(m.frames, m.description, vision, notes) if vision else 0
    parts += [Part("visual", f.description, None, f.frame_ms, f.frame_ms) for f in m.frames if f.description]
    spoken_or_shown = bool(m.cues) or bool(seen) or described > 0
    status = "full" if spoken_or_shown and m.description else ("partial" if parts or m.title else "failed")
    if not m.cues and item_type == "reel":
        notes.append("No speech found in this reel; using caption and on-screen text")
    date = f"{m.upload_date[:4]}-{m.upload_date[4:6]}-{m.upload_date[6:]}" if m.upload_date and len(m.upload_date) == 8 else None
    # Instagram titles are generic ("Video by <account>"); the caption's first line says more.
    title = m.title
    if (not title or title.lower().startswith(("video by ", "post by "))) and m.description:
        title = note_title(m.description) or title
    return Extracted(item_type, title, m.uploader, date, parts, status, "; ".join(notes) or None,
                     int(m.duration_s * 1000) if m.duration_s else None, m.frames, workdir)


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


def build_parts(item: dict, ex: Extracted, domain: str | None) -> list[Part]:
    parts = list(ex.parts)
    if item["source_kind"] == "text" and item["shared_text"] and ex.item_type != "skill":
        parts = [Part("body", item["shared_text"])]
    parts.append(metadata_part(ex.title, domain, ex.author, item["tags"] or [], item["note"], item["shared_text"]))
    return [p for p in parts if p.content.strip()]


def store(conn: psycopg.Connection, qdrant: QdrantClient, embedder: Embedder, item: dict,
          ex: Extracted, final_norm: str | None) -> int:
    team, item_id = str(item["team_id"]), str(item["id"])
    domain = urlsplit(final_norm).hostname if final_norm else None
    parts = build_parts(item, ex, domain)
    chunk_vecs = embedder.embed_documents([(p.heading + "\n" if p.heading else "") + p.content for p in parts])
    item_vec = embedder.embed_documents([map_document(ex.title, item["note"], parts)])[0]
    frame_vecs = embedder.embed_images([str(f.path) for f in ex.frames])
    # Upload frames before the database transaction; the first frame is also the thumbnail.
    frame_keys: list[str | None] = [None] * len(ex.frames)
    if ex.frames and storage.enabled():
        frame_keys = [storage.new_key(team, item_id) for _ in ex.frames]
        for f, key in zip(ex.frames, frame_keys):
            storage.upload(key, f.path)
    thumbnail_key = frame_keys[0] if frame_keys else None

    # 1. Neon rows (replace earlier chunks of this item on retry).
    with conn.transaction():
        conn.execute("DELETE FROM chunks WHERE item_id = %s AND team_id = %s", (item_id, team))
        chunk_ids = [
            conn.execute(
                "INSERT INTO chunks (item_id, team_id, ord, kind, heading, content, start_ms, end_ms) "
                "VALUES (%s, %s, %s, %s, %s, %s, %s, %s) RETURNING id",
                (item_id, team, i, p.kind, p.heading, p.content, p.start_ms, p.end_ms),
            ).fetchone()["id"]
            for i, p in enumerate(parts)
        ]
        # Frames: OCR text + vector always; the JPEG goes to object storage when configured (V4).
        old_keys = [r["storage_key"] for r in conn.execute(
            "SELECT storage_key FROM images WHERE item_id = %s AND team_id = %s AND storage_key IS NOT NULL", (item_id, team))]
        old_keys += [r["thumbnail_key"] for r in conn.execute(
            "SELECT thumbnail_key FROM items WHERE id = %s AND team_id = %s AND thumbnail_key IS NOT NULL", (item_id, team))]
        conn.execute("DELETE FROM images WHERE item_id = %s AND team_id = %s", (item_id, team))
        image_ids = [
            str(conn.execute(
                "INSERT INTO images (item_id, team_id, role, storage_key, frame_ms, width, height, ocr_text, description) "
                "VALUES (%s, %s, 'frame', %s, %s, %s, %s, %s, %s) RETURNING id",
                (item_id, team, key, f.frame_ms, f.width, f.height, f.ocr_text or None, f.description),
            ).fetchone()["id"])
            for f, key in zip(ex.frames, frame_keys)
        ]
        conn.execute(
            """UPDATE items SET type = %s, title = %s, author = %s, published_at = %s, source_domain = %s, duration_ms = %s, thumbnail_key = %s,
                   url_normalized = COALESCE(url_normalized, %s),
                   url_hash = COALESCE(url_hash, %s)
               WHERE id = %s AND team_id = %s""",
            (ex.item_type, ex.title, ex.author, _date(ex.published_at), domain, ex.duration_ms, thumbnail_key,
             final_norm, url_hash(final_norm) if final_norm else None, item_id, team),
        )

    # 2. Qdrant points: delete this item's old points first, so retries never duplicate.
    base = {"team_id": team, "item_id": item_id, "item_type": ex.item_type, "saved_by": item["saved_by"],
            "created_ts": int(item["created_at"].timestamp())}
    for col in (CHUNKS, ITEMS, IMAGES):
        qdrant.delete(col, points_selector=models.FilterSelector(filter=team_filter(team, item_id)), wait=True)
    qdrant.upsert(CHUNKS, wait=True, points=[
        models.PointStruct(id=cid, vector={"text": vec},
                           payload={**base, "kind": p.kind, "text": (p.heading + "\n" if p.heading else "") + p.content,
                                    **({"start_ms": p.start_ms} if p.start_ms is not None else {})})
        for cid, vec, p in zip(chunk_ids, chunk_vecs, parts)
    ])
    if image_ids:
        qdrant.upsert(IMAGES, wait=True, points=[
            models.PointStruct(id=iid, vector={"image": vec}, payload={**base, "kind": "frame", "frame_ms": f.frame_ms})
            for iid, vec, f in zip(image_ids, frame_vecs, ex.frames)
        ])
    qdrant.upsert(ITEMS, wait=True, points=[models.PointStruct(id=item_id, vector={"text": item_vec}, payload=base)])

    storage.delete([k for k in old_keys if k not in frame_keys])  # files from an earlier run of this item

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


def process_one(conn: psycopg.Connection, qdrant: QdrantClient, embedder: Embedder) -> str | None:
    """Claims and processes at most one item. Returns its id, or None if the queue is empty."""
    item = claim(conn)
    if item is None:
        return None
    item_id = str(item["id"])
    ex = None
    try:
        ex, final_norm = extract_item(item, team_vision(conn, str(item["team_id"])))
        if ex.extraction_status == "failed":
            fail(conn, item, ex.error or "Nothing could be extracted", retry=False)
        else:
            n = store(conn, qdrant, embedder, item, ex, final_norm)
            log.info("item %s ready: %s, %d chunks, %s", item_id, ex.item_type, n, ex.extraction_status)
            place_on_map(conn, qdrant, str(item["team_id"]), item_id)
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
                        stop.wait(poll_seconds)
        except psycopg.OperationalError:
            log.exception("database connection lost; reconnecting")
            stop.wait(5)
