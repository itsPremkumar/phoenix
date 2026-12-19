# Phoenix Frontend Speed Plan (advanced, measured)

Frontend: React 19 + Vite 6.4.5 + Tailwind 3.4 + Bun 1.4.4, served by `phoenix-api`
(`crates/hosts/phoenix-api/src/frontend.rs`, `tower_http::ServeDir`).

## 0. Baseline (measured on this checkout, 2026-12-19)

| Metric | Value |
|---|---|
| Total JS raw | 3,440 KiB |
| Total JS gzip | ~975 KiB |
| Total CSS raw | 99.2 KiB (gzip 18.4 KiB) |
| `index.js` entry | 853 KiB (gzip 243.6) |
| `react.js` (react+dom+router) | 256 KiB (gzip 81.3) |
| `markdown.js` | 154 KiB (gzip 46.9) |
| `icons.js` | 88.5 KiB (gzip 17.4) |
| `PeerNetworkSection.js` | 193 KiB |
| `BotDetailView.js` | 179 KiB |
| `MessagesSection.js` | 170 KiB |
| `ProjectsSection.js` | 155 KiB |
| Logo PNG | 150 KiB |

Two decisive facts:

1. **The server sends uncompressed bytes.** `ServeDir::new(directory)` has no
   precompressed support. First visit = 3.44 MB of JS where ~975 KiB (gzip) or
   ~700 KiB (brotli) would do. Hashed assets are already cached immutably, so
   this is the cold-cache cost - still the single largest real-world win.
2. **The entry chunk is app code, not vendor code.** `index.js` = 853 KiB
   because `ChatView.tsx` (~5,600 lines), the shell, primitives and many eager
   modules live there. Sections are already lazy.

**Rejected after measuring:** migrating all lucide-react imports to a central
registry (193 files, implemented and measured) - total JS unchanged
(3,440.1 KiB before and after), because Rollup already tree-shakes lucide's ESM
named exports. Reverted. Rule for everything below: keep only measured wins.

---

## Phase 0 - Measurement first (1 day)

You cannot claim speed without numbers. Add:

1. **Bundle map**: `bun add -D rollup-plugin-visualizer`, add
   `visualizer({ filename: "dist/stats.html", gzipSize: true, brotliSize: true })`
   to `vite.config.ts` plugins (dev-only flag).
2. **Runtime profiling**: React DevTools Profiler with "Record why each
   component rendered"; React `<Profiler>` around `ChatView` in a dev build.
3. **Web Vitals locally**: `bun add -D lighthouse` and run
   `lighthouse http://127.0.0.1:<dev_ui> --only-categories=performance --view`.
   Track LCP, INP, TBT, CLS, TTFB.
4. **Field metrics** (optional, Tauri desktop): report
   `web-vitals` (LCP/INP/CLS) into the existing debug log.
5. **CI gates**: keep `check:bundle` as the size ratchet; add a
   `performance-budget.json` for Lighthouse scores if a browser is available in CI.

Every later item states a "Verify" line; run it before/after and keep only the
wins.

---

## Phase 1 - Delivery: compression and hints (highest impact, ~1-2 days)

### 1.1 Serve precompressed Brotli + gzip (backend, one file)
`crates/hosts/phoenix-api/src/frontend.rs`:

```rust
let files = ServeDir::new(directory)
    .precompressed_br()
    .precompressed_gzip();
```

Generate `.br`/`.gz` siblings at build time (Brotli q=11 for static assets,
gzip -9 fallback; per web.dev/acceptencoding data brotli-11 is 11-26% smaller
than gzip-6). Options:
- extend `check-bundle-budget.mjs` (or a new `scripts/precompress.mjs`) to emit
  `.br`/`.gz` next to each `dist/assets/*` file after `vite build`, or
- add `vite-plugin-compression2` with both algorithms.

`tower_http` sets `Content-Encoding` and honours `Accept-Encoding`; add
`Vary: Accept-Encoding` if not already emitted.

**Expected:** first-load JS transfer 3.44 MB -> ~0.98 MB (gzip) / ~0.7 MB (brotli);
CSS 99 -> 18 KiB. Verify: `curl -H "Accept-Encoding: br" -I <asset>` shows
`content-encoding: br`; Lighthouse transfer size drops.

### 1.2 Resource hints
In `index.html`:
```html
<link rel="modulepreload" href="/assets/react-<hash>.js" />
<link rel="modulepreload" href="/assets/icons-<hash>.js" />
```
Generate the hashes at build time (small Vite plugin reading the manifest).
Optionally 103 Early Hints from `phoenix-api` (`Link: </assets/react-...>; rel=modulepreload`)
- only worth it if TTFB of the HTML shell is non-trivial.

