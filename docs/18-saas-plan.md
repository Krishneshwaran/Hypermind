# 18 — Plan: from hackathon project to a sellable SaaS "second brain"

Status: **plan written 2026-12-15; phases 0-5 and most of 6-7 were then built and tested the same night: see [work-log.md](work-log.md) for what exists, how it was verified and what still needs a person.** Goal: take HyperMind from "works end to
end in development" (README status) to a product that can be sold as a subscription service, and do it
in phases that each end with something tested.

Conventions as in [README](README.md): **[OPEN]** = not decided, **[VERIFY]** = from general knowledge or
docs, not tested. New open items are numbered D46+ and listed in section 15. Nothing here contains a real
credential; only variable names appear (AGENTS.md rule 4).

## 1. The product in one page

**Promise:** everything a person has seen, heard, read or written is kept, understood and findable by
*vague memory* and by *time*, on every device.

Three things make it different from a bookmark app, and the plan protects all three:

| Pillar | What the user can do | Example |
|--------|----------------------|---------|
| **Everything is a vector** | Text, images, frames, audio and notes live in one searchable space, linked to each other | A reel's frames, speech, on-screen text and caption are one memory |
| **Visual recall** | Find something from a fuzzy picture in your head | "Black screen with a countdown", months after seeing a product-launch reel |
| **Time travel** | Go to any date and time and see what you were doing, or the nearest thing to it | "February 13, 2023, about 10 a.m." five years later |

Positioning: *a private second brain you can ask, browse by time, and plug into your AI tools* (the MCP
server stays; it is a strong reason for developers to pay).

Who pays:

