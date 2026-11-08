# Advanced lightweight stack — recommendation map

Plain-language decisions for keeping Phoenix "most advanced, lightweight, very
fast". Grounded in the current repo state: Rust + axum + tokio backend,
SurrealDB 4 as the single durable engine, Tauri desktop (Electron already
gone), Vite + React 19 + TypeScript frontend.

## 1. What to keep (already the right tier)

- **Rust + axum + tokio backend** — fastest realistic choice; don't replace
  with a scripting runtime.
- **SurrealDB as the one engine** — it already covers document, relational,
  KV and full-text (BM25) needs. Use its native features instead of adding
  engines: `CHANGEFEED` → event/SSE streams, record links → the company
  index ownership model, `INDEX` + FTS → search. Avoid Redis/search-cache
  servers unless a measured profile proves you need one.
- **Tauri desktop** — already lighter than Electron (system WebView, Rust
  core). Next step: enable the updater + Tauri mobile later; nothing to swap.
- **Vite dev server** — already fast. Keep the dev flow.

## 2. Where Bun fits (frontend toolchain only)

Bun is a JS runtime + package manager + bundler + test runner. In Phoenix it
can replace **tooling**, not infrastructure. Every JS entry point in the repo
(`apps/frontend/package.json`, root `scripts/*.mjs`, Playwright) is listed
below with the benefit level.

| # | Place today | Bun swap | Benefit | Verdict |
|---|---|---|---|---|
| 1 | `node --test src/lib/*.test.mjs` (+ `test:branding`, `test:extra`, `test:phoenix`) | `bun test …` | faster, **but the suite loads TS via `data:text/javascript` URLs, which Bun's dynamic import does not expose as named exports → hundreds of fails** | ⚠️ blocked by Bun loader limitation; kept on Node until fixed upstream |
| 2 | `pnpm run dev/build/preview` (Vite) | `bun run …` | faster CLI startup; Vite itself unchanged | ✅ implemented (scripts run via `bun run`) |
| 3 | `typecheck: tsc --noEmit` | `bunx tsc` | slightly faster spawn; verified (`TSC_EXIT=0`) | ✅ implemented |
| 4 | `pnpm` install | `bun install` | faster cold install; changes lockfile to `bun.lockb`; needs CI parity | ⚠️ optional — pnpm already fast |
| 5 | root `scripts/*.mjs` (verify-production, package-production, frontend-artifact, surrealdb-audit, …) | `bun <file>.mjs` | faster startup; mostly drop-in | ⚠️ verify each script; keep `node` fallback |
| 6 | `test:e2e` Playwright | `bunx playwright test` | works, but Playwright still needs its Node-based runner/browsers | ⚠️ can keep Node |
| 7 | `coverage:phoenix` (node scripts/…) | `bun` | same as #5 | ⚠️ |
| 8 | `npx` one-shot tools | `bunx` | faster | ✅ implemented |

**What Bun cannot replace:** Rust backend (axum/tokio), SurrealDB, Tauri
desktop, Cargo build/test, and the Rust-side scheduler (`phoenix-cron`,
automations). No benefit there — that code isn't JS.

**Rule of thumb:** Bun replaces JavaScript-side execution, never Rust-side
concerns. If it runs on the server/backend, keep it in Rust.

## 3. "Bun timer" idea clarified

If you meant using Bun's timers/scheduler (`setTimeout`, `Bun.serve`
middleware, cron in JS) — don't put app-critical scheduling there. Phoenix's
durable loop, approvals, and automations belong in Rust (`phoenix-cron`,
automations) so they survive restarts and respect policy. Bun's useful "other
thing" role is: `bunx` one-shot tools, `bun test`, and a faster script runner.

## 4. More lightweight/fast wins (cheap, safe)

- **Consolidate duplicates** (from the company-os plan): one board, one
  message store, one company UI. Less code = faster builds, less memory.
- **Lazy sections already exist** (dynamic imports). Keep them; add route-level
  code splitting if the bundle grows.
- **Tree-shake icons** — already via named `lucide-react` imports; keep.
- **Serve built assets with compression** in axum (`tower-http` compression
  layer: gzip/br) for the desktop/web distribution.
- **Future:** Rolldown-vite (Rust bundler) once stable for even faster
  production builds; don't switch today.
- **Verify legacy `rusqlite` usage** — it appears in workspace deps; if it's
  only a leftover compat path, retire it to keep the binary lean. (Do not
  remove without checking callers.)

## 5. Not recommended

- Replacing axum/tokio — no faster mainstream option at this scale.
- Adding a second DB "for speed" — SurrealDB local engines already cover it;
  a second store breaks the single-source-of-truth rule.
- Moving the frontend to SSR/Next-style again — none of Phoenix's UI needs it.
- Double runtimes: run either Node **or** Bun for tooling, not both.
