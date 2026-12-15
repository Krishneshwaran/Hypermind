# 15 — Open Decisions and Facts to Verify

Nothing in this list has been assumed in the other documents. Update each row with the
result and the date when resolved.

## 1. Decisions the team must make

| # | Decision | Options | Needed by | Owner | Result |
|---|----------|---------|-----------|-------|--------|
| D1 | LLM provider for summaries, cards, image descriptions, cluster names, classification fallback | OpenAI / Anthropic / Google / none (all LLM features off) | Hour 0 | Team | Done 2026-12-12: all four supported (OpenAI Responses API, Anthropic Messages API `anthropic-version: 2026-10-21`, Gemini `generateContent`, Ollama `/api/chat`; shapes read from each API reference that day). Keys in the worker's env only (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `OLLAMA_URL`); the team owner picks provider + model per team in web Settings (`team_settings`, migration 0007). Used by `POST /v1/ask` and the optional reel frame descriptions (`visual` chunks). Summaries, cards and cluster names still not built. |
| D2 | Demo hosting for Rust API + worker | A cloud host (e.g. Railway, Render, Fly.io) or a laptop + tunnel (e.g. Cloudflare Tunnel) | Hour 3 | C | |
| D3 | Instagram account whose cookies the worker uses | A team member's account / a dedicated test account / skip Instagram downloads | Hour 0 | Team | Decided 2026-12-03: a dedicated demo Instagram account (credentials kept by the team, not in git). |
| D4 | Apple developer account type for iOS signing (App Groups, device install) | Free personal team / paid program | Hour 0 | A | Decided 2026-12-03: **Hari's free personal Apple account**. Apple's "Supported capabilities (iOS)" table lists App Groups and Keychain sharing for free Apple Developer accounts; limits: 3 apps per device, profiles expire after 7 days (re-sign before the demo). Issue #4. |
| D5 | iOS minimum version; Android min/target SDK | — | Hour 1 | A, B | Android decided 2026-12-03: targetSdk 37 (highest API AGP 9.5 supports); compileSdk 37.2, because Compose 1.13.1 requires compiling against 37.1+ (AAR metadata check) and 37.2 is the latest stable platform in Google's SDK repository. `assembleDebug` succeeds on the setup PC. **minSdk 26**: Compose ui/foundation 1.13.1 and material3 1.5.0 (BOM 2026.12.00) declare minSdk 24 and activity-compose 1.13.0 declares 23 (read from the AAR manifests); API 26 adds `java.time` (Android reference "Added in API level 26") so no desugaring is needed; Android Studio distribution data: API 26+ = 99.1 % of devices, 24+ = 99.5 %. iOS decided 2026-12-03: **iOS 17.0** — Xcode 27 deploys to iOS 15-27 but runs/debugs only on devices with iOS 17 or later (developer.apple.com/support/xcode); Apple reports 79 % of all iPhones on iOS 26 (App Store data, 2026-06-07). |
| D6 | Android HTTP stack | OkHttp + kotlinx.serialization / Retrofit | Hour 1 | B | |
| D7 | OCR engine | RapidOCR / Tesseract (test both on 10 screenshots) | Hour 3 | D | Decided 2026-12-03: **RapidOCR 3.10.0** (pip, ONNX, no system install; read 60 and 43 text lines from two UI screenshots in about 1 s each on the setup PC). Tesseract was not compared because it needs a system binary on every worker host. |
| D8 | Whisper model size | `tiny` / `base` / `small` (measure speed vs quality on demo host) | Hour 3 | D | Decided 2026-12-03: **small** (faster-whisper 1.2.1, int8, CPU). On the setup PC a 57 s clip took 1.7 s (tiny), 3.1 s (base), 9.2 s (small); small transcribed most accurately and fits the 90 s reel target. Override with WHISPER_MODEL. |
| D9 | OpenAPI: generated from Rust (`utoipa`) or hand-written | — | Hour 0 | C | |
| D10 | Skill detection rule | Define from the team's real skill files (`ponytail.md`, `hairlineskill.md`) | Hour 1 | D | |
| D11 | Map image-only items | Option A (separate visual group) / B (SigLIP 2 for all, see 10 section 1) | Hour 9 | D | |
| D12 | Map thresholds | First run after N items (default 20); full rerun at +20 % | Hour 9 | D | |
| D13 | Upload size limit and accepted types | default 25 MB; list in 04 §3.3 | Hour 1 | C | |
| D14 | Signed URL expiry | default 15 min | Hour 3 | C | Decided 2026-12-03: 15 minutes for signed download links. |
| D15 | GitHub token for repo extraction | yes / no (low unauthenticated limits) | Hour 3 | D | |
| D16 | Row-level security in Postgres as extra protection | yes / no | Hour 3 | C | |
| D17 | Python version and worker host platform | — | Hour 0 | D | Decided 2026-12-03: **Python 3.11** (`.python-version`), `requires-python = ">=3.11,<3.15"`. All dependencies support it: onnxruntime 1.32.0 has cp311-cp314 wheels, uvicorn 0.55.0 needs >=3.11, fastembed 0.9.1 and qdrant-client 1.20.0 need >=3.10. 3.11 has security support until 2027-10-31 (endoflife.date). 3.14 also works on Linux/macOS hosts. Upgrade the setup PC from 3.11.9 to the latest 3.11.18 for security fixes. Host platform open. |
| D18 | Team member names → roles A–D | — | Hour 0 | Team | |
| D19 | Hackathon rules on scraping third-party platforms | Read the rules | Hour 0 | Team | |
| D20 | How Bazel reads npm packages when the team uses bun (2026-12-03: `apps/web` has its own `bun.lock`; no Bazel target yet) | (a) `bun install --yarn` writes `yarn.lock` and `npm_translate_lock(yarn_lock=...)` reads it (untested); (b) add `pnpm-lock.yaml` only for Bazel, bun for everything else; (c) bun only for local dev, pnpm for the web app. `aspect_rules_js` 3.6.1 has no `bun.lock` support | Hour 1 | D | Open. Team chose bun for JS tooling (R9). |
| D21 | API details missing from `04-api-spec.md`, proposed in `api/openapi.yaml` (each marked [OPEN] there) | List/detail/similar/collections/`events/ticket` response bodies; where `existing_item_id` sits in the 409 body; `X-Team-Id` is not sent to `/v1/me`, `POST /v1/teams` and `POST /v1/invites/{code}/accept` (04 and 12 say every request) | Hour 0 | C | |
| D22 | Qdrant Cloud cluster: region and account owner | Free cluster in a region near the API host (Neon is AWS us-east-2); owner keeps it active (free clusters are suspended after 1 week unused, deleted after 4 weeks) | Hour 0 | D | Cluster created 2026-12-03 in AWS **eu-central-1** (Neon is us-east-2, so API-to-Qdrant calls cross the Atlantic; check in V27). Owner not recorded. Key in use is a manage key; replace with read-only (API) and write (worker) keys |
| D23 | Evaluate EmbeddingGemma 2 (text, image, video, audio in one 768-d space, Apache-2.0) as a later replacement | Only after V28; needs PyTorch + sentence-transformers in the worker | After demo | D | |
| D24 | Reel plan (16): keep the 720p video after processing | Keep in R2 (~3-10 MB/reel; re-analysis, in-app player) / delete after processing | Phase 1 | Team | Decided 2026-12-14: delete by default; team setting `keep_video` keeps it. |
| D25 | Reel plan (16): scene detection | PySceneDetect / PyAV frame-difference check | Phase 1 | D | Decided 2026-12-14: PyAV frame difference at 4 fps (threshold 0.18) + dHash dedupe, max 30 frames, at least one per 2 s. No OpenCV needed. |
| D26 | Reel plan (16): where new reel details live | New `items` columns / one `items.source_meta` jsonb | Phase 1 | C | Decided 2026-12-14: one `items.source_meta` jsonb (migration 0008); filter fields copied to Qdrant payload. |
| D27 | Reel plan (16): README notice on Instagram terms (downloading breaks them; no public hosted downloader) | Wording | Before open-sourcing | Team | |
| D28 | Reel plan (16): segment length | Scene-based, max 10 s / fixed windows | Phase 3 | D | Decided 2026-12-14: scene-based, at most 10 s (video); speaker turn / pause, at most 60 s (audio). |
| D29 | Reel plan (16): default audio provider when both exist | ElevenLabs Scribe / local (Demucs + WhisperX + pyannote) | Phase 2 | Team | Both will be supported (2026-12-13); default open. |
| D30 | Reel plan (16): default video provider when both exist | Gemini whole-video / local Qwen3-VL or SmolVLM2 | Phase 4 | Team | Both will be supported (2026-12-13); default open. |
| D31 | Reel plan (16): part length for long videos sent to the video model | — | Phase 4 | D | |
| D32 | Reel plan (16): accepted audio file types and size limit for audio items | e.g. mp3, m4a, wav, ogg, opus; limit with D13 | Phase 5 | C | Decided 2026-12-14: audio/video up to 100 MB, other files 25 MB; types listed in api/openapi.yaml createUpload. |
| D33 | Reel plan (16): consent wording on the audio Save screen | — | Phase 5 | Team | |
| D34 | Reel plan (16): text document types to accept first | .txt / .md / .pdf / .docx | Phase 6 | C | Decided 2026-12-14: .txt, .md, .pdf (pypdf 6.21.4), .docx (python-docx 1.2.0). |
| D35 | Reel plan (16): item types for text | New `note` / `snippet` types / reuse `page` | Phase 6 | C | Decided 2026-12-14: new types `note` and `snippet` (and `audio`), migration 0008; before it they are stored as `page`. |
| D36 | Reel plan (16): edit history for notes | Keep old versions / latest only | Phase 6 | Team | Decided 2026-12-14: keep old versions (`item_edits`). |
| D37 | Reel plan (16): secrets detected in pasted text | Block saving / warn and skip indexing the secret | Phase 6 | Team | Decided 2026-12-14: block saving (422 `secret_detected`); the worker also redacts as a second line. |
| D38 | Roadmap (17): browser extension "remember pages I read" mode | Offer it (off by default) / do not offer; default never-recorded sites | R4 | Team | |
| D39 | Roadmap (17): inbound email service for the forward-to address | — | R9 | C | |
| D40 | Roadmap (17): spaced review algorithm | FSRS / SM-2 | R7 | D | Decided 2026-12-14: SM-2 (again/hard/good/easy). |
| D41 | Roadmap (17): text-to-speech provider for voice ask | Cloud / local | R8 | Team | |
| D42 | Roadmap (17): spaces data model | Item owned by a personal space, shared to teams; migrate existing team items | R1 | C | Decided 2026-12-14: a personal space is a team of one (`teams.kind = personal`); sharing copies the item into the other space, so every query stays filtered by one team_id. |
| D43 | Roadmap (17): privacy rules for automatic capture | Pause switch, indicator, excluded apps and sites | R3 | Team | |
| D44 | Roadmap (17): recap delivery | In-app only / also email | R5 | Team | |
| D45 | Roadmap (17): bookmark sources to import first | Pocket, Raindrop, YouTube Watch Later, X, Reddit | R9 | Team | |

