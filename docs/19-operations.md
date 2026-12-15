# 19 — Operations: running HyperMind as a service

Status: written 2026-12-15 with the code it describes. Things marked **[TESTED]** were run in the sandbox during that
run; **[NOT RUN]** means written carefully but needing a real host (the sandbox had no container runtime and could reach
no payment, email or hosting provider). Plan and phases: [18-saas-plan.md](18-saas-plan.md).

## 1. Parts and where they run

| Part | Runs as | Needs | Scales by |
|------|---------|-------|-----------|
| Web | static files + nginx (`apps/web/Dockerfile`) or Vercel / Cloudflare Pages | the API address | CDN |
| API | `services/api/Dockerfile` (Rust, one process, stateless except rate-limit counters in memory) | Postgres, Qdrant, the worker, optional S3 | more instances behind a proxy once rate limits move to Redis (below) |
| Worker | `services/worker/Dockerfile` (Python; job loop + private embed endpoint) | Postgres, Qdrant, S3, model volume (about 2 GB), CPU (GPU optional) | more workers: the queue uses `FOR UPDATE SKIP LOCKED`, so several can run |
| Postgres | Neon or any Postgres 16 | all text, accounts, billing | managed |
| Qdrant | Qdrant Cloud or the container | vectors only; **can be rebuilt from Postgres** | managed |
| Object storage | Cloudflare R2 or S3 | frames, covers, uploads, raw JSON | managed |

**Behind a proxy, set `TRUST_PROXY=1`** (and `TRUSTED_PROXY_HOPS` if a CDN sits in front of your own proxy). Without it the API sees only
the proxy's address, so the sign-up limit (8 per hour) and the failed-sign-in lockout would apply to *all* users together. With it, the
client address is taken from the right of `X-Forwarded-For` (what your own proxies saw), never from what the client claims. The provided
nginx config sets the header itself. Never expose the API's port directly to the internet when `TRUST_PROXY=1`.

Known limits of the current design (fix before running more than one API instance):
- Rate limits (sign-up, login, Ask, MCP, invitations) are in the API's memory. Two instances double the allowance.
- The membership cache (30 s) is per instance; a removal is instant only on the instance that handled it.
- `GET /v1/events` (live updates) reads the `events` table by polling; it is per connection, fine for hundreds of users.

## 2. Environments and secrets

`dev` (local stack, `tools/local-stack.sh`) → `staging` (own database, own Qdrant collections or cluster, Stripe **test**
mode, email provider in sandbox) → `production`. Never share a database or storage bucket between environments.
`QDRANT_COLLECTION_SUFFIX` lets two environments share one Qdrant cluster safely.

All settings are in `.env.example`. Production start-up refuses to run with `HYPERMIND_DEV_AUTH=1`, without
`APP_ENCRYPTION_KEY`, or with `EMAIL_PROVIDER=log` (set `HYPERMIND_ENV=production`).

**Every secret that was pasted into a chat or committed anywhere must be rotated before launch:** the Neon role password,
the Qdrant key, the R2 key pair, the ElevenLabs key, `INTERNAL_KEY`, the dev token. Rotation order: create the new value in the
provider → set it in the host's secret store → redeploy → revoke the old one.

`APP_ENCRYPTION_KEY` seals two-factor secrets. If it is lost, every account with two-factor on is locked out (recovery
codes still work). To rotate it: add `APP_ENCRYPTION_KEY_PREVIOUS`, re-seal rows in a one-off job, then drop the old key. **[NOT BUILT]**: a
re-seal job; until then do not rotate it without a maintenance window and `UPDATE users SET mfa_secret_enc=NULL, mfa_enabled_at=NULL`
for everyone (they set it up again).

## 3. First deployment checklist **[NOT RUN]**