### 1.3 Idle prefetch of likely next sections
After first paint, `requestIdleCallback` prefetch the section chunks the
registry says are most opened (Overview, Workflows, Projects):
```ts
requestIdleCallback(() => {
  void import("@/components/sections/OverviewSection");
});
```
Keep it behind a feature flag and measure network contention on slow links.

---

## Phase 2 - Shrink and split the bundle (3-5 days)

### 2.1 Fix dual static+dynamic imports (correctness of chunking)
Vite already warns: `lib/preferences.ts` and `lib/company.ts` are both
statically and dynamically imported, so the dynamic import cannot move them to
another chunk. Pick one pattern per module (prefer static for a shared lib) and
the chunk graph becomes honest.

### 2.2 Split the entry chunk (853 KiB)
- Extract from `ChatView.tsx` into their own modules: composer wiring,
  inspector wiring, history archive, voice conversation handling. ChatView
  should orchestrate, not own every sub-system.
- Replace the static `manualChunks` object with a function:
  ```ts
  manualChunks(id) {
    if (!id.includes("node_modules")) return undefined; // app code follows dynamic imports
    if (/react|scheduler/.test(id)) return "react";
    if (/lucide/.test(id)) return "icons";
    if (/react-markdown|remark|micromark|mdast|hast|unified/.test(id)) return "markdown";
    return "vendor";
  }
  ```
- Lazy-load the markdown renderer per message (`React.lazy` boundary inside
  `MessageItem`) so `markdown.js` loads on first rendered reply.

**Target:** a cold chat load pulls `index` + `react` + `icons` + `vendor` only;
`markdown`, sections and modals arrive on demand.

### 2.3 Dead code and dependency audit
`bunx knip` (2026 standard; supersedes depcheck) - remove unused exports,
files, and deps it reports. Then re-run build + tests.

### 2.4 Build toolchain upgrade (measure, don't assume)
- Vite 6 -> 7/8 or `rolldown-vite`: Rolldown is the Rust bundler now default in
  the Vite line; expected faster builds with equal-or-better output. Measure
  build time and bundle bytes; keep only if both stay equal/better.
- Keep `build.target` at `es2022` for Tauri/desktop; try `esnext` and compare
  bytes (small win, modern engines only).
- Ensure `build.minify` stays on the default minifier unless oxc minify is
  measurably smaller.

### 2.5 Router decision (part of `react.js` 256 KiB)
Three real routes exist (`/`, `/bots/:name`, `/design-system`). A tiny custom
router or lazily importing react-router-dom could cut tens of KiB. Measure;
keep only if the removal is clean.

---

## Phase 3 - Runtime rendering speed (1-2 weeks)

### 3.1 Batch SSE stream updates (biggest INP win in this app)
`lib/chat-stream.ts` + `lib/sse-reducer.ts` commit state per event. During a
fast model stream that is dozens of renders per second. Buffer into a ref and
flush once per animation frame:

```ts
const pending = useRef<StreamMessage[]>([]);
const scheduled = useRef(false);
function onEvent(msg: StreamMessage) {
  pending.current.push(msg);
  if (scheduled.current) return;
  scheduled.current = true;
  requestAnimationFrame(() => {
    scheduled.current = false;
    const batch = pending.current;
    pending.current = [];
    dispatch({ type: "batch", events: batch });
  });
}
```
Never update at data frequency - update at perception frequency (~16 ms).

### 3.2 Concurrent features
- `startTransition` for `setView` switches and any heavy list update the
  operator did not directly type (React 19 also accepts async transition fns).
- `useDeferredValue` for transcript search and filter inputs
  (`TranscriptSearch`, `findTranscriptMatches`).
- Isolate the 1 s elapsed timer in a leaf component so the whole ChatView does
  not re-render every second during a run.

### 3.3 React Compiler
`bun add -D babel-plugin-react-compiler` (or the oxc transform once on Vite 8)
and enable for the app. Published production results (Meta Quest Store,
Sanity, Wakelet) show 12-30% render improvements; it also lets you delete
hand-written `useMemo`/`useCallback` noise over time. Verify with the Profiler;
roll back per-directory if any component misbehaves (directives let you opt out).

### 3.4 Re-render hygiene in the shell
- `React.memo` on `MessageItem`, transcript rows, sidebar rows with primitive
  props.
- Split ChatView's giant state into contexts (selection/thread vs composer vs
  inspector) so a composer keystroke does not repaint the inspector.
- `useSyncExternalStore` for the preference/local-store reads instead of
  effect+setState pairs.

### 3.5 Long work off the main thread
`scheduler.yield()` (Chrome 129+/Firefox 142+, 62% of React sites using it
report good INP) to break >50 ms tasks in history import/export, JSON store
parse, transcript export. Worker for `history-store` import/export if measured
long tasks remain.

---

## Phase 4 - Virtualize long lists (3-5 days)

