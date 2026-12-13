# apps/web

React + Vite + TypeScript web app with the map visualizer (role D). Spec: [09-web-app.md](../../docs/09-web-app.md). Created with `create-vite` 9.4.0 (`react-ts`) using bun; versions pinned exactly in `package.json`.

```sh
bun install
bun run dev
bun run build
bun run lint
```

Bazel lock file handling for bun is decision D20 in [15-open-decisions.md](../../docs/15-open-decisions.md).

## Status (2026-12-03)

Design follows the team's TMM web app (`D:\TMM\TMM\apps\web`): monochrome ink theme, grid canvas, floating navigation panel, shadcn/ui-style components, Tailwind CSS 4.

Screens: development sign-in (paste `HYPERMIND_DEV_TOKEN`), create team, Library (type/status filters, updates every 3 s while items process, Load more), Save (links one per line or a note, tags, duplicate shown as "Already saved"), Search (top bar or page; All/Text/Images, type filters, snippets), Ask (answers from saved items with clickable `[n]` sources; 2026-12-12), Settings (AI provider and model, reel frame descriptions switch, link to MCP tokens; 2026-12-12), Item detail (source, status, extracted passages). Map and MCP tokens are shown as "soon".

Run the stack: worker (`services/worker`: `uv run --env-file ../../.env hypermind-worker`), API (`services/api`: `cargo run`), then `bun run dev` here and open http://127.0.0.1:3000. Vite proxies `/v1` to `HYPERMIND_API_ADDR`.

Verified in Chrome (Playwright, real API + worker + Neon + Qdrant, temporary team deleted afterwards): wrong token error, sign-in, team creation, saving 2 links and a note, duplicate message, library turning Ready without reload, search ranking the Next.js docs first, item passages, mobile navigation drawer, no console errors.