1. Domains: `app.` (web), `api.` (API; or serve it through the web host's `/v1` rewrite, which avoids CORS), `status.`.
   DNS at Cloudflare or the registrar. Email domain: SPF, DKIM (from the email provider) and DMARC (`p=none` first, then `quarantine`).
2. Postgres: create the database, then `DATABASE_URL=... bun tools/migrate.ts`. Migrations are forward-only and additive; each runs in
   one transaction and is checksummed (an edited, already-applied file is refused). **Apply them before deploying the code that needs
   them**: the API and worker detect missing migrations and keep working with fewer features (levels in `schema.rs`).
3. Qdrant: `python -m hypermind_worker.qdrant_setup` once (creates collections and payload indexes).
4. Storage: create the bucket, a key limited to it, enable versioning, and a lifecycle rule that expires old versions after 30 days.
5. Stripe: create products and monthly prices for Pro and Team, put the price ids in `STRIPE_PRICE_PRO` / `STRIPE_PRICE_TEAM`, add the
   webhook endpoint `https://<api>/v1/billing/webhook` for `checkout.session.completed`, `customer.subscription.created|updated|deleted`,
   `invoice.payment_failed`, `invoice.paid`, copy its signing secret to `STRIPE_WEBHOOK_SECRET`, turn on the Customer Portal. Test the
   whole flow in Stripe test mode (`tools/e2e/billing.py` shows what to expect) before using live keys.
6. Email: create the Resend (or other) account, verify the domain, set `EMAIL_PROVIDER=resend`, `RESEND_API_KEY`, `EMAIL_FROM`.
   Send yourself a sign-up and a reset email.
7. Deploy worker, then API, then web. Check `GET /readyz` (200 = database, Qdrant, worker reachable).
8. Create the operator account (sign up normally, confirm the email, turn on two-factor), put its email in `ADMIN_EMAILS`, redeploy.
9. Monitoring (section 5), backups (section 4), the status page, then the closed beta.

## 4. Backups and recovery

| What | How | How often | Restore |
|------|-----|-----------|---------|
| Postgres | `tools/backup.sh` (pg_dump, custom format, sha256, optional S3 copy, pruning) **[TESTED]**; plus the provider's point-in-time recovery (Neon: check the retention of the chosen plan) | daily; before every migration | `pg_restore` into a new database, then switch `DATABASE_URL` |
| Qdrant | snapshots (also taken by `backup.sh`) **or** rebuild: `python -m hypermind_worker.reindex --recreate` **[TESTED]**: wiped and rebuilt a local index from Postgres, identical point counts (280 passages, 135 items, 10 frames) | rebuild is the recovery; snapshots only make it faster | see the command |
| Files | bucket versioning + lifecycle | continuous | restore the object version |
| Secrets | the host's secret store **and** an offline copy of `APP_ENCRYPTION_KEY` | on change | — |

**Restore drill:** `tools/restore-drill.sh` restores the newest dump into a scratch database, verifies counts and consistency and
drops it **[TESTED]**. Run it monthly and before launch. Targets (decide, **D52**): recovery point 24 h (1 h with point-in-time
recovery), recovery time 4 h.

Deleting an account removes its private data from Postgres, Qdrant and storage at once; copies in backups disappear when those
backups expire (14 days locally; state the exact period in the privacy policy).

## 5. Monitoring and alerts

`GET /metrics` (Prometheus text, `Authorization: Bearer $METRICS_TOKEN`; 404 if the variable is unset) **[TESTED]**:
`hypermind_http_requests_total{class}`, `hypermind_http_request_duration_seconds` (histogram), `hypermind_items{status}`,
`hypermind_queue_oldest_seconds`, `hypermind_items_failed_24h`, `hypermind_users`, `hypermind_subscriptions{plan,status}`.
The operator console (`/admin`) shows the same in a page, plus accounts and failed items.

Suggested alerts:

| Alert | Condition | First action |
|-------|-----------|--------------|
| API down | `/healthz` fails 2 min | check the host; roll back the last deploy |
| Not ready | `/readyz` 503 for 5 min | which of database / Qdrant / worker (the response is only a status; check each) |
| Queue stuck | `hypermind_queue_oldest_seconds > 900` for 10 min | worker down or overloaded: restart it, scale it, read its log |
| Failures rising | `hypermind_items_failed_24h` doubles | operator console → failed items: one site blocking us, or a provider key expired |
| 5xx | `rate(hypermind_http_requests_total{class="5xx"}[5m]) > 0.5/s` | read the API log (no secrets in it) |
| Latency | p95 of the histogram > 2 s for 10 min | database or Qdrant slow; check provider status |
| Payments | `hypermind_subscriptions{status="past_due"}` rising | Stripe dashboard; the owner is emailed automatically |
| Email | operator console shows "Emails not sent" > 0 | provider key or domain verification |

Add error tracking (Sentry) and uptime checks from outside the host. **[NOT BUILT]**: Sentry integration. Logs are structured, and never
contain tokens, cookies, keys or connection strings (AGENTS.md rule 4).

## 6. Runbooks

**A customer says their reel is stuck.** Operator console → accounts (find them) → failed items (message tells the reason) →
Retry. If the reason is a quota message, it is working as designed: the plan's video minutes are used up (reset date is in the
message); grant a plan for a while under "Give a plan without payment" (logged with your reason).

**Nobody can sign in.** `/readyz`; then the API log for `database` errors; Neon scales to zero and wakes in about a second.
If only one person: the lockout is 15 minutes and clears itself, or restart the API (counters are in memory).

**A person lost their phone (two-factor).** They can use a recovery code. Without one: verify identity by a channel you trust,
then `UPDATE users SET mfa_secret_enc=NULL, mfa_enabled_at=NULL, mfa_recovery_hashes='{}' WHERE lower(email)=...` and write an
`audit_log` row. Do this rarely and carefully: it is exactly what an attacker would ask for.

**Stripe webhook failing.** Stripe retries for days. Fix the cause (wrong signing secret, clock off by more than 5 minutes), then
resend the failed events from the Stripe dashboard; each event id is applied once.

**Leaked key.** Rotate it (section 2) first, investigate second. For `INTERNAL_KEY`, redeploy API and worker together.
For a leaked database password also check `audit_log` and `email_outbox` for activity you do not recognise.

**Migration.** Back up, run it on a restored copy first (`tools/restore-drill.sh` shows how), apply to production in a quiet hour,
then deploy the code. All migrations so far are additive, so an old version of the code keeps working.

**Suspected abuse (spam saves, scraping).** Per-network sign-up (8/h) and login limits exist; the plan quotas stop runaway use.
Block at the proxy (Cloudflare), suspend by granting the `free` plan with a short term, delete the account if it is abusive.

## 7. Release checklist

Tests green (`cargo test`, `uv run pytest`, `bun run build`, `tools/e2e/run_all.sh`) → migrations applied (staging, then production) →
deploy worker → API → web → `/readyz` → sign up, save, search, ask, upgrade (Stripe test mode) on staging → tag the release → watch the
dashboard for 30 minutes.
