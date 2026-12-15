# Next steps for the owner

Written at the end of the autonomous run of 2026-12-15. Everything below needs a person, an account, or a decision. In order of
what unblocks the most. Detail for each is in [work-log.md](work-log.md), [18-saas-plan.md](18-saas-plan.md) and
[19-operations.md](19-operations.md).

## 1. Look at it (30 minutes)

1. Branch `claude/saas-build-1797363241` on GitHub has everything (about 45 commits); `main` is untouched. Read `docs/work-log.md`, then
   open a pull request when you are happy (nothing was opened for you).
2. Run it: `tools/local-stack.sh up` needs Linux; on your machine the normal way (README "Getting started") works, plus `bun tools/migrate.ts`.
   Then `tools/e2e/run_all.sh` (Linux/macOS shell) runs the eight end-to-end suites.
3. Open the web app: landing page `/`, then sign up, **Time travel**, **Recall**, **Plan and usage**, **Account & security**.

## 2. Your deployed database is already on migration 0013

It was migrated from 0006 on 2026-12-15 (data intact, counts verified). If you run an older copy of the code against it, nothing breaks
(all changes are additive). Your 44 existing frames have no picture tags yet: on your own machine run
`cd services/worker && uv run python -m hypermind_worker.backfill_visual` and then `python -m hypermind_worker.reindex`.

## 3. Rotate every secret that was pasted into the chat

Neon role password, Qdrant API key, R2 key pair, ElevenLabs key, `INTERNAL_KEY`, the dev token. They were visible in a conversation and
in this sandbox's shell. Order: create the new value, set it where the service reads it, redeploy, revoke the old one.

## 4. Measure real recall quality

This sandbox could not reach Hugging Face, so the vector part ran with a stand-in (`EMBEDDINGS_PROVIDER=hash`) and the picture, time and
kind clues did the work. With the real models: write 20 or more real memories (how *you* would describe it, and what it really was) in
`tools/eval/recall_cases.example.jsonl` format, run `tools/eval/recall_eval.py`, and tune `W_*` in `services/api/src/recall.rs` only if
the numbers say so. Without a number, do not change the ranking.

## 5. Make it sellable (accounts only you can create)

| Need | Where it plugs in | Doc |
|------|-------------------|-----|
| Stripe account (test mode first) | `STRIPE_*` settings, webhook `/v1/billing/webhook` | 19 section 3 step 5 |
| Email provider (Resend or other) + your domain's SPF/DKIM/DMARC | `EMAIL_PROVIDER=resend`, `RESEND_API_KEY`, `EMAIL_FROM` | 19 step 6 |
| Google and GitHub OAuth apps | `OAUTH_GOOGLE_*`, `OAUTH_GITHUB_*`, redirect `{APP_URL}/auth/callback/{provider}` | `.env.example` |
| Hosting for API, worker, web, and a domain (you mentioned Vercel and name servers) | Dockerfiles, `docker-compose.yml`, nginx config | 19 sections 1 and 3 |
| Prices and limits | `plans` table (placeholders: $9 and $29) | decision D46 |
| Operator account | sign up, confirm, turn on two-factor, put the email in `ADMIN_EMAILS` | 19 step 8 |

## 6. Legal (before a single stranger signs up)

`docs/legal/` has drafts written from what the code does. A lawyer must review the privacy policy, terms, DPA outline and the
sub-processor list for your country and your customers' countries (EU, UK, India's DPDP Act, US states). Decide **D49**: whether the
server may download video from social platforms (it is off by default in production, because those sites' terms forbid it).

## 7. Mobile apps

Not touched: they need Xcode (iOS) and the Android toolchain. They still work with the API (all changes are additive) but have no
sign-up, two-factor, Time travel or Recall screens, and they do not yet send the time you saw something. Plan: docs/18 section 9.
When you build them, regenerate the clients from `api/openapi.yaml` (it is current, with 76 paths).

## 8. Decisions waiting for you

D46 plans and prices · D47 dev data (done: local stack) · D49 platform downloads · D50 keep own auth (done) or move to a provider ·
D52 recovery targets · D53 hosting · D54 encryption options · D55 compliance targets. Full table: docs/18 section 15.
