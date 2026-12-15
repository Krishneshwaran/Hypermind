"""Give frames saved before migration 0010 their visual tags (docs/18 section 5).

Reads each image row with no tags, fetches its stored frame, computes the tags and caption from the pixels and the OCR text
already in the database, and writes them back. Nothing is downloaded from the original site and no model runs.

  uv run python -m hypermind_worker.backfill_visual [--team <uuid>] [--limit 5000] [--dry-run]

Needs DATABASE_URL and the storage settings (STORAGE_*). Safe to re-run: rows that already have tags are skipped, and the
caption is also added to the frame's passage text only for items saved after 0010; run hypermind_worker.reindex afterwards if
you want older items' vectors to include the new captions.
"""

from __future__ import annotations

import argparse
import logging
import os
import tempfile
from pathlib import Path

import psycopg
from psycopg.rows import dict_row

from hypermind_worker import storage, visual

log = logging.getLogger("hypermind.backfill_visual")


def backfill(conn: psycopg.Connection, team: str | None = None, limit: int = 5000, dry_run: bool = False) -> tuple[int, int]:
    """Returns (rows updated, rows that could not be read)."""
    rows = conn.execute(
        "SELECT id, team_id, storage_key, ocr_text FROM images WHERE visual_tags = '{}' AND storage_key IS NOT NULL "
        "AND (%s::uuid IS NULL OR team_id = %s::uuid) ORDER BY id LIMIT %s", (team, team, limit)).fetchall()
    log.info("%d frames without tags", len(rows))
    done = failed = 0
    with tempfile.TemporaryDirectory() as tmp:
        for r in rows:
            path = Path(tmp) / f"{r['id']}.webp"
            try:
                storage.download(r["storage_key"], path)
                v = visual.analyze(path, r["ocr_text"] or "")
            except Exception:  # noqa: BLE001 - one unreadable frame must not stop the run
                log.warning("frame %s could not be read", r["id"])
                failed += 1
                continue
            finally:
                path.unlink(missing_ok=True)
            if not dry_run:
                conn.execute("UPDATE images SET visual_tags = %s, visual_caption = %s WHERE id = %s AND team_id = %s",
                             (v.tags, v.caption or None, r["id"], r["team_id"]))
            done += 1
    return done, failed


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--team")
    ap.add_argument("--limit", type=int, default=5000)
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args()
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    with psycopg.connect(os.environ["DATABASE_URL"], row_factory=dict_row, autocommit=True) as conn:
        done, failed = backfill(conn, a.team, a.limit, a.dry_run)
    log.info("%s %d frames, %d unreadable", "would tag" if a.dry_run else "tagged", done, failed)


if __name__ == "__main__":
    main()
