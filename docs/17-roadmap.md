# 17 — Roadmap: a mind of everything I see

Status: **built 2026-12-14** on branch `upgrade/knowledge-pipeline` (plan written 2026-12-13). Needs migrations 0007 + 0008 applied; local models are implemented but not installed. See the build notes at the end. Goal: HyperMind keeps everything a person or team
sees (reels, pages, screenshots, notes, audio, documents) and lets them find, revisit and use it at
any time. This document lists the features beyond the reel/audio/text pipeline in
[16-reel-understanding-plan.md](16-reel-understanding-plan.md), which they build on.

Conventions as in [README](README.md): **[OPEN]** = not decided, **[VERIFY]** = from docs, not tested.
Open items are listed in [15-open-decisions.md](15-open-decisions.md) (D38-D45).

## 1. Principles

1. **Capturing must be effortless.** One tap, or automatic with the user's permission.
2. **Recall works like memory**: by time, by vague description, by person, by topic.
3. **Knowledge comes back** at the right moment instead of sitting unread.
4. **The user stays in control**: private by default, easy to forget, easy to export.
5. Every query filters by space and team (AGENTS.md rule 2); saved content is reference material,
   except `skill` items (rule 8).

## 2. Priorities

| Priority | Feature | Why first |
|----------|---------|-----------|
| **P1** | Personal and team spaces (section 7.1) | "My mind" needs a private space; today everything belongs to a team |
| **P2** | Timeline view + fuzzy recall search (sections 4.1-4.2) | The closest match to "view it anytime"; reuses the timeline from doc 16 |
| **P3** | Screenshot inbox + browser extension (sections 3.1-3.2) | Captures the most of what you see with the least effort |
| **P4** | AI topic pages + weekly recap (sections 4.5, 5.1) | Turns a pile of saves into knowledge you see again |

Everything else follows after P1-P4 (section 8).

## 3. Capture more of what you see

| # | Feature | What it does | Notes |
|---|---------|--------------|-------|
| 3.1 | **Browser extension** (Chrome, Firefox, Edge) | Save the current page, a selection, or an image in one click | Optional "remember pages I read for more than a minute" mode: off by default, with a list of sites never recorded [OPEN D38] |
| 3.2 | **Screenshot inbox** | Screenshots on phone or laptop are saved automatically (with permission), then OCR + AI description + image vector | iOS: share / Shortcuts automation; Android: media folder watcher; desktop: watch the screenshots folder [VERIFY V42] |
| 3.3 | **Photo capture** | Photograph a whiteboard, book page, poster or slide | Same processing as screenshots; perspective correction later |
| 3.4 | **Share from any app** | Images, PDFs and audio from WhatsApp, Telegram, email, Files | Extends the share sheets for links and text (doc 16 §6-7) |
| 3.5 | **Forward-to address** | Forward an email or newsletter to the team's `save` address | Needs an inbound email service [OPEN D39] |
| 3.6 | **Read-later and bookmark import** | Import from Pocket, Raindrop, YouTube Watch Later, X bookmarks, Reddit saved | One-off import first; sync later; each through the platform's export or API [VERIFY V43] |

## 4. Remember it the way your brain does

| # | Feature | What it does |
|---|---------|--------------|
| 4.1 | **Timeline view ("my day")** | Scroll back by day / week / month; "what did I save last Tuesday?"; filter by type and source |
| 4.2 | **Fuzzy recall search** | Search by a vague memory ("that reel with a guy in a red hoodie explaining Docker"): combines video scene descriptions, frame vectors, transcript and caption from doc 16 |
| 4.3 | **Connections between items** | Automatically link items about the same idea (nearest neighbours + shared entities); shown as "Related" on every item and as lines on the map |
| 4.4 | **People and creator pages** | Everything from one creator (`@handle`), or everything one teammate saved |
| 4.5 | **AI topic pages** | One living page per topic ("What we know about Tailwind v4"), written from all related items with `[n]` sources, updated when new items arrive; built on map clusters |

## 5. Bring things back at the right time

| # | Feature | What it does |
|---|---------|--------------|
| 5.1 | **Daily / weekly recap** | "You saved 12 things this week; here are the 3 main ideas", in the app and optionally by email |
| 5.2 | **Resurface** | "One year ago you saved…", "You saved this but never opened it" |
| 5.3 | **Spaced review** | Key points become short questions shown on a schedule so they are remembered [OPEN D40: algorithm, e.g. FSRS] |
| 5.4 | **Context reminders** | While coding, the MCP tools suggest a saved item that matches the current error or file |

