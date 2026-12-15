# Work log (autonomous run, started 2026-12-15)

Read this first. Newest entries at the bottom. Plan: [18-saas-plan.md](18-saas-plan.md). Branch: `claude/saas-build-*`.
No secrets in this file (AGENTS.md rule 4).

## Phase 0 - ground truth (done)

**Environment facts (differ from the plan's section 3):**
- Neon: the native Postgres protocol cannot cross this session's proxy; only Neon's HTTPS SQL endpoint works. So the API and
  worker cannot run against Neon from here. Runtime uses a local Postgres 16 (apt) inside the container.
- Qdrant Cloud REST works on port 443 only (not 6333); gRPC (used by the Rust API) is not reachable. Runtime uses a local
  Qdrant 1.20.0 binary (1.20.3 needs glibc 2.43; Ubuntu 24.04 has 2.39).
- Hugging Face model downloads need hosts that are not allowed (`us.aws.cdn.hf.co`, `cas-server.xethub.hf.co`, and
  possibly more). Added `EMBEDDINGS_PROVIDER=hash` (worker + API) so everything except real-model quality can be tested.
  **Needs you:** allow those hosts, then run the recall evaluation with the real models (docs/18 section 5).

**Changes:**
- `QDRANT_COLLECTION_SUFFIX` makes collection names configurable (dev/staging/test can share one cluster).
- `EMBEDDINGS_PROVIDER=hash`: deterministic stand-in embedder, refused when `HYPERMIND_ENV=production`.
- `tools/local-stack.sh up|down|status`: Postgres + Qdrant + migrations + collections.
- `.github/workflows/ci.yml`: api tests, worker tests, web build, migrations on a temp Postgres.

**Baseline (before my feature work):** API 40 tests pass; worker 128 pass, 2 skipped; web builds; migrations 0001-0008 apply
cleanly to an empty database; end to end locally: login, save text, worker processes it to `ready`, search finds it.

**Gap report (code vs docs), from running it:**
- G1 confirmed: `items` has only `created_at`; no occurred/content time.
- G2 confirmed: only email/password + dev token (`HYPERMIND_DEV_AUTH`).
- G5 confirmed: there was no CI; added.
- Qdrant collection names were hard-coded in 4 places (fixed above).

## Not touched
- Neon (deployed DB) and Qdrant Cloud: untouched so far. Nothing deleted.

## Phase 1 - time model (done)

- Migration `0009_time_model.sql`: `items.occurred_at` (when the person SAW it; backfilled from `created_at`), `occurred_precision`,
  `occurred_tz`. `published_at` stays "when the content was published" (so no separate content_at column; a correction of plan section 4.1:
  for "when did I see it", publication date is a worse guess than saved time).
- API: `GET /v1/timeline/near` (closest items to a moment, widening window labelled), `GET /v1/timeline/day` (one local day by hour,
  previous/next day with data), `GET /v1/timeline?granularity=day|month|year&tz=` (IANA zones, DST-safe), `occurred_*` on create and PATCH,
  `GET /v1/search?near=&near_days=` (soft time hint, hides nothing), bookmark import reads `ADD_DATE`, extension sends capture time
  (falls back if the server has no migration 0009). Contract in `api/openapi.yaml` (also fixed an existing YAML syntax error there).
- Web: "Time travel" page (jump to a moment, nearest memories with "5 h 30 min before", zoomable day/month/year calendar, day view by hour),
  "Seen ..." editor on the item page.
- Tests: Rust 52, worker 134; `tools/e2e/time_travel.py` (5-year seeded history, zones, edits, validation, search hint, tenant isolation).
- **Bug found and fixed (existing, serious):** the worker's job loop died permanently when a migration added a column while it ran
  ("cached plan must not change result type"); every later item stayed `queued`. Loop now reconnects and can never die. Test added.

## Phase 2 - visual recall (done, except real-model measurement)

- Migration `0010_visual_features.sql`: `images.visual_tags`, `visual_caption`.
- Worker `visual.py`: model-free tags per frame/image from pixels + OCR (dark/light screen, dominant colour, high contrast, title card,
  timer, numbers only, text heavy, code). Caption is indexed with the frame's segment text.
  **Bug found and fixed:** the OCR noise filter dropped digit-only text like `00:10:23`, i.e. exactly the countdown in your example.
- API `GET /v1/recall`: reads picture / time / kind clues out of the question ("a black screen with a countdown, about 3 months ago"),
  blends meaning + picture + time + kind with fixed additive weights, returns `interpreted` and a `why` list per result.
  First version multiplied noisy scores and ranked a code screen above the countdown; replaced by additive weights (test caught it).
- Web: Recall page with "Understood as" chips and why-chips. `tools/e2e/visual_recall.py` (real OCR, local S3) and
  `tools/eval/recall_eval.py` (top-1/top-5/MRR from a cases file; needs YOUR real memories for a meaningful number).
- Dev storage: this sandbox's proxy rejects PUT to R2, so local runs use a moto S3 server (`uvx --from "moto[server]" moto_server -p 5055`).
- **Needs you:** allow the Hugging Face hosts, then run `recall_eval.py` with real embeddings and real cases.

## Phase 3 - accounts and tenancy (done, except OAuth providers)

- Migration `0011_auth_flows.sql`; new modules `authflows.rs`, `mailer.rs`, `totp.rs`, `team_admin.rs`.
- Sign-up (`POST /v1/auth/signup`: password policy, 8 per hour per network, private "My mind" space), email verification, forgot / reset
  password (always 202, tokens hashed, one use, reset signs out every device), change password, device list + revoke, logout everywhere,
  TOTP two-factor (RFC 6238 vectors tested; secret sealed with AES-256-GCM; replay protection; 10 hashed recovery codes), login lockout per
  account AND per network, delete account (erases private spaces incl. vectors and files; refuses while you own a team others use).
- Teams: single-use hashed invitation links (7 days, optional email), member list, roles, removal with **immediate** effect (member cache
  cleared), last owner cannot leave.
- Email: provider abstraction (`EMAIL_PROVIDER=log|resend`), every message recorded in `email_outbox`; audit log table for security events.
- Production guards: the API refuses to start with `HYPERMIND_DEV_AUTH=1`, without `APP_ENCRYPTION_KEY`, or with `EMAIL_PROVIDER=log` when
  `HYPERMIND_ENV=production`. Security headers on every response (nosniff, DENY framing, no referrer, no-store).
- Web: sign-in with two-factor step, sign-up, forgot / reset, email confirmation, account & security page, team members + invitations,
  join page, unverified-email banner.
- **Tenant isolation suite** `tools/e2e/tenant_isolation.py`: walks every team-scoped endpoint in the OpenAPI file as a member of team B with
  team A's ids and header (88 probes over 73 paths). It found one real gap (`POST /items/{id}/opened` answered 204 for a foreign item; now 404).
- Not done: Google / GitHub / Apple sign-in (needs your OAuth apps; plan section 8.1), passkeys, SSO.

## Phase 4 - billing and quotas (done in code; no real Stripe account was available)

- Migration `0012_billing.sql`: `plans` (free / pro / team / business, placeholder prices and limits: D46), `subscriptions`, `usage_events`
  (also the cost ledger), `billing_events` (webhook idempotency).
- API `billing.rs`: entitlements per space, monthly quotas counted from `usage_events`, 402 `quota_exceeded` with limit / used / plan / reset
  date, enforced on saves, uploads (storage), Ask, AI-tool lookups (MCP) and invitations (open invites count as seats).
  Stripe Checkout and Customer Portal; signed webhook (HMAC, 5-minute tolerance, each event handled once) for checkout completed,
  subscription created / updated / deleted, payment failed (7-day grace, owner emailed), invoice paid. Old and new Stripe period shapes.
- Worker `usage.py`: video / audio minutes are checked before the expensive download and recorded after; vision calls recorded.
- Web: "Plan and usage" page with meters and plan cards; quota errors link to it.
- Verified with `tools/e2e/billing.py` against a local stand-in for the Stripe API with self-signed webhooks (35 checks). **Never run against
  real Stripe.** To go live: create products / prices in Stripe, set `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET`, `STRIPE_PRICE_PRO`,
  `STRIPE_PRICE_TEAM`, point the webhook at `/v1/billing/webhook`, then test in Stripe test mode first.
- `tools/e2e/run_all.sh` runs all five end-to-end suites (time_travel, visual_recall, auth_flows, tenant_isolation, billing): all pass.

## Phases 5-9 (what was built after billing)

**Product surface (phase 5):** operator console (`/admin`: health, money, accounts, failures, grant a plan without payment; never shows
content; only `ADMIN_EMAILS`, confirmed email, two-factor in production; other accounts get a 404), onboarding checklist, dated
Time travel and Recall pages, plan and usage page, account and team pages. **Accessibility:** axe-core (WCAG 2.0 to 2.2 A and AA) found
low-contrast text, 185 too-small targets and a nested control; all fixed, **0 violations on 15 pages**; phone-width layouts checked for
overflow (none). Script: `tools/e2e/a11y.js`.

**Capture (phase 6):** dated imports (`import_formats.rs`): Netscape bookmarks, Chrome and Firefox bookmark JSON, Pocket and Raindrop CSV,
YouTube watch history, Instagram saved posts; the exported times become `occurred_at`; up to 2,000 links per import; stops cleanly at the
plan limit. A server in production does not download video from social platforms unless `PLATFORM_DOWNLOADS=1` (terms-of-service risk, D49).

**Operations (phase 7):** Dockerfiles for API, worker and web (nginx), `docker-compose.yml`, `/metrics` (Prometheus, token protected),
`tools/backup.sh` + `tools/restore-drill.sh` (both run: restore passed), `reindex.py` (wiped the local vector index and rebuilt it from
Postgres: identical point counts), retention job `maintenance.py`, `docs/19-operations.md` (runbooks, alerts, checklists),
`.github/workflows/ci.yml` and `e2e.yml` (the e2e workflow has not run on GitHub yet). The API was also run against a database with only
migrations 0001-0008: no 5xx anywhere, new features answer 409 `needs_migration`.

**Compliance (phase 9):** drafts in `docs/legal/` (privacy, terms, sub-processors, retention, DPA outline, security) written from what the
code actually does; shown in the app with a "draft, not in force" banner. **Need a lawyer.**

**Sign-in with Google and GitHub:** `oauth.rs` (authorization code + PKCE; only a verified provider email links or creates; an unverified
pre-registered account is neutralised, so nobody can squat someone's address; our two-factor still applies). Tested end to end against a
provider stand-in (`tools/e2e/oauth.py`). Needs your OAuth apps to go live.

**Your deployed database (Neon) was migrated from 0006 to 0013** with `tools/migrate_http.py` (Postgres connections are blocked here; it
uses Neon's HTTPS SQL endpoint and was first proven to build a schema identical to the normal path). Before that a copy of all 1,377 rows
was taken (kept only in this session's scratch folder). After: 98 items, 682 chunks, 44 images, 3 users, 4 members, 3 teams, all unchanged;
all 98 items got `occurred_at = created_at`; the 3 existing accounts count as confirmed. Nothing was deleted.

**Not done / needs you:**
- Real model quality (Hugging Face hosts not allowed from this sandbox): run `tools/eval/recall_eval.py` with your real memories.
- Stripe, email provider, OAuth apps, hosting, domain, app stores: need your accounts. Everything is written and tested against stand-ins.
- iOS and Android apps were not touched (no Xcode; the Android SDK was not set up). They still work with the API (all changes are
  additive) but do not yet offer sign-up, two-factor, time travel or recall. See docs/18 section 9.
- Legal review; rotate every secret that was pasted into chat; choose prices and limits (D46); decide on Instagram handling (D49).
