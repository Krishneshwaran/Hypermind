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
