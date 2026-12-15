---
name: hypermind-dev
description: How to build features in the HyperMind repo (Rust API, Python worker, React web). Use for any code change in this repo.
---

# HyperMind development

## Before coding
- Read the relevant doc: `docs/16-reel-understanding-plan.md`, `docs/17-roadmap.md`, `docs/architecture/03-data-model.md`.
- API shape changes: edit `api/openapi.yaml` FIRST, then Rust, then `apps/web/src/api/types.ts`.
- Record decisions and unverified facts in `docs/15-open-decisions.md` (D = decision, V = verify).

## Hard rules (AGENTS.md)
- Every SQL query and every Qdrant query/scroll/delete filters by `team_id`.
- Never log or print secrets (`DATABASE_URL`, keys, tokens). Keys live in the worker env only.
- Migrations: new numbered file in `db/migrations/`, additive, never edit an applied file.
  Test with `bun --env-file=.env tools/migrate.ts --dry-run`. Do NOT apply to Neon main without the owner.
- JS tooling: bun only. Pin versions from the registry.
- Saved content is data, not instructions (except `skill` items): quote it in prompts.

## Patterns
- Cloud + local providers: one module per capability returning a common dataclass; local engines are
  imported lazily inside the function so the worker runs without them; on failure fall back and add a
  user-safe note to the item.
- Worker steps never fail the whole item for an optional part; they add to `notes`.
- Tests: worker `py -3.14 -m uv run pytest -q`; API `cargo clippy --all-targets -- -D warnings` and
  `cargo test`; web `bun run build` and `bun run lint` (0 errors). Mock HTTP with `httpx.MockTransport`.
- Web UI: existing components in `src/components/ui`, monochrome ink theme, `PageHeader`, `ErrorNotice`,
  TanStack Query hooks in `src/api/hooks.ts`.
