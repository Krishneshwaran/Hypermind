#!/usr/bin/env bash
# A backup nobody has restored is a hope, not a backup. This restores the newest dump into a scratch database, checks
# that it is complete, and removes the scratch database. Run it monthly and before every launch (docs/19-operations.md).
#
#   ADMIN_DATABASE_URL=postgresql://user:pw@host:5432/postgres BACKUP_DIR=./backups tools/restore-drill.sh
set -euo pipefail
: "${ADMIN_DATABASE_URL:?a connection string that may CREATE DATABASE, ending in /postgres}"
DIR="${BACKUP_DIR:-./backups}"
DUMP="$(ls -1t "$DIR"/hypermind-*.dump | head -1)"
sha256sum -c "$DUMP.sha256"
SCRATCH="hm_restore_drill_$$"
BASE="${ADMIN_DATABASE_URL%/*}"
psql "$ADMIN_DATABASE_URL" -qc "CREATE DATABASE $SCRATCH"
trap 'psql "$ADMIN_DATABASE_URL" -qc "DROP DATABASE IF EXISTS $SCRATCH" >/dev/null' EXIT
pg_restore --no-owner --no-privileges --dbname "$BASE/$SCRATCH" "$DUMP"
q() { psql "$BASE/$SCRATCH" -Atc "$1"; }
echo "migrations applied : $(q 'select count(*) from schema_migrations')"
echo "users              : $(q 'select count(*) from users')"
echo "teams              : $(q 'select count(*) from teams')"
echo "items (all)        : $(q 'select count(*) from items')"
echo "chunks             : $(q 'select count(*) from chunks')"
test "$(q 'select count(*) from schema_migrations')" -gt 0 || { echo "restore looks empty" >&2; exit 1; }
# every chunk belongs to an item that exists and to the same team: the restore is internally consistent
BAD="$(q 'select count(*) from chunks c left join items i on i.id = c.item_id and i.team_id = c.team_id where i.id is null')"
test "$BAD" = 0 || { echo "$BAD orphan chunks" >&2; exit 1; }
echo "restore drill passed: $DUMP"
