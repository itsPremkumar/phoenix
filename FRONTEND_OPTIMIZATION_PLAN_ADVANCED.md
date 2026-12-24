# Phoenix Frontend Advanced Optimization Plan (2026-12-19)

Supersedes the tactical queue in `FRONTEND_OPTIMIZATION_PLAN.md` with a case-based,
measured plan. Every number below was measured on this checkout on 2026-12-19;
every external practice was checked against the 2026 documentation researched for
this plan. Status legend: **DONE** (this wave) · **NEXT** (highest value) · **OPEN** ·
**DECIDED-DON'T** (evaluated and rejected, with the reason).

---

## 0. Status after the execution waves (2026-12-19)

Landed and verified since the first draft:

| Case | State | Evidence |
|---|---|---|
| FE-A2 suppression bailouts | part DONE | ConversationGoalPanel + Kanban suppressions removed; build log shows 0 suppression diagnostics for those files; ChatView's mount-init suppression remains (backlog) |
| FE-B1 lazy jsqr | DONE | PeerNetworkSection 197.8 -> 67.0 kB, jsqr 129.9 kB lazy chunk, not preloaded |
| FE-B2 entry split | DONE | entry 921.75 -> 794.62 kB (-127 kB raw, -35.8 kB gzip); VoiceControls, ProjectDetailPanel, ProjectCrewPanel deferred |
| FE-F1 PWA gating | DONE | tested `__TAURI_INTERNALS__` predicate; `registerSW.js` no longer emitted; manifest + sw.js still generated |
| Strict zero-warning batches | in progress | tests/ 38 -> 0; lib 41 -> 0; sections 107 -> 1 oxlint; shared components 79 -> 37 oxlint; ChatView 29 -> 4 oxlint |
| Depcruise layering | DONE | 16 violations -> 0 (roster types to `src/types/agents.ts`, `InspectorTab` to `lib/project-hub.ts`, six section modules moved to their consuming domains) |
| Knip batch | part DONE | 9 dead files deleted, postcss removed, 502 lib names resolved (365 de-exported, 137 deleted); knip.json pruned |
| Api-contract baseline | DONE (cause was a stale manifest) | `qa/endpoint-manifest.json` regenerated from its generator; baseline stays empty |
| Toolchain | DONE | React Compiler native Oxc path (build 7.8 s); Vite 8; Tailwind 4; Bun pin 1.5.0 |
| Latest dependencies | applied | TypeScript 7.1.2, oxc-transform-react 0.163, Playwright 1.66.1, Tauri CLI 2.13.1, @types/node ^24, react 19.3.1, react-router-dom 7.18.8 |

Still open from the case list below: **FE-A1** (advancedChunks ->
`output.codeSplitting`), **FE-B3** (modulepreload hints), **FE-B4** (idle
prefetch), **FE-G2** (property tests), **FE-F2** (early hints), the
`set-state-in-effect` triage tail, ChatView's remaining refs/purity findings, the
formatting adoption, and anything needing a browser (FE-G1).


---

## 1. Baseline (measured, not assumed)

### Toolchain

| Layer | Tool | Version | Runtime |
|---|---|---|---|
| Package manager | Bun | 1.5.0 | - |
| Build | Vite | 8.4.4 | Node 24.21 (Bun fails workbox temp mkdir on Windows) |
| Bundler | Rolldown (via Vite 8) | bundled | Rust |
| Transform / minify | Oxc (via Vite 8) | bundled | Rust |
| React Compiler | oxc-transform-react (native port) | 0.156.0 | Rust |
| CSS | Tailwind 4.3.5 + Lightning CSS 1.33 | - | Rust engine |
| Lint | Biome 2.6.11 + Oxlint 1.98 | - | Rust |
| UI | React 19.3.0, TanStack Virtual 3.15.4 | - | JS |

### Bundle (`bun run build`, 7.8 s, budget ratified 6da902aa)

| Metric | Value |
|---|---|
| Total JS | 3844.4 KiB raw / 1134.3 KiB gzip |
| Total CSS | 148.5 KiB raw / 23.1 KiB gzip |
| Chunks | 84 |
| Entry `index.js` | 883.9 KiB (gzip 259.9) |
| `react.js` | 250.6 KiB (gzip 78.6) |
| Largest lazy sections | Messages 207.0, BotDetailView 204.7, PeerNetwork 193.1, Projects 185.4 |
| Markdown (lazy) | 148.7 KiB |
| Icons | 50.3 KiB |