## 2. Facts to verify hands-on (from documentation or search, not yet tested)

| # | Fact | Source type | Test | Result |
|---|------|-------------|------|--------|
| V1 | ~~Neon supports `pgvector` with HNSW indexes~~ | — | — | No longer needed: vectors moved to Qdrant (ADR 0007). Neon check done 2026-12-03: the new `0001_init.sql` (14 tables, 26 indexes, no vector columns) ran in a rolled-back transaction on PostgreSQL 18.7. |
| V2 | Neon Auth (managed Better Auth) is available on the team's plan, and its JWKS URL / issuer / audience for JWT verification | Neon docs, changelog | Sign in on web, verify JWT in Rust | Deferred 2026-12-03: sign-in is email/password in the Rust API (ADR 0009); Neon Auth not used for now. |
| V3 | A workable sign-in flow for **native** iOS and Android apps with Neon Auth | Not found in research | Prototype in hour 1 | Decision 2026-12-03: native apps sign in with **email and password** (issue #5). Still to verify: that Neon Auth's email/password sign-in can be called from native apps and how the Rust API verifies its tokens (with V2). Implemented 2026-12-03 without Neon Auth: `POST /v1/auth/login` (ADR 0009). |
| V4 | Neon object storage availability on the plan and support for pre-signed upload/download URLs | Neon changelog (5 GB on free plan was reported) | Upload + signed GET | Decided 2026-12-03: **Cloudflare R2** (S3 API, region `auto`, path-style). Worker uploads frames with boto3 1.44.18 under `hypermind/<team>/<item>/<uuid>.jpg`; the first frame is the item thumbnail. The API signs 15-minute GET links with rusty-s3 0.12.0. Verified: put/get/presigned GET/delete on the bucket, and thumbnails and frames load from signed links. |
| V5 | Neon pooled connections and `LISTEN/NOTIFY` (docs avoid relying on it) | Not confirmed | Optional | |
| V6 | `rmcp` server feature name, Streamable HTTP API, and its "Tier 3" maturity meaning | docs.rs, MCP SDK index | Minimal MCP server answering one tool from OpenCode | Done 2026-12-03: `rmcp` 3.12.1 (crates.io), feature `transport-streamable-http-server`, `StreamableHttpService` mounted on axum `/mcp`; works with the official MCP Python SDK 2.3.0 client. Tier label not re-checked. |
| V7 | OpenCode config shape (V1 `mcp` vs V2 `mcp.servers`), env var syntax, `oauth: false` | OpenCode docs | Connect to a dummy MCP server | Partly 2026-12-03: OpenCode docs read: V2 shape `mcp.servers.<name>` with `type: "remote"`, `url`, `oauth: false`, `headers` with `{env:VAR}`. Template in `tools/agent-config/opencode/`. Not yet tried inside OpenCode. |
| V8 | OpenCode reads `AGENTS.md` as rules | Not confirmed in research | Put a test rule, observe behaviour | Partly 2026-12-03: Kiro docs say AGENTS.md is always included. OpenCode not checked hands-on. |
| V9 | Kiro remote MCP server fields (`url`, `headers`) and `${VAR}` substitution | Kiro docs | Connect to a dummy MCP server | Partly 2026-12-03: Kiro docs read: remote server `url` + `headers`, `${VAR}` expansion, files `.kiro/settings/mcp.json` or `~/.kiro/settings/mcp.json`; steering front matter `inclusion: always`. Template in `tools/agent-config/kiro/`. Not yet tried inside Kiro. |
| V10 | `yt-dlp` downloads Instagram reels with a cookies file; required extra dependencies | yt-dlp issues, guides | 10 real reels | Partly 2026-12-03: without cookies yt-dlp 2026.11.23 gets "Instagram sent an empty media response" for a public reel, so a cookies file is required (D3). With cookies: not tested yet. YouTube and YouTube Shorts work without login (needs a JS runtime; `node` used). | Done 2026-12-03: with a cookies file from a logged-in demo account (browser login, cookies exported to `INSTAGRAM_COOKIES_FILE`, outside git), yt-dlp read two public reels of @instagram: caption, 4 frames with OCR, and for the 196 s reel a Whisper transcript. A 15 s music-only reel kept caption + on-screen text. |
| V11 | Reddit unauthenticated `.json` blocked (since May 2026); public API ends March 2027 | News/blog posts | Try one fetch from worker host | |
| V12 | X post pages give no useful OpenGraph without JS; X API is pay-per-read | X docs, blogs | Try one fetch | |
| V13 | Threads oEmbed works without an access token | Meta docs, WordPress ticket | Try one public post | |
| V14 | fastembed model ids for the chosen models | fastembed 0.9.1 source | Load both, embed sample | Done 2026-12-03 (fastembed 0.9.1, Windows CPU): `ibm-granite/granite-embedding-small-english-r2` 384 d and `google/siglip2-base-patch16-224` 768 d load and run; SigLIP 2 needs `PYTHONUTF8=1` on Windows. See ADR 0008 |
| V15 | Native wheels (onnxruntime, ctranslate2, numba) work under `rules_python` on the worker host | — | `bazel run //services/worker` on host | Partly 2026-12-03: on native Windows, `bazel test //services/worker:worker_test` fails importing `pydantic_core` (the .pyd loads when imported directly). Test marked incompatible on Windows; the worker runs natively with uv there (2 tests pass). Must pass on the Linux/macOS worker host. |
| V16 | iOS Share Extension with App Group + Keychain sharing builds under `rules_apple` | No current example found | Build + share on device | |
| V17 | `rules_kotlin` Compose example builds with pinned versions; `bazel mobile-install` works | rules_kotlin docs | Build example | |
| V18 | `rules_js` Vite example (`examples/vite6`) builds with pinned versions | rules_js repo | Build example | |
| V19 | Share Extension memory limit | Apple docs | Share 5 large photos | |
| V20 | ~~pgvector HNSW + `WHERE` filter recall~~ | — | — | No longer applies (Qdrant filterable HNSW, ADR 0007). Replaced by V26 |
| V21 | Transcription time of a 60 s reel on the demo host | — | Measure | Partly 2026-12-03 (setup PC, not the demo host): Whisper small 9.2 s for 57 s of audio; a 19 s Short became `ready` 41 s after saving, including download, first model load, 4 frames, OCR and vectors. |
| V22 | UMAP time for 5,000 items on the demo host | — | Measure with synthetic vectors | |
| V23 | The pinned Bazel 9.3.3 and module versions in `MODULE.bazel` resolve together | BCR, rulesets docs | `bazel mod graph` on macOS or Linux (no Bazel on the Windows setup machine) | Done 2026-12-03: `bazel mod graph` (Bazel 9.3.3 via Bazelisk) resolves all 11 pinned modules on the setup PC; Windows Application Control no longer blocks `bazel.exe`. `bazel test //services/api:api_test` passes and `bazel build //services/api:api` succeeds on Windows with Developer Mode on and `BAZEL_SH` set to Git's bash.exe (doc 11 section 2). |
| V24 | Qdrant Cloud cluster version is ≥ 1.20 (BM25 scoring on full-text index) and strict mode behaviour on our collections | Qdrant docs | `GET /` on the cluster; create collection + indexes; filter on an unindexed field must be rejected | Done 2026-12-03: server 1.20.3; collections `chunks_v1`, `images_v1`, `items_v1` and all payload indexes created by `hypermind_worker.qdrant_setup` (rerun is a no-op); strict mode rejects a filter on an unindexed field with 400 "Index required but not found". |
| V25 | Exact Query API JSON for a BM25 text prefetch combined with a dense prefetch and RRF, in Rust `qdrant-client` 1.20 | Qdrant "Full-Text Search", "Hybrid Search" docs | One hybrid query returning both kinds of hits | Done 2026-12-03 (Python qdrant-client 1.20.0): BM25 prefetch is `Prefetch(query=TextQuery(text=...), using="text")`; the payload field goes in `using`. Fused with a dense prefetch via `FusionQuery(fusion=Fusion.RRF)`; returned the expected point. Rust client syntax still to check. |
| V26 | Team filter isolation: a query with team A's filter never returns team B's points | Qdrant multitenancy docs | Two teams, same text, check results | Done 2026-12-03: two teams, identical text and vector; dense and hybrid queries with team A's filter returned only team A's point. Test points deleted. |
| V27 | Search latency from the API host: `/internal/embed` + Qdrant query + Neon lookup < 800 ms | — | Measure p50/p95 on the demo host | Measured 2026-12-03 from the setup PC (not the demo host): `GET /v1/search` mode=all median 868 ms after parallelising Qdrant and Neon calls and caching membership (was 2,643 ms). Breakdown: embed 42 ms, Qdrant about 200 ms (cluster eu-central-1), Neon about 580 ms (us-east-2; one round trip is about 264 ms from this PC). Remaining time is network distance: host the API in or near the Neon and Qdrant regions, ideally the same region (D2, D22). |
| V28 | Retrieval quality on our own content: granite-small-r2 vs bge-small, SigLIP 2 vs CLIP | Published numbers are vendor numbers (ADR 0008) | 30 real queries, count hits in top 5 | |
| V29 | ElevenLabs Scribe: diarization option, word timings, music handling, current request shape | ElevenLabs API reference | One reel with two speakers and music | |
| V30 | yt-dlp Instagram metadata actually returned: music track, location, stats, cover `thumbnail` | yt-dlp source | Print info for 5 saved reels | |
| V31 | pyannote `speaker-diarization-3.1` access flow (HF token + licence click) and licence | VoiceStudio docs, Hugging Face | Install and run on one reel | |
| V32 | Local audio stack (Demucs, WhisperX, pyannote) speed and disk on a CPU-only worker | Estimate ~1-2 min per 60 s reel, PyTorch ~2-3 GB | Time 5 reels | |
| V33 | Licences at pinned versions: WhisperX (BSD-2), Demucs (MIT), pyannote.audio (MIT) | Memory / repo pages, not pinned | Read LICENSE at the pinned tags | |
| V34 | ElevenLabs Scribe price per minute | — | Pricing page | |
| V35 | WebP quality and size for 720 px frames (target 40-80 KB) | Estimate | Encode 30 frames | |
| V36 | Qdrant payload indexes for new filters (`published_ts`, `creator`, `hashtags`, `has_music`, `language`) | Qdrant docs | Create and query | |
| V37 | Gemini video input: frame sampling rate, token cost per second, inline limits for the chosen model | Gemini API "Video understanding" docs (inline < 100 MB, short clips; timestamps) | Send 3 saved reels | |
| V38 | Qwen3-VL and SmolVLM2: hardware needs and speed on the worker host | Model cards, articles | Run one reel each | |
| V39 | Which of OpenAI, Anthropic, Ollama accept video files directly (else send key frames) | Not checked | Read each API reference | |
| V40 | Licence of the Qwen3-VL weights we would use | Not checked | Read the model card | |
| V41 | Audio file sizes and formats from iOS / Android recorders and share sheets | Not checked | Record and share on both phones | |
| V42 | Roadmap (17): automatic screenshot capture on iOS and Android, what each platform allows | Not checked | Prototype on both phones | |
| V43 | Roadmap (17): export / API access for Pocket, Raindrop, YouTube Watch Later, X bookmarks, Reddit saved | Not checked | Read each platform's docs | |

## 3. Resolved

| # | Decision | Result | Date |
|---|----------|--------|------|
| R1 | Project name | HyperMind | 2026-12-03 |
| R2 | Clients | Native iOS (Swift/SwiftUI), native Android (Kotlin/Compose), web (React/Vite/TS) | 2026-12-03 |
| R3 | Backend languages | Rust API, Python worker | 2026-12-03 |
| R4 | Database | Neon | 2026-12-03 |
| R5 | Build system | Bazel (team has Bazel experience) | 2026-12-03 |
| R6 | iOS build machine | M5 MacBook | 2026-12-03 |
| R7 | AI coding tools to support | OpenCode, Kiro | 2026-12-03 |
| R8 | Team size | 4 | 2026-12-03 |
| R9 | JavaScript/TypeScript package manager | bun (version 1.4.5 installed; latest release on 2026-12-02). Bazel integration: see D20 | 2026-12-02 |
| R10 | Neon project and database | Neon database `neondb` (PostgreSQL 18.7). Connection string kept only in the git-ignored `.env`. Connection and `0001_init.sql` dry run (rolled back) checked on 2026-12-02; no schema applied yet | 2026-12-02 |
| R11 | Vector database | Qdrant (Cloud free tier for the hackathon); Neon keeps app data and all text; pgvector not used (ADR 0007) | 2026-12-03 |
| R12 | Embedding models | Text: `ibm-granite/granite-embedding-small-english-r2` (384). Images: `google/siglip2-base-patch16-224` (768). Keyword: Qdrant BM25 on full-text index (ADR 0008) | 2026-12-03 |
| R14 | Neon schema applied | `0001_init.sql` applied to Neon `main` with `bun --env-file=.env tools/migrate.ts` (tracked in `schema_migrations`); 14 tables + tracking table | 2026-12-03 |
| R13 | Code skeletons | Rust API, Python worker, web, Android, iOS created 2026-12-03 (see each README for versions and what was built) | 2026-12-03 |

**Transcription provider (2026-12-03):** ElevenLabs Scribe (`scribe_v2`, `POST /v1/speech-to-text`) is optional via `TRANSCRIBE_PROVIDER=elevenlabs`; any error falls back to local Whisper `small` (D8). Measured on team root's Instagram reels: Scribe transcribed Tamil correctly (Whisper's Tamil was garbled) and found speech in a song reel where Whisper found none; English results were close, Scribe with punctuation and correct names. A reel took 5.6 s (v2) / 7.7 s (v3) in the API.
