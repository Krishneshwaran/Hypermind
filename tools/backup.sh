#!/usr/bin/env bash
# Backs up what cannot be rebuilt: Postgres (all text, accounts, billing). Qdrant is derived data and is rebuilt from
# Postgres (services/worker: python -m hypermind_worker.reindex), but its snapshots are taken too, to make recovery fast.
# Stored files live in object storage with its own versioning (docs/19-operations.md).
#
#   DATABASE_URL=... BACKUP_DIR=/var/backups/hypermind tools/backup.sh
# Optional: QDRANT_URL + QDRANT_API_KEY (snapshots), BACKUP_S3_URI=s3://bucket/path (copy with the aws CLI),
#           BACKUP_KEEP_DAYS=14 (older local dumps are removed).
set -euo pipefail
: "${DATABASE_URL:?set DATABASE_URL}"
DIR="${BACKUP_DIR:-./backups}"; KEEP="${BACKUP_KEEP_DAYS:-14}"
mkdir -p "$DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUT="$DIR/hypermind-$STAMP.dump"
# Custom format: compressed, restorable table by table with pg_restore. channel_binding is a libpq option psql ignores safely.
pg_dump --format=custom --no-owner --no-privileges --file "$OUT" "$DATABASE_URL"
sha256sum "$OUT" > "$OUT.sha256"
echo "postgres dump: $OUT ($(du -h "$OUT" | cut -f1))"
if [ -n "${QDRANT_URL:-}" ]; then
  for c in chunks_v1 items_v1 images_v1; do
    curl -fsS -X POST -H "api-key: ${QDRANT_API_KEY:-}" "$QDRANT_URL/collections/${c}${QDRANT_COLLECTION_SUFFIX:-}/snapshots" >/dev/null \
      && echo "qdrant snapshot requested: $c" || echo "qdrant snapshot FAILED: $c" >&2
  done
fi
if [ -n "${BACKUP_S3_URI:-}" ]; then
  aws s3 cp "$OUT" "$BACKUP_S3_URI/" && aws s3 cp "$OUT.sha256" "$BACKUP_S3_URI/"
fi
find "$DIR" -name 'hypermind-*.dump*' -mtime +"$KEEP" -delete
echo "done"
