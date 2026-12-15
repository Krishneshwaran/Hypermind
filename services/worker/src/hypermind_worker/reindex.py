"""Rebuild the vector index from Postgres (docs/18 section 8.6, disaster recovery).

Qdrant holds only what can be derived from Postgres and the stored frames, so losing it must never mean losing data.
This re-embeds every ready item's saved passages (and frames, when file storage is available) and writes the points
again, without downloading, transcribing or describing anything a second time.

  uv run python -m hypermind_worker.reindex                       # every team
  uv run python -m hypermind_worker.reindex --team <uuid> --dry-run
  uv run python -m hypermind_worker.reindex --recreate            # drop and recreate the collections first

Needs DATABASE_URL, QDRANT_URL, QDRANT_API_KEY (a key that can write) and the same embedding settings as the worker.
Safe to run while the worker runs; items processed meanwhile are simply written twice with the same ids.
"""

from __future__ import annotations

import argparse
import logging
import os
import tempfile
from pathlib import Path

import psycopg
from psycopg.rows import dict_row
from qdrant_client import QdrantClient, models

from hypermind_worker import jobs, qdrant_setup, storage
from hypermind_worker.embeddings import Embedder, make_embedder
from hypermind_worker.extract import Part, map_document

log = logging.getLogger("hypermind.reindex")
BATCH = 64


def item_payload(item: dict) -> dict:
    """The payload every point of one item carries (the same keys `jobs.store` writes)."""
    m = item.get("source_meta") or {}
    out = {
        "team_id": str(item["team_id"]), "item_id": str(item["id"]), "item_type": item["type"], "saved_by": item["saved_by"],
        "created_ts": int(item["created_at"].timestamp()),
        "published_ts": int(item["published_at"].timestamp()) if item.get("published_at") else None,
        "creator": m.get("creator_handle") or m.get("creator") or item.get("author") or None,
        "hashtags": m.get("hashtags") or None, "has_music": m.get("has_music"), "language": m.get("language"),
    }
    return {k: v for k, v in out.items() if v is not None}


def reindex_item(conn: psycopg.Connection, qdrant: QdrantClient, embedder: Embedder, item: dict, with_images: bool) -> tuple[int, int]:
    """Re-embeds one item. Returns (passages, frames) written."""
    team, item_id = str(item["team_id"]), str(item["id"])
    rows = conn.execute(
        "SELECT id, kind::text AS kind, heading, content, start_ms, end_ms, speaker FROM chunks WHERE item_id = %s AND team_id = %s ORDER BY ord",
        (item_id, team)).fetchall()
    base = item_payload(item)
    for col in (jobs.CHUNKS, jobs.ITEMS, jobs.IMAGES):
        qdrant.delete(col, points_selector=models.FilterSelector(filter=jobs.team_filter(team, item_id)), wait=True)
    if rows:
        texts = [(r["heading"] + "\n" if r["heading"] else "") + r["content"] for r in rows]
        vecs = embedder.embed_documents(texts)
        qdrant.upsert(jobs.CHUNKS, wait=True, points=[
            models.PointStruct(id=r["id"], vector={"text": v}, payload={
                **base, "kind": r["kind"], "text": t,
                **({"start_ms": r["start_ms"]} if r["start_ms"] is not None else {}),
                **({"speaker": r["speaker"]} if r.get("speaker") else {})})
            for r, v, t in zip(rows, vecs, texts)])
        parts = [Part(r["kind"], r["content"], r["heading"]) for r in rows]
        item_vec = embedder.embed_documents([map_document(item.get("title"), item.get("note"), parts)])[0]
        qdrant.upsert(jobs.ITEMS, wait=True, points=[models.PointStruct(id=item_id, vector={"text": item_vec}, payload=base)])
    frames = 0
    if with_images:
        imgs = conn.execute("SELECT id, storage_key, frame_ms FROM images WHERE item_id = %s AND team_id = %s AND storage_key IS NOT NULL",
                            (item_id, team)).fetchall()
        with tempfile.TemporaryDirectory() as tmp:
            paths, keep = [], []
            for i in imgs:
                p = Path(tmp) / f"{i['id']}.webp"
                try:
                    storage.download(i["storage_key"], p)
                    paths.append(str(p))
                    keep.append(i)
                except Exception:  # noqa: BLE001 - a missing file loses one frame, not the item
                    log.warning("frame %s could not be read", i["id"])
            if paths:
                vecs = embedder.embed_images(paths)
                qdrant.upsert(jobs.IMAGES, wait=True, points=[
                    models.PointStruct(id=str(i["id"]), vector={"image": v}, payload={**base, "kind": "frame", "frame_ms": i["frame_ms"]})
                    for i, v in zip(keep, vecs)])
                frames = len(paths)
    return len(rows), frames


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--team")
    ap.add_argument("--dry-run", action="store_true", help="count what would be rebuilt, change nothing")
    ap.add_argument("--recreate", action="store_true", help="drop and recreate the collections first (all teams)")
    ap.add_argument("--no-images", action="store_true")
    a = ap.parse_args()
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    qdrant = QdrantClient(url=os.environ["QDRANT_URL"], api_key=os.environ["QDRANT_API_KEY"], timeout=60)
    with psycopg.connect(os.environ["DATABASE_URL"], row_factory=dict_row, autocommit=True) as conn:
        items = conn.execute(
            "SELECT * FROM items WHERE status = 'ready' AND (%s::uuid IS NULL OR team_id = %s::uuid) ORDER BY created_at", (a.team, a.team)).fetchall()
        log.info("%d ready items to rebuild", len(items))
        if a.dry_run:
            return
        if a.recreate:
            if a.team:
                raise SystemExit("--recreate drops every team's vectors; do not combine it with --team")
            for col in (jobs.CHUNKS, jobs.ITEMS, jobs.IMAGES):
                qdrant.delete_collection(col)
        for spec in qdrant_setup.COLLECTIONS:
            qdrant_setup.ensure_collection(qdrant, spec)
        embedder = make_embedder()
        done = frames = 0
        for item in items:
            try:
                n, f = reindex_item(conn, qdrant, embedder, item, with_images=storage.enabled() and not a.no_images)
                done += 1
                frames += f
            except Exception:  # noqa: BLE001 - keep going; the failures are listed at the end
                log.exception("item %s failed", item["id"])
        log.info("rebuilt %d of %d items (%d frames)", done, len(items), frames)
        if done < len(items):
            raise SystemExit(1)


if __name__ == "__main__":
    main()