### Gates

- `bun run typecheck` - exit 0 (strict + `noUncheckedIndexedAccess` + `exactOptionalPropertyTypes`).
- `bun run test` - 4728/4728 pass, 0 skipped. `bunx vitest run` - 48/48.
- `bun run lint` - 0 errors, 189 warnings (biome) + oxlint findings.
- `bun run check:bundle` - within budget. `bun run check:dist` - current.

### Known debt counts

| Class | Count |
|---|---|
| `set-state-in-effect` | ~183 |
| `exhaustive-deps` | ~27 |
| `prefer-tag-over-role` | ~34 |
| Array-index keys | ~4 |
| Compiler suppression sites | 17 (10 files) |
| Knip: unused exports / types / files | 571 / 313 / 9 remaining (test-consumed) |
| Depcruise: components→sections / lib→components / dev-dep leak / orphan | 13 (6 type-only) / 3 / 1 / 1 |

---

## 2. Code analysis - what the numbers actually say

Measured with the bundle visualizer (`ANALYZE=1`) and a parser over `dist/stats.html`
rendered lengths, plus dependency-cruiser's module graph.

1. **The entry chunk is app code, not vendor code.** `index.js` (1544.5 KiB source)
   is ChatView 116.8 + Composer 73.4 + internal index 64.9 + BotWorkspaceRail 46.3 +
   voice 39.7 + ThreadSidebar 34.9 + ui 34.2 + ProjectCrewPanel 33.4 +
   ProjectDetailPanel 31.0 + VoiceControls 25.9 + WorkspaceVitals 25.4 + api 19.9.
   Vendor code is already in `react.js` / `icons.js`. Splitting the entry means
   moving *features* behind interaction boundaries, not vendors.
2. **`jsqr` is the single largest eagerly-loaded third-party module.**
   PeerNetworkSection carries jsqr 227.4 KiB source (+ qrcode helpers). It is
   needed only when the operator scans a QR code, yet
   `PeerConnectPanel.tsx:49` statically imports `canDecodeQr` from
   `@/lib/qr-decode`, which imports jsqr at module scope - while the same file
   already dynamic-imports the decoders at lines 633 and 695. One static import
   defeats the lazy boundary (Vite even prints `INEFFECTIVE_DYNAMIC_IMPORT`).
3. **No cross-chunk duplication.** 0 modules appear in more than one chunk; the
   Rolldown split graph is clean. Growth is real code, not bundler waste.
4. **The CSS growth is honest.** 209 `--color-*` declarations, 90 unique theme
   tokens - only what utilities reference. The v3→v4 delta is Tailwind v4's
   output shape, not an unused theme.
5. **react-router's "development" dist is not a win.** The installed package maps
   both conditions to byte-identical builds (376649 vs 376650 B); do not chase it.
6. **Compiler coverage is partial by construction.** The native compiler skips:
   17 suppression sites (ChatView:1766, ConversationGoalPanel:111, KanbanSection
   ×5, WorkflowsSection ×3, RunsSection, DashboardSection ×2, NotificationsBell,
   RunInspectorSection ×2, FolderPicker) and functions containing
   `try/finally` (a Rust-port TODO: BrowserSessionGate and others).
7. **All sections are lazy already.** 42 non-chat views load through the registry
   in ChatView; App.tsx lazily loads BotDetailView and DesignSystemView. The first
   load cost is the entry plus the first section, which is why item 1 matters.
8. **The virtualizer covers the four longest lists** (transcript, thread sidebar,
   inbox, subagent list). Short lists stay plain - correct per the research
   (find-in-page and variable-height caveats).
9. **PWA registration is injected unconditionally** (`injectRegister: auto` →
   `dist/registerSW.js`), including inside the Tauri webview where there is no
   real origin to cache.
10. **`vite.config.ts` still uses the deprecated `advancedChunks`** - every build
    prints `WARN advancedChunks option is deprecated, please use codeSplitting
    instead`. Rolldown 1.x documents `output.codeSplitting.groups` as the
    supported shape (priority/minSize/maxSize/minShareCount).

---

## 3. State of the art (researched 2026)

- **Vite 8/Rolldown**: `advancedChunks` deprecated; use `output.codeSplitting`.
  `rollupOptions` → `rolldownOptions`; the Oxc minifier and Lightning CSS are the
  defaults. Chunk graph changes are user-visible - verify initial route and lazy
  routes after any chunking change.