First cheap step: `content-visibility: auto; contain-intrinsic-size: auto 200px`
on message rows - fixes render/paint cost but not DOM/memory.

Then `@tanstack/react-virtual` (2026 default choice; v2 API, used by React
DevTools itself) for:
- transcript message list in `ChatView`/`RoomTranscript` (variable heights)
- `ThreadSidebar` thread list
- `ConversationList` inbox
- `SubagentList`

Keep keyboard focus and `aria-activedescendant` behaviour; test with screen
readers. `lib/transcript-window.ts` already windows by count - virtualization
replaces it, don't run both.

---

## Phase 5 - CSS (99.2 KiB -> measured target)

1. **Fix the content globs first (bug):** `tailwind.config.cjs` scans only
   `src/pages`, `src/components`, `src/styles`. Class strings live in `src/lib`
   too (`ui-catalog.ts`, `status-vocabulary.ts`, ...). Add
   `"./src/**/*.{js,ts,jsx,tsx,mdx}"`, rebuild, and reconcile the delta - some
   missing styles may appear and CSS may grow slightly before v4 shrinks it.
2. **Tailwind 4** (`@tailwindcss/vite` + `@import "tailwindcss"` + `@theme`):
   Oxide engine, automatic content detection, typically 30-50% smaller output.
   Re-measure: v4 is not guaranteed smaller for every project.
3. Keep `tailwindcss-animate` -> CSS `@keyframes` if v4 incompat forces it.

---

## Phase 6 - Assets

- Convert the 150 KiB logo PNG to AVIF/WebP (~10-20 KiB) with PNG fallback
  via `<picture>` in `BrandLogo.tsx`; add explicit `width`/`height` (CLS).
- Fonts already use the system stack - no webfont cost. Do not add one.
- Favicons are already small.

---

## Phase 7 - Bug hunt and hygiene (do alongside)

Found during this audit:

1. **`check:bundle` is red on the clean tree** (TeamOpsSection 83.6 > 81.5,
   WorkforceSection 70.8 > 69.9, total js 3440.1 > 3427.8, plus a stale
   `supervisor.js` entry and a new `status-vocabulary.js` chunk). Reconcile as
   its own reviewed change - real shrink or documented `--write`, never silent.
2. **Dual static+dynamic imports** of `preferences.ts`/`company.ts` (warns).
3. **`"use client"` directives** are dead in a Vite SPA - harmless noise; remove
   when touching those files.
4. **Memory-leak audit** of every `useEffect` that subscribes (SSE channels,
   `setInterval` timers, `window` listeners, AbortControllers): each must return
   cleanup. The most common production leak is exactly this.
5. **SSE abort/restart races**: verify `abortRef` cancels in-flight streams on
   thread switch, unmount, and reconnect; no state writes after abort
   (generation refs already exist - confirm every async path checks them).
6. **ChatView size** (~5,600 lines): split as in 2.2; it is both a perf and
   correctness risk (one giant state closure).
7. **StrictMode double effects**: keep the generation/cancel guards; add a test
   that mounts ChatView twice in dev and asserts one network read per resource.

---

## Phase 8 - Repeat visits (optional)

Service worker (`vite-plugin-pwa`) precaching hashed assets so a second visit is
near-instant; keep API on NetworkFirst. Only if the desktop shell does not
already cache via the immutable headers (it does for hashed assets - SW mainly
helps offline).

---

## Priority table

| # | Item | Effort | Measured impact | Risk |
|---|---|---|---|---|
| 1 | Brotli/gzip ServeDir | 0.5-1 d | transfer 3.44 MB -> ~0.75 MB | low |
| 2 | rAF batching of SSE | 1-2 d | INP during runs | low |
| 3 | manualChunks fn + ChatView split | 2-3 d | entry 853 -> ~400 KiB target | med |
| 4 | modulepreload + idle prefetch | 0.5 d | LCP | low |
| 5 | React Compiler | 1 d | 12-30% render | low-med |
| 6 | content-visibility then TanStack Virtual | 3-5 d | scroll/memory | med |
| 7 | Tailwind v4 (+ content glob fix) | 1-2 d | CSS -30-50% | med |
| 8 | knip dead code | 0.5 d | bundle | low |
| 9 | Vite 8/rolldown-vite | 1 d | build time | med |
| 10 | Logo AVIF | 1 h | 150 -> ~15 KiB | low |
| 11 | Router removal (if measured) | 1-2 d | ~30-40 KiB | med |

## Verification protocol for every item
`bun run typecheck` -> `bun run test` -> `bun run build` -> `bun run check:bundle`
-> Lighthouse (if browser available). Record before/after bytes, gzip/brotli
sizes, and LCP/INP. Keep a change only when the number moved the right way and
all tests stay green. Never `--write` the budget to hide a regression.

