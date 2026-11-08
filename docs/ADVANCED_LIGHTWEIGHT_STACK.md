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
can replace **tooling**, not infrastructure:

| Today | Replace with Bun? | Why |
|---|---|---|
| `node` for scripts (`pnpm run …`) | ✅ yes — `bun run …` | faster startup; still runs your package.json scripts |
| `pnpm` installer | ✅ optional — `bun install` | faster installs; pnpm is fine too, keep one |
| `node --test` | ✅ optional — `bun test` | same test files work; faster, nicer output |
| `npx tsc` typecheck | ✅ `bunx tsc` | just execution speed |
| Vite dev server | ⚠️ no | Vite (esbuild) already fast; Bun.Serve is not a drop-in dev server |
| Rust backend / axum | ❌ no | Bun cannot run Rust crates |
| SurrealDB | ❌ no | database engine, not a JS concern |
| Tauri | ❌ no | Tauri is Rust + WebView; Bun doesn't participate |
| `phoenix-cron` / automations | ❌ no | jobs must live in Rust so they survive restarts and stay audited |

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