- **React 19.3 concurrent features**: transitions cannot control text inputs -
  keep the input state urgent and defer the expensive subtree
  (`useDeferredValue`); a deferred subtree only pays off when its consumer is
  `memo`ized. React 19.3 renders transitions independently.
- **React Compiler**: the native Oxc path (`oxc-transform-react`) is >10x faster
  than Babel; `compilationMode: 'annotation'` is the incremental option;
  `eslintSuppressionRules` controls which suppressions trigger bailouts; the
  bundle grows slightly by design - judge by re-renders, not bytes.
- **Code splitting**: route-level first, then heavy components by visibility
  (overlays, charts, editors) with deferred mounting; prefetch on hover/idle;
  `modulepreload` for what the first route truly needs.
- **Virtualization**: fixed-height rows are easy; variable heights need
  measurement; Ctrl+F cannot see unmounted rows - don't virtualize short lists.
- **INP**: attribute input delay vs processing vs presentation before optimizing;
  truth is in field data (web-vitals attribution), not lab runs.
- **Bundle sequence**: analyzer → oversized dependency → route split → lazy
  below-the-fold → browser target/polyfills → tree-shake → brotli.

---

## 4. The plan

Each case lists why, what, where, a code sketch, verification and effort.
Rules: one case per commit; never weaken a gate; `check:bundle --write` only with
a reviewed reason.

### Phase A - Toolchain truth (NEXT)

**FE-A1 · Migrate `advancedChunks` → `codeSplitting`** · effort S · risk low
- Why: the deprecated key is ignored if both are set and will be removed; the
  warning on every build trains people to ignore warnings.
- Where: `frontend/vite.config.ts` `build.rollupOptions.output.advancedChunks`.
- Code:
  ```ts
  output: {
    codeSplitting: {
      groups: [
        { name: "react", test: /node_modules(?:\/|\\)(?:react|react-dom|react-router|react-router-dom|scheduler)(?:\/|\\)/, priority: 20 },
        { name: "icons", test: /node_modules(?:\/|\\)lucide-react(?:\/|\\)/, priority: 10 },
      ],
    },
  },
  ```
- Verify: build output has no deprecation warning; chunk table identical to
  `bundle-budget.json` (react/icons still separate; byte delta within tolerance).

**FE-A2 · Compiler coverage: remove suppression bailouts** · effort M · risk med
- Why: 17 sites make the compiler skip whole components, including ChatView.
- Where: the 10 files listed in §2.6. Each suppression is a hooks bug in
  disguise: either an unnecessary disable (delete it), a stable-callback fix
  (`useCallback` at the definition), or a mount-only effect that needs the
  latest-ref pattern.
- Code (mount-only pattern, the honest replacement for `[]` + suppression):
  ```ts
  const initRef = useRef(initWorkspace);
  initRef.current = initWorkspace; // latest body, ref write outside the effect body is fine
  useEffect(() => { void initRef.current(); }, []);
  ```
- Verify: `bunx oxlint <file>` drops the `exhaustive-deps` finding; build log
  drops the `Suppression` diagnostic for that component; tests stay green.