## 6. Use what you know

| # | Feature | What it does |
|---|---------|--------------|
| 6.1 | **Ask with filters** | "Using only reels from last month…": type, date, creator, saver, topic filters on Ask |
| 6.2 | **Turn knowledge into output** | From selected items: checklist, blog draft, slide outline, or a new skill file |
| 6.3 | **Compare** | "These 3 reels give different setup steps: which is right and what differs?" |
| 6.4 | **Voice ask** | Ask out loud on the phone and hear the answer (audio stack from doc 16 §5; text-to-speech provider [OPEN D41]) |

## 7. Trust and control

| # | Feature | What it does |
|---|---------|--------------|
| 7.1 | **Personal and team spaces** | Each user has a private space; items can be shared to one or more teams. Changes the data model: items belong to a space, not only a team [OPEN D42: model] |
| 7.2 | **Forget** | Delete an item or a whole time range, including chunks, Qdrant points and R2 files |
| 7.3 | **Export everything** | Markdown + media files + a JSON index, so the knowledge is never locked in |
| 7.4 | **Local-only mode** | Every AI step uses the local providers from doc 16 (Ollama, local audio, local video model); nothing leaves the machine |
| 7.5 | **Privacy rules for automatic capture** | Sites and apps never recorded, a pause switch, and a visible indicator while recording [OPEN D43] |

## 8. Phases

Numbered R1-R9 so they do not clash with the phases in doc 16. Doc 16 phases 0-3 (capture, audio,
timeline) come first, because most features here depend on them.

| Phase | Work | Depends on |
|-------|------|------------|
| R1 | Personal and team spaces (7.1) | Migration (spaces); API and client changes |
| R2 | Timeline view (4.1) + fuzzy recall search (4.2) | Doc 16 phases 1-4 |
| R3 | Screenshot inbox (3.2) + photo capture (3.3) + share from any app (3.4) | Upload API (D13) |
| R4 | Browser extension (3.1) | Public API host (D2) |
| R5 | AI topic pages (4.5) + weekly recap (5.1) | LLM provider (D1), map clusters |
| R6 | Connections (4.3) + people and creator pages (4.4) | Doc 16 metadata |
| R7 | Resurface (5.2) + spaced review (5.3) + context reminders (5.4) | R5 |
| R8 | Ask with filters (6.1), outputs (6.2), compare (6.3), voice ask (6.4) | Doc 16 phase 4 |
| R9 | Forward-to address (3.5), imports (3.6), forget (7.2), export (7.3), local-only mode (7.4) | — |

Each phase ends with tests, a real end-to-end check on the web app, and the docs updated.

## 9. Open items added by this roadmap

| # | Item |
|---|------|
| D38 | Browser extension "remember pages I read" mode: offered at all, and its default list of never-recorded sites |
| D39 | Inbound email service for the forward-to address |
| D40 | Spaced review algorithm (for example FSRS) |
| D41 | Text-to-speech provider for voice ask (cloud and local) |
| D42 | Spaces data model: item owned by a space, shared to teams; migration of existing team items |
| D43 | Privacy rules for automatic capture (pause, indicator, excluded apps and sites) |
| D44 | Recap delivery: in-app only or also email |
| D45 | Which bookmark sources to import first |
| V42 | Automatic screenshot capture on iOS and Android: what each platform allows |
| V43 | Export / API access for Pocket, Raindrop, YouTube Watch Later, X bookmarks, Reddit saved |

## 10. Build notes (2026-12-14)

Built: spaces ("My mind", copy to another space), timeline view, fuzzy recall (search filters + segments),
connections ("Related" from item vectors), people and creator pages, AI topic pages and daily/weekly recaps
(worker `knowledge.py`), resurface, spaced review (SM-2), Ask filters and output modes (compare, checklist,
draft, slides, skill), export (JSON / Markdown), forget a period, bookmark import, forward-to email (needs a
mail provider), browser extension (`apps/extension`).

Not built: automatic screenshot inbox on phones (mobile apps out of scope for now; V42), photo
perspective correction, voice ask (D41), context reminders inside MCP (5.4), automatic "pages I read"
mode in the extension (D38, D43), continuous sync with bookmark services.
