#!/usr/bin/env bash
# Local development stack for HyperMind on Linux: Postgres 16 + Qdrant 1.20.0 + migrations + collections.
# Usage: tools/local-stack.sh up | down | status       (docs/18-saas-plan.md phase 0)
# Writes nothing outside .env (git-ignored) and $HM_LOCAL_DIR. Never touches Neon or Qdrant Cloud.
set -euo pipefail
cd "$(dirname "$0")/.."
LOCAL_DIR="${HM_LOCAL_DIR:-$PWD/.local}"          # git-ignored
QDRANT_VERSION="${QDRANT_VERSION:-v1.20.0}"        # v1.20.3 needs glibc 2.43; 1.20.0 runs on Ubuntu 24.04
QDRANT_KEY="${QDRANT_KEY:-localdevkey}"
PGPASS="${PGPASS:-hm_local_dev}"

up() {
  mkdir -p "$LOCAL_DIR"
  if ! command -v pg_ctlcluster >/dev/null; then
    echo "install Postgres first: apt-get install -y postgresql" >&2; exit 1
  fi
  pg_ctlcluster 16 main start 2>/dev/null || true
  su postgres -c "psql -Atc \"select 1 from pg_roles where rolname='hm'\"" | grep -q 1 \
    || su postgres -c "psql -c \"create role hm login password '$PGPASS' superuser\""
  su postgres -c "psql -Atc \"select 1 from pg_database where datname='hypermind'\"" | grep -q 1 \
    || su postgres -c "psql -c \"create database hypermind owner hm\""
  if [ ! -x "$LOCAL_DIR/qdrant/qdrant" ]; then
    mkdir -p "$LOCAL_DIR/qdrant"
    curl -fsSL -o "$LOCAL_DIR/q.tgz" "https://github.com/qdrant/qdrant/releases/download/$QDRANT_VERSION/qdrant-x86_64-unknown-linux-gnu.tar.gz"
    tar xzf "$LOCAL_DIR/q.tgz" -C "$LOCAL_DIR/qdrant"
  fi
  if ! curl -fs -H "api-key: $QDRANT_KEY" http://127.0.0.1:6333/collections >/dev/null; then
    (cd "$LOCAL_DIR/qdrant" && QDRANT__STORAGE__STORAGE_PATH="$LOCAL_DIR/qdrant-data" QDRANT__SERVICE__API_KEY="$QDRANT_KEY" \
      QDRANT__TELEMETRY_DISABLED=true nohup ./qdrant >"$LOCAL_DIR/qdrant.log" 2>&1 &)
    for _ in $(seq 20); do curl -fs -H "api-key: $QDRANT_KEY" http://127.0.0.1:6333/collections >/dev/null && break; sleep 1; done
  fi
  [ -f .env ] || { echo ".env missing: copy .env.example and set DATABASE_URL=postgresql://hm:$PGPASS@127.0.0.1:5432/hypermind QDRANT_URL=http://127.0.0.1:6333 QDRANT_API_KEY=$QDRANT_KEY" >&2; exit 1; }
  bun --env-file=.env tools/migrate.ts
  (cd services/worker && uv run --env-file ../../.env python -m hypermind_worker.qdrant_setup)
  echo "local stack is up: postgres 5432, qdrant 6333"
}
down() { pkill -f "$LOCAL_DIR/qdrant/qdrant" 2>/dev/null || pkill -x qdrant || true; pg_ctlcluster 16 main stop || true; }
status() { pg_lsclusters; curl -s -H "api-key: $QDRANT_KEY" http://127.0.0.1:6333/collections || echo "qdrant down"; }
"${1:-status}"