- Do the easy deletions first (a suppression that isn't needed), then the
  ChatView mount effect last (largest).

**FE-A3 · `try/finally` compiler TODO** · effort S · risk low · blocked upstream
- Why: the Rust port does not lower `try/finally` yet; components using it are
  skipped (e.g. BrowserSessionGate).
- Action: no rewrite of working code for a compiler limitation. Record it, and
  re-check when `oxc-transform-react` updates. If a specific component would
  matter, restructuring `finally` into sequential cleanup is acceptable only when
  behavior is identical and covered by tests.

### Phase B - First-load budget (NEXT)

**FE-B1 · Lazy-load `jsqr` behind the scan action** · effort S · risk low · biggest single win
- Why: 227.4 KiB source is in the initial PeerNetwork section for a feature used
  only on scan.
- Where: `frontend/src/lib/qr-decode.ts`, `frontend/src/components/sections/PeerConnectPanel.tsx:49`.
- Code: move the availability flag out of the jsqr module:
  ```ts
  // lib/qr-decode-support.ts (new, no jsqr)
  export const QR_DECODE_AVAILABLE = true;
  // lib/qr-decode.ts
  export async function decodeQrFromImageData(image: ImageData): Promise<string | null> {
    const { default: jsQR } = await import("jsqr"); // chunk loads on first scan
    ...
  }
  ```
  Panel: `import { QR_DECODE_AVAILABLE } from "@/lib/qr-decode-support";` and
  await the decode calls it already awaits.
- Verify: `PeerNetworkSection.js` drops by roughly the jsqr share; a new
  `jsqr-*.js` chunk exists and is absent from `dist/index.html` preloads; the
  scan tests (image upload + camera frame paths) stay green.

**FE-B2 · Entry chunk: move interaction-only features out of ChatView** · effort L · risk med
- Why: index.js 883.9 KiB is the first paint cost. ChatView still owns Composer,
  BotWorkspaceRail, voice, ThreadSidebar, ProjectCrewPanel, ProjectDetailPanel,
  WorkspaceVitals as static imports.
- Where: `frontend/src/components/ChatView.tsx` import block; each feature
  already has its own module under `src/components/chat*`.
- Pattern (deferred mount, from the 2026 overlay guidance):
  ```tsx
  const VoiceControls = React.lazy(() => import("@/components/VoiceControls"));
  // render only when the voice surface is opened, inside <Suspense>
  ```
- Targets in order: VoiceControls + voice.ts (65.6 KiB source combined),
  ProjectDetailPanel (31.0), ProjectCrewPanel (33.4), BotWorkspaceRail (46.3) if
  it is not on the first screen.
- Verify: entry chunk shrinks; `dist/index.html` preload list does not grow;
  every moved surface has a render test; check:bundle re-recorded as a reviewed
  ratchet only if the total moves.

**FE-B3 · Resource hints for the first route** · effort S · risk low
- Why: `index.html` currently preloads react + icons; the first section chunk is
  discovered late.
- Where: a small Vite plugin reading the manifest (or `transformIndexHtml`).
- Code:
  ```ts
  transformIndexHtml(html, ctx) {
    const entry = Object.values(ctx.bundle ?? {}).find((f) => f.type === "chunk" && f.isEntry);
    const preload = entry?.imports ?? []; // add modulepreload links for react/icons only
  }
  ```
- Keep it to what the first route truly needs; over-preloading competes with the entry.

**FE-B4 · Idle prefetch of likely next sections** · effort S · risk low
- Why: section switches are instant once cached; the registry knows the
  most-opened views.
- Code:
  ```ts
  requestIdleCallback(() => { void import("@/components/sections/OverviewSection"); });
  ```
- Guard behind a saved preference or visibility check; measure network contention.

### Phase C - React runtime correctness (NEXT, ratchet)

**FE-C1 · `set-state-in-effect` triage (183)** · effort L · risk med
- Split into three piles and record each in the issue list:
  1. *external sync* (subscribe/fetch) - document as intended, keep;
  2. *derivable during render* - replace with a computation
     (`const active = items.find(...) ?? null` instead of effect + setState);
  3. *event-caused* - move the update into the handler that caused it.
- Only pile 2/3 change code. Never blanket-suppress.

**FE-C2 · `exhaustive-deps` (27) + unstable deps** · effort M
- Fix at the definition (`useCallback`/`useCallback` with real deps or hoist the
  function out of the component). The five `open*` functions in ChatView are the
  first batch: they are plain functions, so every effect that lists them re-runs
  each render.

**FE-C3 · Array-index keys (4)** · effort S
- `BotModelConfigPanel` items and `SafetyApprovalsPanel` guardrails: use the
  row's stable id (or index only when the list is append-only and static).

**FE-C4 · ChatView `react(refs)` / `react(purity)`** · effort M
- `Date.now()` during render (4 sites) → compute in the handler or store the
  timestamp when the event arrives. Ref reads during render → move into effects
  or derive the value.
- These are exactly the components the compiler currently cannot optimize; fixing
  them also increases compiler coverage.

### Phase D - Architecture and dead code

**FE-D1 · Depcruise layering** · effort M
- 13 components→sections (6 type-only): move the shared types to
  `src/lib/` (a layer both may import) or to `src/components/shared/`.
- 3 lib→components: invert - the component imports the lib util, not the reverse.
- 1 dev-dep leak `src/lib/ui-legibility-shots.mjs` imports `typescript`:
  move the file to `frontend/scripts/` (it is a tooling script) and port it to
  Tailwind v4's API in the same move.
- 1 orphan `src/lib/kanban-card-keyboard.ts`: it has a test - either wire it into
  `KanbanSection` or delete it together with its test in a reviewed change that
  states the premise is stale.

**FE-D2 · Knip export/type cleanup (571/313)** · effort L · batched
- Knip only sees `src/**`, so a name used solely by tests looks unused. Per name:
  check tests/scripts first, then de-export (keep the declaration, drop `export`).
- Batch by directory, gate each batch: `lib/` first (pure logic), then
  `components/`. Do not delete a file a test loads.

**FE-D3 · Duplicate exports (17)** · effort S
- Each module exporting both a named and a default of the same value: keep one
  (the named form) and update the import sites.

### Phase E - Accessibility (ratchet)

**FE-E1 · `prefer-tag-over-role` (34)** · effort M
- `role="radio"` on buttons → `<input type="radio">` where the control really is a
  radio; `role="dialog"` on divs → `<dialog>` (the overlay already renders a
  `<dialog>` child); `role="status"` → `<output>`.
- Some are legitimate (composite widgets) - each exception needs a written
  reason in the code, not a suppression.

**FE-E2 · axe in vitest** · effort S
- Run `vitest-axe` on the rendered sections that already have render tests; fail
  on serious/critical violations.

### Phase F - Delivery and PWA

**FE-F1 · Gate PWA registration in the Tauri webview** · effort S
- Why: `registerSW.js` is injected unconditionally; inside Tauri there is no real
  origin to cache and a stale worker can pin old assets.
- Where: `vite.config.ts` `VitePWA({ injectRegister: ... })` + a runtime check.
- Code:
  ```ts
  if (!("__TAURI_INTERNALS__" in window)) registerSW({ immediate: true });
  ```
  or `injectRegister: null` and register manually behind that check.
- Verify: `dist/registerSW.js` still exists for the web gateway; the desktop path
  skips registration (unit test on the guard predicate).

**FE-F2 · Early Hints from `phoenix-api`** · effort M · only if TTFB justifies it
- The backend serves precompressed assets; a `103` with
  `Link: </assets/react-...>; rel=modulepreload` saves one RTT on cold loads.
- Measure TTFB first; skip if the HTML shell is already fast.

### Phase G - Verification

**FE-G1 · Browser-based verification** · blocked here
- Playwright e2e and the dev-server smoke need a browser. When one is available:
  `bun run test:e2e` plus a Lighthouse run on the first route, recording LCP/INP/TBT.

**FE-G2 · Property tests for the hot reducers** · effort M
- `sse-reducer` (any event sequence never throws), `transcript-window`,
  `api-envelope` (with `fast-check`, already installed).

**FE-G3 · Performance baseline document**
- Record bundle totals, build time, and (when a browser exists) Web Vitals per
  route in `PHOENIX_PERFORMANCE_BASELINE.md`; every case above updates it.

### Phase S - Strict zero-warning program (NEXT, ratchet to zero)

Goal: `bun run lint` and `bunx oxlint .` report **zero** findings. The ratchet rule
stays: a rule flips to `error` only when its count is zero, never by suppression.
Full inventory captured 2026-12-19 (`.verification/*-full.log`):

| Linter | Rule | Count | Fix class |
|---|---|---|---|
| oxlint | react(set-state-in-effect) | 192 | triage: external-sync (document) / derivable (render) / event-caused (move to handler) |
| biome | noExplicitAny | 34 | real types at the boundary |
| biome | useTemplate | 30 | template literals |
| biome | useExhaustiveDependencies + unstable deps | ~27 | stabilize at the definition |
| biome | noNonNullAssertion | 13 | runtime narrowing instead of `!` |
| biome | noStaticElementInteractions | 9 | role/tabIndex/key handler or a real element |
| biome | useSemanticElements | 7 | native element where the role is a native one |
| biome | noArrayIndexKey | 6 | stable row id |
| oxlint | react(refs) | 6 | ref reads out of render |
| oxlint | unicorn(no-useless-fallback-in-spread) | 6 | drop the fallback |
| biome | noDescendingSpecificity | 5 | raise the general selector's specificity or lower the specific one |
| biome | useAriaPropsSupportedByRole | 5 | supported role or drop the attribute |
| biome | noForEach (callback returns a value) | 5 | `for...of` |
| oxlint | react(static-components) | 5 | hoist the component out of render |
| oxlint | eslint(no-unused-vars) | 5 | remove the binding |
| biome | useKeyWithClickEvents | 4 | keyboard handler on the same element |
| biome | noControlCharactersInRegex / oxlint no-control-regex | 6 | hex escapes (`\x00`) - same match, readable source |
| biome | noAssignInExpressions | 4 | split the assignment |
| oxlint | react(immutability) | 4 | restructure the self-referencing callback |
| oxlint | react(incompatible-library) | 4 | review per library |
| oxlint | unicorn(no-useless-spread) | 4 | drop the spread |
| oxlint | react(purity) | 4 | `Date.now()` out of render |
| oxlint | unicorn(no-new-array) | 3 | `Array.from` / literal |
| oxlint | react(preserve-manual-memoization) | 3 | deps must match the inferred set |
| biome | noShadowRestrictedNames ("escape") | 2 | rename the local |
| oxlint | react(no-children-prop) / no-did-update-set-state / typescript(no-this-alias) | 1 each | per case |
| biome | remaining (noExportFromTestFile, noReExportAll, ...) | rest | per case |

Execution order: mechanical rules first (spread, indexOf, unused, control-regex,
assign-in-expression, forEach, template), then type/a11y rules, then the
set-state-in-effect triage. One rule group per commit, each gated by
typecheck + tests + lint counts; the count table above moves down every commit.

### Phase H - Evaluated and rejected (decided-don't)

| Candidate | Verdict | Reason |
|---|---|---|
| TanStack Query | DECIDED-DON'T | The repo has its own tested read contract (`api.ts`, `useAsyncRead`, envelope coercers); no driver to replace it. |
| Zustand | EVALUATE after FE-B2 | Only if ChatView still has a giant shared state after the entry split; then for selection state only (`lib/stores/`). |
| Radix/Base UI overlays | EVALUATE per overlay | Adopt one primitive at a time where axe shows real defects (focus trap, typeahead). |
| Router removal | DECIDED-DON'T for now | react-router dev/prod dists are identical; the lazy routes already keep it out of the first paint. Revisit only if the react chunk dominates. |
| `compilationMode: annotation` | DECIDED-DON'T | The operator ratified full-mode compiler cost; annotation would trade coverage for bytes without a render measurement. |
| SSR/Next.js | DECIDED-DON'T | Desktop/Tauri SPA; server rendering buys nothing and breaks the architecture. |
| Preact/compat | DECIDED-DON'T | Risky for React 19 semantics; revisit only if the react chunk dominates after Phase B. |
| Icon registry | DECIDED-DON'T | Measured zero win earlier; Rolldown already tree-shakes lucide. |

---

## 5. Priority and dependencies

| Order | Case | Effort | Expected win |
|---|---|---|---|
| 1 | FE-A1 codeSplitting migration | S | removes a deprecation; locks current chunking |
| 2 | FE-B1 lazy jsqr | S | ~200 KiB source out of the PeerNetwork first load |
| 3 | FE-A2 suppression bailouts | M | compiler coverage on ChatView and 9 files |
| 4 | FE-B2 entry split | L | index.js 883.9 KiB → target ~700 KiB |
| 5 | FE-C2 exhaustive-deps | M | removes render churn; fewer stale closures |
| 6 | FE-C4 purity/refs | M | compiler coverage + real bug class |
| 7 | FE-D1 depcruise | M | architecture boundaries enforced |
| 8 | FE-C1 set-state-in-effect | L | INP; XSS-free by construction of the triage |
| 9 | FE-D2 knip | L | dead surface removed |
| 10 | FE-E1/E2 a11y | M | axe-clean sections |
| 11 | FE-F1 PWA gate | S | no stale worker inside Tauri |
| 12 | FE-B3/B4 hints + prefetch | S | cold-load RTT |
| 13 | FE-D3 duplicate exports | S | one name per value |

FE-B2 depends on FE-A1 (chunking must be on the supported key before moving
modules). FE-D2 should run after FE-B2 so moved code is not cleaned twice.

## 6. Verification protocol (every case)

1. `bun run typecheck` - exit 0.
2. `bun run test` - count must equal the recorded count (4728 at baseline) and 0 skipped.
3. `bunx vitest run` - 48/48 at baseline.
4. `bun run lint` - 0 errors; warnings must not increase without a recorded reason.
5. `bun run build` - green, with the PWA worker generated.
6. `bun run check:bundle` - within budget, or a reviewed `--write` in the same commit.
7. Case-specific measure (chunk size, warning count, depcruise rule, axe result).
8. Record the exact commands, counts and exit codes in the commit message.

## 7. Non-goals

- No new UI framework, no SSR migration, no second state library for server data.
- No suppression comments as a fix (`eslint-disable`, `biome-ignore`, `@ts-ignore`, `any` casts).
- No budget `--write` to hide a regression; only to record a reviewed change.
- No virtualizing short lists; no disabling the PWA to fix a build.