| Segment | Why | Plan idea [OPEN D46] |
|---------|-----|----------------------|
| Individuals (students, creators, researchers) | Personal memory, recall | Free + Pro |
| Developers and small dev teams | Shared knowledge grounding AI coding tools (today's strength) | Team |
| Companies | Admin, SSO, audit, data residency | Business / Enterprise (later) |

## 2. Where we are (from the docs and the code, 2026-12-15)

Built and documented: save from iOS / Android / web / extension; extraction for links, reels, audio,
text, documents; hybrid search (dense + BM25 + RRF) and image search (SigLIP 2); Ask (RAG) with four LLM
providers; MCP server with seven tools; SSE live updates; knowledge map; personal spaces; timeline view;
fuzzy recall; topic pages and recaps; spaced review; export, forget, bookmark import; email/password login.

Sizes: Rust API about 6,600 lines (`services/api/src`), Python worker about 3,900 lines, 8 migrations.

Honest gaps for a paid product (found by reading the docs and file list; **[VERIFY]** each against code
in Phase 0):

| # | Gap | Why it blocks selling |
|---|-----|-----------------------|
| G1 | **No "when it happened" time.** Items have `created_at` (when saved) only; the roadmap's timeline groups by it. A reel seen in 2023 and saved today lands in 2026. | Breaks the core promise (pillar 3) |
| G2 | Sign-in is email/password with dev tokens "until production sign-in"; no email verification, reset, social login or MFA listed | Cannot open to strangers |
| G3 | No billing, plans, quotas or usage metering | Cannot charge |
| G4 | Uploads from the apps, map screen and token screens unfinished (README status) | Visible holes |
| G5 | No CI (`.github/` absent), no end-to-end or recall-quality tests; worker has unit tests only | Cannot ship safely |
| G6 | Hosting undecided (D2); worker runs on a developer PC (Windows paths in `.env`) | No production deployment |
| G7 | Capture is manual (share/save). "Everything you consume" needs automatic and bulk capture | Core vision gap |
| G8 | No observability, backups plan, status page, admin or support tools | Cannot operate |
| G9 | Privacy and legal: Instagram downloading breaks its terms (D27); no privacy policy, DPA, retention rules, deletion SLA | Legal risk before first sale |
| G10 | Local models written but not installed; migrations 0007/0008 not confirmed applied on the shared DB | Unknown runtime state |
| G11 | iOS code cannot be built or tested outside a Mac with Xcode | Needs the owner's Mac |

## 3. Environment and access (what is actually available)

Findings from this session on 2026-12-15:

| Resource | State | Consequence |
|----------|-------|-------------|
| GitHub repo | Cloned with push access at `/home/user/hypermind` | Work goes on `claude/*` branches; no PR unless asked |
| Neon Postgres | **Host blocked** by this session's network allowlist | Cannot reach the shared database from here |
| Qdrant Cloud | **Host blocked** | Same |
| ElevenLabs API | **Host blocked** | Cloud transcription cannot run here; local Whisper path can |
| Cloudflare R2 | Host reachable | Object storage can be tested |
| Toolchain | cargo, bun, uv, python3, psql, docker, java present | A full **local stack** is possible: Postgres + Qdrant in Docker, worker, API, web |

Decision [OPEN D47]: either (a) the owner allows the three hosts in the session's environment settings
(read_documentation topic `environment.network`), or (b) development and tests run on the **local stack**
and only a final, owner-approved step touches Neon and Qdrant Cloud. Default if nothing changes: **(b)**.
It is also the better practice: migrations are rehearsed on a throwaway database first (AGENTS.md rule 7).

Credentials handling:
- The `.env` values were pasted into chat. Treat them as **exposed**. Before the first paying customer,
  rotate every one: Neon role password, Qdrant API key, R2 access key, ElevenLabs key, `INTERNAL_KEY`,
  dev token. Production gets its own values in the host's secret store, never in git.
- `.env` is git-ignored (`.gitignore`); this plan never copies a value into the repo or a log.
- The Instagram cookie file stays on the worker host only (D3).

"Vessel name server" in the request is unclear; I read it as **hosting and DNS** (for example Vercel for
the web app plus nameservers for the product domain). Section 9 covers hosting and DNS; please confirm.

## 4. Time model: the core new capability (fixes G1)

### 4.1 Two clocks, never mixed

| Clock | Meaning | Source |
|-------|---------|--------|
| `saved_at` | When it entered HyperMind | Server time (today's `created_at`) |
| `occurred_at` | When the person **saw, heard, wrote or did** it | See 4.2 |
| `content_at` | When the content itself was published (reel upload time, article date) | Source metadata (already in `source_meta`) |

Search by time uses `occurred_at`, falling back to `content_at`, then `saved_at`. Every item keeps all
three and shows which one it used ("seen about Feb 2023, estimated").

### 4.2 Where `occurred_at` comes from (in order of trust)

1. **Capture time on device**, sent by the app/extension with the save (the moment the user shared it).
2. **Imports** carry their own times: bookmark exports, photo EXIF, screenshot file times, chat export
   timestamps, calendar events, YouTube/Instagram watch history exports.
3. **User edit**: "I saw this in March 2023" (a date picker plus free text such as "summer 2022").
4. **Estimate**: `content_at`, then `saved_at`, flagged `occurred_precision = 'estimated'`.

Each value stores `occurred_at timestamptz`, `occurred_precision` (`minute | hour | day | month | year |
estimated`) and the user's **time zone name** at capture (a bare UTC time cannot answer "10 a.m." for
someone who travelled).

### 4.3 Time-travel queries

| Query | Behaviour |
|-------|-----------|
| "What was I doing on Feb 13, 2023 around 10 a.m.?" | Items within a window that widens until it has results: ±30 min, ±3 h, same day, ±3 days; each hop is labelled so the user sees "nothing at 10:00, nearest is 9:12 the same day" |
| "Nearest to this date" | Return the closest items before and after, with the gap shown |
| Combined with meaning | "that countdown reel, around March 2023" = vector score boosted by time closeness, not a hard filter (a wrong guess of a month must not hide the answer) |
| Day view | One scrollable day: hour bands, items, places, calendar events, photos |
| Zoom | Year → month → day → hour, with counts, like a calendar heat map |

Implementation notes: migration `0009_time_model.sql` adds the columns and an index
`(team_id, occurred_at)`; Qdrant payload gets `occurred_ts` (integer, range index) next to `created_ts`
(03-data-model §4); API gets `GET /v1/timeline?at=&window=` and a `near` mode; `openapi.yaml` changes first
(AGENTS.md rule 3). Existing items are backfilled: `occurred_at = coalesce(content_at, created_at)`,
precision `estimated`.

### 4.4 Lifelogging inputs that make the timeline rich [OPEN D48]

Calendar (Google, Apple, Outlook), photo library metadata, location history, browsing history (extension,
opt-in), phone screenshots, wearable/Health summaries. Each is optional, off by default, and has its own
consent switch (section 10). They give "what was I doing" even when nothing was saved.

## 5. Visual recall (pillar 2)

Today: SigLIP 2 image vectors (768-d), OCR, optional AI description, fuzzy recall via scene
segments (17 §4.2). The countdown example needs more than "an image index exists":

| Need | Plan |
|------|------|
| Describe what is *shown*, not only said | Always store a short visual caption per kept frame (cloud vision model, or local SmolVLM2 / Qwen3-VL), plus colour/brightness tags ("black background", "large white numerals") |
| Match vague, low-detail memories | Hybrid of image-text vectors, caption text and OCR; query rewriting (the model expands "black screen with countdown" into "dark frame, timer, digits, launch") |
| Rank by "looks like" and "is about" together | Late fusion of frame hits and transcript/caption hits per item, then rerank |
| Show *why* it matched | Result card shows the matching frame, the matched words and the time in the reel |
| **Measure it** | Build a **recall test set** (Phase 2): 100+ real memories written the way a person would describe them, each with the item it should find. Track top-1, top-5 and mean rank per release. No change to ranking ships without this number |
| Cost | Cache captions; run vision only on kept frames (≤30 per reel); local-only mode for privacy plans |

## 6. Capture everything (G7)

Order of value for effort; all share one ingest API and the worker queue.

| Priority | Channel | Notes |
|----------|---------|-------|
| 1 | Share sheet (iOS, Android), web save, browser extension | Exists; finish uploads (G4) |
| 2 | **Bulk import**: Instagram "download your information", YouTube/Google Takeout, X archive, Reddit saved, Pocket/Raindrop, Notion/Obsidian/Apple Notes | Legal and reliable: the user exports their own data. Preferred over scraping |
| 3 | Forward-to email, WhatsApp/Telegram export files | Inbound addresses exist (0008) |
| 4 | Screenshot and photo inbox (desktop watcher, Android folder watcher, iOS Shortcut) | V42 |
| 5 | Meeting/voice capture with consent | Audio stack exists |
| 6 | Opt-in passive browsing capture | Off by default, block list, pause, indicator (D38, D43) |
| 7 | Public API + Zapier/Make + webhooks | Lets others build capture |

Instagram downloading by the server (yt-dlp with a cookie file) is a terms-of-service and account-ban risk
and cannot be a core, sold feature [OPEN D27/D49]. Safer product path: user-side capture (their own
share action, their own export), the post's public metadata and cover image, and the user's own screen
recording or upload. Legal review is a gate in Phase 9.

## 7. Known difficulties and how the plan answers them

Compiled from general knowledge of second-brain / lifelogging / bookmark products; **[VERIFY]** with fresh
research (competitor reviews, forums) at the start of Phase 1, and add findings here.

| Difficulty people report | Plan |
|--------------------------|------|
| "I save but never look again" | Resurface, recaps, spaced review (built); weekly digest email; notification preferences |
| Capture friction kills the habit | Share sheet, extension, bulk import, automatic channels (section 6) |
| Search returns noise as the pile grows | Recall test set, reranking, filters, "why this matched" |
| Cannot find by vague memory | Section 5, "did you mean" clarifying questions |
| Privacy fear of a "record of my life" | Section 10: private by default, local-only mode, encryption, export, real deletion |
| Platform blocks, link rot, deleted posts | Store text, frames and cover at save time; archive copy (D24); mark items "source gone" |
| Cost of AI per item | Quotas per plan, caching, cheap-model-first routing, local options, cost dashboard (section 8) |
| Slow processing | Queue priorities (small items first), progress shown, retries with backoff (exists) |
| Vendor lock-in worries | Full export in open formats (exists); public API |
| Wrong or invented AI answers | Always cite sources; Ask refuses when no support is found; OCR beats model text where they differ (16 §4) |
| Time guesses wrong | Section 4: precision and "estimated" labels, easy correction |
| Duplicates and clutter | Dedup per space (exists); near-duplicate detection by vector |
| Multi-device sync conflicts | Server is the source of truth; edits are versioned (`item_edits`) |

## 8. SaaS foundations

### 8.1 Accounts and auth (G2)

- Email + password with **email verification, password reset, session list and revoke**, rate-limited
  login, argon2id (exists), breach-password check [VERIFY provider].
- **Sign in with Apple** (required on iOS if other social logins are offered), Google, GitHub.
- TOTP/passkey MFA; recovery codes.
- Remove `HYPERMIND_DEV_AUTH`; the API must refuse to start with it unless bound to loopback (already
  stated in 12 §1) and never in the production build.
- Decision [OPEN D50]: keep own auth (ADR 0009) or move to a managed provider (Neon Auth, Clerk, WorkOS,
  Auth0). Managed buys SSO/SCIM later; own auth is cheaper. Default: keep own auth for launch, design
  user ids so a later migration is possible.
- Transactional email provider (Resend, Postmark or SES) with SPF/DKIM/DMARC on the product domain.

### 8.2 Tenancy and data model

- Keep "personal space = team of one" (D42). Add `organizations` only when Business needs it.
- Every query still filters by `team_id` (AGENTS.md rule 2). Add a **cross-tenant test suite** that
  tries to read other teams' items through every endpoint, MCP tool and Qdrant path, run in CI.
- Postgres row-level security as defence in depth (D16): decide in Phase 3.
- Qdrant: one collection with a tenant index on `team_id` (ADR 0007), per-plan limits on points.

### 8.3 Billing (G3) [OPEN D46]

- **Stripe**: Checkout, Customer Portal, subscriptions, trials, coupons, tax (Stripe Tax), invoices.
  For India-based sellers, check Stripe availability and Razorpay as an alternative [VERIFY].
- Tables: `plans`, `subscriptions`, `usage_events`, `invoices` mirror; webhook endpoint with signature
  check and idempotency; entitlements read from the DB, never from the client.
- Metered quantities: items saved per month, storage GB, video/audio minutes processed, Ask questions,
  vision-caption calls, MCP calls. Soft limit warns, hard limit blocks with a clear message and upgrade link.
- Dunning (failed payment) emails, grace period, downgrade rules (data kept read-only, never deleted
  without notice).
- Hypothesis for plans (numbers to be set after cost measurement in 8.5):

| Plan | For | Includes |
|------|-----|----------|
| Free | Try it | Small item and storage cap, no video understanding, community support |
| Pro | Individuals | Higher caps, reels/audio/video, time travel, Ask, export, extension |
| Team | Dev teams | Shared spaces, MCP tokens, member management, higher caps |
| Business | Companies | SSO, audit log, retention rules, region choice, SLA |

### 8.4 Product surface for operating a business

- Onboarding checklist (save first item, install extension, connect phone), sample data, empty states.
- Settings: profile, plan and invoices, data and privacy, connected sources, notifications, API tokens.
- Admin console (internal): user lookup, plan override, job queue health, failed items, abuse flags,
  impersonation with audit trail.
- In-app help, feedback button, changelog, status page, support inbox.
- Referral/affiliate later.

### 8.5 Cost control (decides pricing)

Measure per processed item: CPU/GPU seconds, storage, LLM and vision tokens, ElevenLabs minutes, embedding
time. Put a cost counter on every job (`usage_events`). Target gross margin per plan [OPEN D51]. Worker
tiers: cheap local models by default, cloud models for paying plans, queue priority by plan.

### 8.6 Reliability and operations (G8)

| Area | Plan |
|------|------|
| Environments | `dev` (local Docker), `staging`, `production`; separate databases, Qdrant collections, buckets, keys |
| CI/CD | GitHub Actions: lint, `cargo test`, `pytest`, web typecheck + tests, migration dry-run on a temp DB, cross-tenant tests, recall test set (nightly); deploy on merge to `main` after checks; `main` stays buildable (AGENTS.md rule 10) |
| Migrations | Forward-only, reviewed, rehearsed on a restored copy of staging; the Neon `main` branch changes only with the owner's approval (rule 7); use Neon branches for previews |
| Backups | Postgres point-in-time recovery (Neon retention [VERIFY]); R2 versioning/lifecycle; Qdrant snapshots, plus the rule "Qdrant can be rebuilt from Postgres" kept true and **tested** with a rebuild script |
| Observability | Structured logs without secrets, metrics (queue depth, job time, error rate, search latency p50/p95), tracing, error tracking (Sentry [VERIFY]), uptime checks, alerts to a phone |
| Limits | Per-user and per-IP rate limits (exists for MCP), request size caps, job concurrency caps, SSRF guard (exists) |
| Load and failure tests | 100k items per user, 1k concurrent searches, worker crash mid-job, Qdrant down, Postgres failover |
| Disaster recovery | Written runbook, restore drill before launch, RPO/RTO targets [OPEN D52] |

### 8.7 Hosting and DNS (G6) [OPEN D2, D53]

| Part | Candidate | Notes |
|------|-----------|-------|
| Web app (static React build) | Vercel, Cloudflare Pages or Netlify | Custom domain, previews per branch |
| Rust API | Fly.io, Railway, Render or a VPS container | Needs long-lived SSE and MCP streaming connections; check each host's idle timeout [VERIFY] |
| Python worker | Container with CPU (GPU later for local video models) on a separate small autoscaled pool | Not on a laptop |
| Postgres | Neon (current) | Check plan limits and region |
| Vectors | Qdrant Cloud, region near the API | Paid tier before launch (free clusters are suspended when idle, D22) |
| Files | Cloudflare R2 (current) | Signed URLs, lifecycle rules |
| DNS | Registrar nameservers pointed at Cloudflare or the host; `app.`, `api.`, `mcp.`, `status.`, `docs.` | Needs the owner's domain |
| TLS, WAF | Host-provided TLS; Cloudflare in front for DDoS and bot rules | |

## 9. Clients and design (G4, G11)

- **Design system** for web, iOS and Android: tokens (colour, type, spacing), light and dark, one
  component library, accessibility (WCAG 2.2 AA), keyboard navigation, reduced motion.
- **Web** (main product): onboarding, library, item page (frames, transcript with click-to-seek, related),
  **Time Travel** view (section 4.3), search with filters and "why it matched", Ask, map (finish G4),
  settings, billing, admin. Responsive; installable PWA.
- **iOS / Android**: finish uploads, library, search, time travel, offline-tolerant share queue. Store
  requirements: Apple Developer Program, Google Play developer account, privacy labels, account deletion
  in app, review notes with a demo account [VERIFY current rules]. **iOS can only be built and tested on
  the owner's Mac;** Android is buildable here if the SDK downloads work [VERIFY].
- **Browser extension**: Chrome Web Store, Firefox, Edge listings; minimal permissions; clear privacy text.
- **Desktop watcher** (screenshots, folders) later.
- Marketing site with the demo, pricing, docs, changelog, legal pages.

## 10. Security, privacy and legal

**Security (extends 12-security.md):**
- Threat model written and reviewed; dependency and secret scanning in CI; container image scanning.
- Encryption in transit everywhere; at rest by provider; **field-level encryption** for notes and
  extracted text as an option [OPEN D54]. End-to-end encryption conflicts with server-side search and
  AI; offer it only as a separate "local-only vault" mode, explained honestly.
- Prompt-injection rules for saved content stay (12 §4); add output filtering for MCP and Ask.
- Pen test or a structured self-review before launch; responsible-disclosure page.
- Secrets: host secret store, rotation schedule (Qdrant keys expire, 90 days), no secrets in logs.

**Privacy and compliance** (the product records a person's life, so this is a feature, not paperwork):
- Private by default; sharing is explicit; per-source consent switches (section 4.4).
- Real deletion: item, chunks, Qdrant points, R2 files, backups on a stated schedule; "delete my account"
  in app and web; export everything (exists).
- Documents: Privacy Policy, Terms, DPA, sub-processor list (Neon, Qdrant, R2, LLM and speech vendors),
  cookie notice. Compliance targets by market [OPEN D55]: GDPR (EU), DPDP Act (India), CCPA (US).
  SOC 2 later for Business. [VERIFY] with a lawyer; I cannot give legal advice.
- Recording other people (audio) needs consent wording (D33).
- Third-party content and copyright: store derivatives for the owner's private use; takedown process.
- Platform terms: Instagram and others (D27, D49). Prefer user exports and official sharing.
- Minors: age gate (13+/16+ by region) [VERIFY].

## 11. Quality and testing

| Layer | Plan |
|-------|------|
| Unit | Existing worker tests (9 files); add Rust tests per module |
| API contract | Generate clients from `openapi.yaml`; contract tests |
| Integration | Local stack in Docker: save → process → search → Ask → MCP → timeline, for text, article, audio, reel fixtures |
| Tenant isolation | Dedicated suite (8.2) |
| Recall quality | Recall test set (section 5), tracked per commit |
| Time model | Property tests: window widening, time zones, DST, precision labels |
| Web | Component tests, end-to-end with Playwright (installed here) |
| Mobile | Compose UI tests, XCUITest on the owner's Mac |
| Performance | Load tests (8.6) |
| Accessibility | Automated checks plus manual keyboard pass |

## 12. Phases, with exit criteria

Each phase ends with tests green, docs updated, and an entry in the work log (section 13). "Me" = work I can
do autonomously in this session; "You" = needs the owner.

| Phase | Work | Exit criterion | Me / You |
|-------|------|----------------|----------|
| **0 Ground truth** | Local Docker stack (Postgres, Qdrant), apply migrations 0001-0008, run the worker and API, run all existing tests, write a code-vs-docs gap report, set up CI | Fresh clone runs end to end locally with one command; gap report committed | Me; You decide D47 |
| **1 Time model** | Section 4: migration 0009, worker sets `occurred_*`, API timeline and `near` queries, web Time Travel view, backfill | Seeded 5-year dataset: "Feb 13 2023, 10 a.m." returns the nearest items with labelled gaps | Me |
| **2 Visual recall** | Section 5: captions, query expansion, fusion, recall test set (needs real examples from you) | Recall test set exists with baseline numbers; countdown example found in top 5 | Me; You supply memories and sample reels |
| **3 Auth and tenancy** | 8.1, 8.2: verification, reset, OAuth, MFA, remove dev auth, isolation suite, rate limits | Cross-tenant suite green; strangers can sign up safely | Me; You create OAuth apps |
| **4 Billing and quotas** | 8.3, 8.5 in Stripe test mode, usage metering, plan limits, webhooks | A test customer upgrades, hits a limit, downgrades | Me; You create the Stripe account |
| **5 Web product** | Design system, onboarding, settings, billing UI, admin, finish map and token screens, uploads | Usability pass on every screen; accessibility checks | Me |
| **6 Capture expansion** | Bulk imports, forward email, Zapier/API, extension polish | At least three importers working on sample exports | Me |
| **7 Ops** | 8.6, 8.7: staging and production deploys, backups and restore drill, monitoring, status page | Staging runs from CI; restore drill passed | Me writes; You provide hosting accounts and domain |
| **8 Mobile** | Finish Android and iOS features, store assets | Android build tested here if possible; iOS built by you on the Mac | Me (code); You (Xcode, stores) |
| **9 Compliance and launch** | Legal documents (draft for a lawyer), privacy and security review, key rotation, pricing finalised, closed beta | Beta users on production; no open critical issue | You and a lawyer; Me drafts |

Suggested order for an overnight run: **0 → 1 → 2 → 3**, because they change the core data and security and
everything else builds on them. 4-5 follow if time remains.

## 13. How the autonomous work is run

- Branch `claude/<topic>-<timestamp>`; small commits; pushes at least after every phase step; **no merge to
  `main` and no PR unless you ask**.
- Work log `docs/work-log.md`: what changed, why, what was tested, what failed, what is left. It is the
  first thing to read in the morning.
- Order inside a phase: write the design change (OpenAPI/migration) → implement → test → document.
- Review rounds: after each phase, a self-review pass (correctness, security, simplicity) before moving on;
  findings are fixed or logged.
- **Hard limits:** no destructive change to shared data; no migration on the shared Neon `main` branch; no
  real payments; no outbound email to real people; no publishing to app stores; secrets never written to
  the repo or logs; I stop and log a question if blocked rather than guessing.
- If the container is reclaimed, only pushed work survives, so commit and push often.

## 14. What I need from you

| Item | Needed by | Why |
|------|-----------|-----|
| Allow Neon, Qdrant Cloud and ElevenLabs hosts, **or** accept local-only dev (D47) | Phase 0 | Network allowlist blocks them today |
| Confirm "vessel name server" = hosting/DNS and name the domain you own | Phase 7 | Section 8.7 |
| 10-20 real examples of "things I remember vaguely" and the reels/pages they refer to | Phase 2 | Recall test set |
| Target markets and currency (India, global?) | Phase 4, 9 | Billing provider, compliance |
| Accounts: Stripe (test mode), OAuth apps, email provider, hosting, domain | Phases 3, 4, 7 | Integrations |
| A Mac session for iOS builds and App Store submission | Phase 8 | Xcode only runs there |
| Lawyer review of privacy policy and terms | Phase 9 | Legal |
| Rotate the pasted credentials | Before launch | They appeared in chat |

## 15. New open items

| # | Item |
|---|------|
| D46 | Plans, prices and limits per plan |
| D47 | Dev data: allow cloud hosts in this session, or local Docker stack only |
| D48 | Which lifelogging sources first (calendar, photos, location, browsing, health) |
| D49 | Product stance on Instagram and other platform downloads |
| D50 | Own auth versus managed auth provider |
| D51 | Target gross margin per plan; cheap-model-first routing rules |
| D52 | Recovery point and recovery time targets |
| D53 | Hosting platform per component and region |
| D54 | Field-level encryption option; whether to offer a local-only vault |
| D55 | Compliance targets by market; data residency promises |
| V44 | Stripe or Razorpay availability and tax handling for the seller's country |
| V45 | Current App Store and Play Store rules for apps that capture personal data |
| V46 | SSE and MCP streaming limits on each candidate host |
| V47 | Neon retention and branching limits on the chosen plan |
