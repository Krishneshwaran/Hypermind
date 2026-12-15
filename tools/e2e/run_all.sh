#!/usr/bin/env bash
# Runs every end-to-end suite against the local stack (docs/18 section 11). Restarts the API before each suite
# (its rate limits live in memory) with the billing stand-in settings. Needs: Postgres, Qdrant, the worker, a local
# S3 (moto) and a built API (cd services/api && cargo build), all from tools/local-stack.sh, and an account in .env:
#   HM_EMAIL / HM_PASSWORD (for time_travel and visual_recall). Exit code 1 if any suite fails.
set -uo pipefail
cd "$(dirname "$0")/../.."
set -a; [ -f ./.env ] && . ./.env; set +a   # in CI the settings come from the environment
fail=0
start_api() {
  pkill -f target/debug/hypermind-api 2>/dev/null; sleep 1
  STRIPE_SECRET_KEY=sk_test_local STRIPE_WEBHOOK_SECRET=whsec_local STRIPE_API_BASE=http://127.0.0.1:5056 \
  STRIPE_PRICE_PRO=price_pro_local STRIPE_PRICE_TEAM=price_team_local ADMIN_EMAILS=admin@hypermind.test \
  OAUTH_GOOGLE_CLIENT_ID=gid OAUTH_GOOGLE_CLIENT_SECRET=gsec OAUTH_GOOGLE_AUTH_URL=http://127.0.0.1:5057/authorize \
  OAUTH_GOOGLE_TOKEN_URL=http://127.0.0.1:5057/token OAUTH_GOOGLE_USERINFO_URL=http://127.0.0.1:5057/userinfo \
  OAUTH_GITHUB_CLIENT_ID=hid OAUTH_GITHUB_CLIENT_SECRET=hsec OAUTH_GITHUB_AUTH_URL=http://127.0.0.1:5057/authorize \
  OAUTH_GITHUB_TOKEN_URL=http://127.0.0.1:5057/token OAUTH_GITHUB_USERINFO_URL=http://127.0.0.1:5057/user OAUTH_GITHUB_EMAILS_URL=http://127.0.0.1:5057/emails \
    nohup services/api/target/debug/hypermind-api >"${HM_LOG_DIR:-/tmp}/api.log" 2>&1 &
  for _ in $(seq 40); do curl -fs localhost:8080/healthz >/dev/null && return; sleep 0.5; done
  echo "API did not start"; exit 1
}
run() { echo "== $1"; start_api; shift; "$@" || { echo "FAILED: $1"; fail=1; }; }
run time_travel      python3 tools/e2e/time_travel.py
run visual_recall    bash -c 'cd services/worker && uv run python ../../tools/e2e/visual_recall.py'
run auth_flows       python3 tools/e2e/auth_flows.py
run tenant_isolation python3 tools/e2e/tenant_isolation.py
run billing          python3 tools/e2e/billing.py
run admin            python3 tools/e2e/admin.py
run oauth            python3 tools/e2e/oauth.py
run api_tokens       python3 tools/e2e/api_tokens.py
exit $fail
