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