## Explicit non-goals (do not do)
- Icon-import registry (measured: zero win - reverted).
- SSR/Next.js migration: this is a desktop/Tauri SPA; server rendering buys
  nothing and breaks the current architecture.
- Preact/compat swap: risky for React 19 semantics; revisit only if the React
  chunk dominates after Phase 2.
- Adding webfonts, UI kit libraries, or animation libraries.

---

# Vite 8 Upgrade Plan (Rolldown + Oxc)

Status: QUEUED - must not start until the in-flight frontend wave (Tailwind v4)
is integrated and its gates are green. `vite.config.ts` is the contended file.

## Why
- Vite 8 (stable since March 2026) replaces Rollup (build) + esbuild (dev,
  minify) with **Rolldown + Oxc** (both Rust): typically 10-30x faster builds.
- It is a build-time win, not a runtime win: no user-visible change is
  expected. Keep it only if the measurements below hold.

## Baseline to record before touching anything (on the integrated tree)
- `bun run build` wall time, 3 runs (current: ~14-39 s depending on cache).
- `bun run check:bundle` output: JS total 3438.7 KiB raw / 974.5 KiB gzip,
  CSS total after Tailwind v4 (pending).
- `dist/index.html` modulepreload list (currently react + icons only).
- `bun run test` count (4707) and `bunx vitest run` count (48).

## Known breaking changes that WILL hit this repo
1. **`manualChunks` is broken in Vite 8** - Rolldown uses
   `build.rollupOptions.output.advancedChunks` (groups with `name` + `test`
   regex). `frontend/vite.config.ts` currently declares `react` and `icons`
   groups - they must be converted, or those chunks silently merge into the
   entry.
2. **`esbuild.*` options are silently ignored** - this repo has none today,
   but nothing may be added under `esbuild` after the upgrade; use `oxc`.
3. Minification default becomes Oxc's minifier - output bytes will shift, so
   the bundle budget must be re-measured, never assumed.
4. Plugins: `@vitejs/plugin-react` must be at a Vite-8-compatible version
   (check its peer range; upgrade within the same major if needed).
   `@tailwindcss/vite` 4.3.5 must declare Vite 8 support - verify, and if it
   does not, pin the last compatible version or wait.
5. Vitest 5.1.2 bundles its own Vite copy for tests; verify `vitest.config.ts`
   still starts after the upgrade (it does not read `vite.config.ts` directly,
   but the lockfile dedupe can move its internal Vite).

## Procedure (isolated worktree, per repo rules)
1. Create a worktree so the main tree stays verified and untouched.
2. `bun add -d vite@^8` in `frontend/` (single install, no agents running).
3. Convert `manualChunks` -> `advancedChunks.groups`:
   - `react`: `/node_modules\/(?:react|react-dom|react-router|scheduler)\//`
   - `icons`: `/node_modules\/lucide-react\//`
   - everything else: let Rolldown follow the import graph (this is also the
     P1 optimization item: app code should follow dynamic imports).
4. Remove any `esbuild` block (none today - keep it that way).
5. `bun run typecheck` -> `bun run test` -> `bunx vitest run` ->
   `bun run lint` -> `bun run build`.
6. Compare: build time (3 runs), per-chunk bytes vs budget, gzip totals,
   `dist/index.html` preloads.
7. Smoke the dev server (`bun run dev`) and one HMR edit; if Playwright is
   available, `bun run test:e2e`.

## Acceptance criteria (keep the upgrade only if ALL hold)
- Every gate green; test counts equal (4707 node / 48 vitest), 0 skipped.
- Build time strictly lower (median of 3).
- Total JS within +1% of the recorded baseline - if not, fix chunking with
  `advancedChunks` before accepting; never `--write` the budget.
- Dev server starts, HMR works, no new console errors.
Otherwise revert the worktree branch and keep Vite 6.

## Unlocked follow-ups after a successful upgrade
- Drop the Babel step: use Oxc's React transform (10x faster than Babel).
- React Compiler through `oxc-transform-react` instead of Babel.
- Re-split `ChatView` (853 KiB entry) with Rolldown's chunk control.
- Re-evaluate `@vitejs/plugin-react-swc`: it becomes redundant (Oxc covers it).

## Risks
| Risk | Mitigation |
|---|---|
| Silent chunk merge from the broken `manualChunks` | Convert to `advancedChunks` in the same change; diff chunk table |
| Plugin incompatibility (react, tailwind) | Check peer ranges before starting; abort if unmet |
| Minifier output shifts budget | Re-measure; rebalance chunks before touching the budget |
| Vitest internal Vite conflict | Run vitest separately after dedupe; pin if broken |
| Tauri dev URL assumptions | `dev_ui` port unchanged; no config change expected |

