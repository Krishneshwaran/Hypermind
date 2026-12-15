# HyperMind — Product and Implementation Docs

This folder holds the product, pipeline, client and delivery documents. The system
architecture (components, stack, data model, API, visualizer maths, Bazel, security and
decision records) is in [`architecture/`](architecture/README.md). The problem
statement is in [`problem-statement/`](problem-statement/).

| # | Document | What it answers |
|---|----------|-----------------|
| 00 | [Overview](00-overview.md) | What we are building, for whom, and what it is not |
| 05 | [Ingestion pipeline](05-ingestion.md) | Link classification, extractors, job states |
| 06 | [MCP and AI agents](06-mcp-and-agents.md) | MCP tools, OpenCode and Kiro setup, rule files |
| 07 | [iOS app](07-ios-app.md) | SwiftUI screens, Share Extension |
| 08 | [Android app](08-android-app.md) | Compose screens, share intent |
| 09 | [Web app](09-web-app.md) | React screens, map visualizer UI |
| 13 | [Team plan](13-team-plan.md) | 15-hour timeline, ownership, checkpoints |
| 14 | [Demo script](14-demo-script.md) | The "without vs with HyperMind" demo |
| 15 | [Open decisions](15-open-decisions.md) | Everything not yet decided or verified |
| 16 | [Reel understanding plan](16-reel-understanding-plan.md) | Upgrade plan: capture everything in a reel, cloud + local audio and video models, audio items, timeline storage |
| 17 | [Roadmap](17-roadmap.md) | "A mind of everything I see": capture, recall, resurfacing, using knowledge, privacy; priorities P1-P4 |
| 18 | [SaaS plan](18-saas-plan.md) | From hackathon project to a sellable SaaS: time model, visual recall, accounts, billing, operations, privacy, phases |
| 19 | [Operations](19-operations.md) | Deploying and running it: parts, environments, backups and restore drill, monitoring, alerts, runbooks, release checklist |
| — | [Legal drafts](legal/README.md) | Privacy policy, terms, sub-processors, retention, DPA outline, security: drafts for a lawyer |
| — | [Work log](work-log.md) | What the autonomous run of 2026-12-15 built, tested and left open |
| — | [Ideation (LaTeX)](ideation/ideation.tex) · [PDF](ideation/ideation.pdf) | Everything ideated 12-14 Dec 2026: Ask, map, reels, audio, video, text, roadmap, memory and connectors |

Documents are numbered across both folders so that references such as "see 04 §3.7"
stay unambiguous: 01–04 and 10–12 are in `architecture/`, the rest are here.

## Conventions

- **MUST / SHOULD / MAY** follow RFC 2119 meaning.
- **[VERIFY]** marks a fact taken from public documentation or search results that has
  not been tested hands-on. Each one is listed in [15-open-decisions.md](15-open-decisions.md).
- **[OPEN]** marks a decision the team has not made yet. Nothing marked [OPEN] has been
  assumed.
- Times are UTC in the database and ISO 8601 in the API.
