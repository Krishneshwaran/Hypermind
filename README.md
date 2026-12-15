# HyperMind

> Shared team memory for AI coding tools: save it once, look it up over MCP instead of guessing.

🏆 **1st place, Niral Open 24-hour Hackathon (2026).**

Teams lose useful knowledge in chats and bookmarks: a reel that explains a pattern, a docs page, a UI reference, a skill file. HyperMind lets anyone on the team save these from their phone or the web. A worker extracts the content, embeds it into a vector database, and AI coding tools (OpenCode, Kiro) look it up over **MCP** before they write code.

## What works today

- **Save from anywhere.** iOS app with a Share Extension, Android app with a share intent, and a web app. Save links, notes and tags; duplicates are detected per team.
- **Extraction pipeline.** A Python worker turns each item into searchable text:
  - articles, docs and pages with trafilatura, keeping code blocks and heading structure;
  - reels and videos with yt-dlp, faster-whisper transcription (or ElevenLabs Scribe) and frame capture;
  - Instagram posts, GitHub repositories and OCR on images.
- **Hybrid search.** Dense vectors plus BM25 in Qdrant, merged with reciprocal-rank fusion, with image search over SigLIP 2 embeddings. Every query is scoped to the caller's team.
- **Ask (RAG answers).** Ask a question in the web app; HyperMind searches the team's items and the chosen model answers from them with numbered sources. OpenAI, Anthropic, Google Gemini and Ollama are supported; the team owner picks the provider and model in Settings, and can turn on AI descriptions of reel frames.
- **Full reel understanding** (branch `upgrade/knowledge-pipeline`, [docs/16](docs/16-reel-understanding-plan.md)). Scene frames, on-screen text, speech with speakers (ElevenLabs or local WhisperX), whole-video understanding (Gemini or a local model), all joined into a searchable timeline with a summary card. Audio recordings, notes, snippets and documents are saved the same way.
- **A mind of everything you see** ([docs/17](docs/17-roadmap.md)). Private "My mind" space, timeline by day, people pages, AI topic pages and recaps, resurfacing, spaced review, Ask output modes, export, forget, bookmark import and a browser extension ([`apps/extension`](apps/extension/README.md)).
- **MCP server for AI agents.** Seven tools: `ground`, `find_skill`, `find_docs`, `find_references`, `search`, `get_item` and `save`, served over Streamable HTTP with per-developer tokens.
- **Live updates.** Server-sent events tell the apps when an item becomes ready.
- **Knowledge map.** Saved items are laid out as a map of related topics.

## Architecture

```text
 iOS / Android / Web apps          AI coding tools (OpenCode, Kiro)
            │ REST + SSE                     │ MCP (Streamable HTTP)
            ▼                                ▼
      ┌────────────────────────────────────────────┐
      │  Rust API (Axum, sqlx, rmcp)               │
      │  auth · items · search · map · MCP · SSE   │
      └───────┬───────────────────────┬────────────┘
              │                       │ /internal/embed
        Neon Postgres           ┌─────▼──────────────────────────┐
     (items, chunks, teams) ◄───┤ Python worker (FastAPI)        │
              ▲                 │ job loop · extractors ·        │
              │                 │ Whisper · OCR · fastembed      │
          Qdrant  ◄─────────────┤ (granite text, SigLIP 2 images)│
     (vectors, read-only        └────────────────────────────────┘
      key for the API)
```

## Repository layout

| Path | Contents |
|---|---|
| [`services/api/`](services/api/README.md) | Rust API: Axum REST, SSE and the MCP server |
| [`services/worker/`](services/worker/README.md) | Python worker: job loop, extractors, embeddings, map job |
| [`apps/ios/`](apps/ios/README.md) | SwiftUI app and Share Extension |
| [`apps/android/`](apps/android/README.md) | Kotlin + Jetpack Compose app with share intent |
| [`apps/web/`](apps/web/README.md) | React + Vite + TypeScript web app |
| [`api/openapi.yaml`](api/openapi.yaml) | API contract |
| [`db/migrations/`](db/migrations/) | Postgres schema |
| [`docs/`](docs/README.md) | Product, ingestion, MCP and app specs; [architecture](docs/architecture/README.md) and decision records |

## Tech stack

- **API:** Rust, Axum, Tokio, sqlx, rmcp (MCP), qdrant-client
- **Worker:** Python 3.11, FastAPI, fastembed, faster-whisper, yt-dlp, trafilatura, PyAV
- **Data:** Neon Postgres, Qdrant Cloud, Cloudflare R2 (optional, for frames and thumbnails)
- **Apps:** SwiftUI, Kotlin/Jetpack Compose, React + Vite + Tailwind CSS
- **Build:** Bazel (bzlmod), bun, uv, Cargo

## Getting started

Copy `.env.example` to `.env` and fill it in (`.env` is git-ignored). You need a Neon database, a Qdrant cluster and a long random `INTERNAL_KEY`.

```sh
# 1. Worker (127.0.0.1:8081)
cd services/worker
uv sync
uv run --env-file ../../.env python -m hypermind_worker.qdrant_setup   # once
uv run --env-file ../../.env hypermind-worker

# 2. API (127.0.0.1:8080)
cd services/api
cargo run

# 3. Web app (http://127.0.0.1:3000)
cd apps/web
bun install
bun run dev
```

The mobile apps are covered in [`apps/ios/`](apps/ios/README.md) and [`apps/android/`](apps/android/README.md). To connect an AI coding tool over MCP, see [docs/06-mcp-and-agents.md](docs/06-mcp-and-agents.md).

### Tests

```sh
cd services/api && cargo test                 # 81 unit tests
cd services/worker && uv run pytest           # 142 tests
cd apps/web && bun run build                  # type check + build

# End to end, against a real local stack (Postgres, Qdrant, the worker, a local S3, the API):
tools/local-stack.sh up                        # Linux: Postgres 16 + Qdrant + migrations (see the script for what it needs)
tools/e2e/run_all.sh                           # time travel, visual recall, accounts, tenant isolation, billing, admin, OAuth, API tokens
```

## Status

Working end to end in development and covered by tests: saving, extraction, hybrid search, MCP tools, the web app, accounts and
teams, billing (against a stand-in), operations tooling. Since 2026-12-15 the product also has:

- **Time travel**: every item knows when you *saw* it, not only when you saved it; jump to any date and time, zoom years to hours.
- **Recall**: find something from a vague memory ("a black screen with a countdown, about 3 months ago"); each result says why.
- **Accounts for strangers**: sign-up, email confirmation, password reset, two-factor, Google and GitHub sign-in, devices, teams and invitations, delete-my-account.
- **Plans and quotas**: Free / Pro / Team / Business, Stripe checkout and portal, monthly limits with clear 402 answers.
- **Operations**: operator console, metrics, backups with a tested restore, index rebuild from Postgres, Docker files, runbooks.
- **Imports** with original dates (bookmarks, Pocket, Raindrop, YouTube history, Instagram saved posts) and a REST API for integrations (personal tokens).
- A public landing page, accessibility checked (0 axe violations on 15 pages), legal drafts.

Read [docs/work-log.md](docs/work-log.md) first: it lists what was built, how each part was tested, and what still needs a person
(real payment, email, OAuth and hosting accounts; real-model measurement; a lawyer; the iOS and Android apps).
The plan behind it is [docs/18-saas-plan.md](docs/18-saas-plan.md); running it is [docs/19-operations.md](docs/19-operations.md).

Open items are tracked in [docs/15-open-decisions.md](docs/15-open-decisions.md).

## License

Apache License 2.0. See [`LICENSE`](LICENSE).
