# Phoenix Frontend Full Optimization Plan (advanced, case-based)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Drive the frontend from "strict and fast" to "fully optimized, lightweight, zero-warning": the last lint findings fixed at the cause, the remaining long-task/INP risks instrumented and cut, and every speculative optimization either measured or rejected.

**Architecture:** React 19.3 SPA delivered by Vite 8 (Rolldown + Oxc) with the native Oxc React Compiler, Tailwind 4 + Lightning CSS, PWA via vite-plugin-pwa (gated in Tauri), TanStack Virtual on the four longest lists. Gates are Biome + Oxlint + `tsc` (Node 24) + `node:test` (4768) + Vitest (48) + dependency-cruiser (0) + a bundle budget that is a reviewed ratchet.

**Tech Stack:** TypeScript 7.1.2 (native compiler), React 19.3.1, Vite 8.4.4, Rolldown 1.x, oxc-transform-react 0.163, Tailwind 4.3.5, Lightning CSS 1.33, vite-plugin-pwa 2.0, @tanstack/react-virtual 3.15, Bun 1.5.0 (packages/scripts), Node 24 (tests/build).

**Spec:** `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md` (status tables), `FRONTEND_BUG_PREVENTION_PLAN.md` (rule rationale), `FRONTEND_STACK_ASSESSMENT.md` (tool decisions).

## Global Constraints

- No suppression comments ever: `eslint-disable`, `biome-ignore`, `@ts-ignore`, `@ts-expect-error`.
- No `as any`, `as unknown as T`, non-null `!`, `debugger`.
- Never weaken, delete or skip a test or a gate. A stale source pin is re-pinned to the canonical shape and the change is stated in the commit.
- Keep only measured wins; record every measurement in the commit message.
- Shared resources are serialized: one `vite build` at a time (per-case `--outDir dist-<case>`, deleted afterwards), Cargo with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.
- `check:bundle --write` only for a deliberate, reviewed change.

## Review Focus

- A source pin updated to match new code must keep its strength (assert the same behavior, not "something exists").
- An effect "fixed" for `set-state-in-effect` must not lose its cancellation guard or flip the order of a read and a write.
- A lazy boundary must not mount its chunk on first paint, and a Suspense fallback must not change what the user sees.
- De-exporting or deleting a lib symbol must be checked against tests and scripts first: knip cannot see the data-URL harnesses.
- Chunk-graph changes can reorder side-effectful modules: verify the initial route *and* every lazy route after a `codeSplitting` change.
- A memory-leak fix must keep the handler reference identical between add and remove.

---

## Task 1: Migrate `advancedChunks` to `codeSplitting`

**Files:**
- Modify: `frontend/vite.config.ts` (`build.rollupOptions.output.advancedChunks`)

**Interfaces:**
- Produces: the same two vendor groups (`react`, `icons`) under `output.codeSplitting.groups`; no other task depends on the key.

- [ ] **Step 1: Record the current chunk table**

Run: `cd frontend; bun run build; bun run check:bundle > .verification/budget-before.txt`
Expected: "Bundle within budget", 100 chunks.

- [ ] **Step 2: Replace the key**

```ts
rollupOptions: {
  output: {
    codeSplitting: {
      groups: [
        { name: "react", test: /node_modules[\\/](?:react|react-dom|react-router|react-router-dom|scheduler)[\\/]/, priority: 20 },
        { name: "icons", test: /node_modules[\\/]lucide-react[\\/]/, priority: 10 },
      ],
    },
  },
},
```

- [ ] **Step 3: Verify no deprecation warning and the same split**

Run: `bun run build 2>&1 | Select-String "advancedChunks|deprecated"`
Expected: no match.
Run: `bun run check:bundle`
Expected: exit 0; `react.js` and `icons.js` still separate; totals within the recorded tolerance.

- [ ] **Step 4: Commit**

```bash
git add frontend/vite.config.ts
git commit -m "build(frontend): migrate advancedChunks to codeSplitting"
```

---

## Task 2: Close the last 8 Biome findings

**Files:**
- `frontend/src/components/bots/BotModelConfigPanel.tsx` (array-index keys, 2)
- `frontend/src/components/bots/settings/SafetyApprovalsPanel.tsx` (array-index key, 1)
- `frontend/src/components/messages/PollComposer.tsx` (array-index key, 1)
- `frontend/src/components/chat/composer/ComposerVoice.tsx` (`role="group"`)
- `frontend/src/components/ui.tsx` (`role="radio"` on the card primitive)
- `frontend/src/components/Composer.tsx` (static element interaction, drag-drop container)
- `frontend/src/components/chat-shell/BotWorkspaceRail.tsx` (exhaustive deps, `membershipRefresh`/`projects`)

**Interfaces:**
- Consumes: the documented decisions in the advanced plan (positional editable rows; rich-content radio card).
- Produces: `bun run lint` with 0 warnings (excluding tests), or every remaining finding listed with a written reason.

- [ ] **Step 1: Array-index keys - carry a stable row id**

The owning draft types live in `src/lib` (`sampling`, `guardrails`). Give each row an id at creation (`crypto.randomUUID()` or a monotonic counter) and key by it:

```ts
<div key={row.id}>
```

Do not key by input value: it remounts the input on every keystroke.

- [ ] **Step 2: `ComposerVoice` group**

`role="group"` on a div with `aria-label` -> `<fieldset>` with a `<legend className="sr-only">`; reset the fieldset UA styles (`border-0 p-0 m-0 min-w-0`). Update the `composer-simplified` / `new-conversation-quiet` pins from `role="group"` to `<fieldset`.

- [ ] **Step 3: `ui.tsx` radio card**

`SelectableCard` is a rich-content radio: `<input type="radio">` cannot host card children. Keep `role="radio"` + `aria-checked` (valid WAI-ARIA composite) and add a one-line comment stating why the native element cannot replace it. The remaining warning is then a documented ratchet entry, not a silent one.

- [ ] **Step 4: `Composer` drop target**

The drag-and-drop container gets `onDragOver`/`onDrop`; the keyboard path is the attach control. Give it `aria-dropeffect`-free semantics by keeping it `aria-hidden`-neutral and documenting the keyboard path in a comment. If a role fits (`application` does not), use it; otherwise the finding stays recorded with the reason.

- [ ] **Step 5: `BotWorkspaceRail` deps**

Remove `membershipRefresh` and `projects` only if the effect body no longer reads them (they were kept because the Retry button and the documented "membership follows the project list" behavior read them). If the body reads them through refs now, drop the deps; otherwise keep the deps and the comment and record the finding.

- [ ] **Step 6: Gate**

Run: `bun run typecheck; bun run lint; bun run test`
Expected: typecheck 0; lint 0 errors and the recorded warning count; suite green.

- [ ] **Step 7: Commit**

```bash
git commit -am "chore(frontend): close the remaining biome findings at the cause"
```

---

## Task 3: Oxlint tail (42 findings) - triage table

**Files:** the files named in `.verification/oxlint-final.log`.

- [ ] **Step 1: Re-run and group**

Run: `cd frontend; bunx oxlint . 2>&1 | Select-String ": warning "`

- [ ] **Step 2: Per group**

| Group | Action |
|---|---|
| `react(incompatible-library)` (TanStack Virtual, 4) | Record: the compiler skips those components by design; replacing the virtualizer is a project, not a fix. |
| `exhaustive-deps` on layout measurement (3) | Record: measuring after every commit is the virtualizer contract; a dep list would freeze `scrollMargin`. |
| `prefer-tag-over-role` custom listboxes (~19) | Record: a native `select` cannot host search or rich rows; each has full keyboard handling (verified). |
| `set-state-in-effect` external sync (ChatView clock, workspace auto-open, thread history, useMessagesWorkspace reads, NetworkWaitBubbles poll, LionPet storage) | Record as external-sync with the reason; split any that mixes a derived display value with a side effect if it can be done without behavior change. |
| `react(refs)` in ChatView (1, `threadOwner` cache) | Leave: the ref is an async cache that intentionally does not re-render; converting to state changes the dependency graph. Record. |
| `typescript(no-this-alias)` in `lib/voice.ts` | Fix: replace `const self = this` with arrow functions or a `private` helper method. |
| ChatView mount-init suppression (1) | Fix with the latest-callback ref or `useEffectEvent`; it is the last compiler bailout we own. |

- [ ] **Step 3: Gate and commit**

Run: `bun run typecheck; bunx oxlint .` and confirm the remaining findings all have a written reason in the plan/backlog.
Commit: `chore(frontend): triage the oxlint tail with written reasons`

---

## Task 3b: `useEffectEvent` for the mount-init effect (last suppression)

**Files:** `frontend/src/components/ChatView.tsx`
- [ ] Move the mount effect body into `const initialiseWorkspace = useEffectEvent(async () => { ... })` and keep `useEffect(() => { void initialiseWorkspace().catch(...); }, [])`.
- [ ] Verify `bunx oxlint src/components/ChatView.tsx` loses the suppression note, `bun run typecheck` is 0, and the chat suites pass (`node --test tests/unit/chat-*.test.mjs`).

---

## Task 4: Effect-lifecycle audit (memory leaks)

**Files:** every file matching `useEffect` + `addEventListener|setInterval|setTimeout|subscribe|new WebSocket|ResizeObserver|IntersectionObserver` under `frontend/src`.

**Why:** the 2026 guidance is one rule - every setup has its opposite verb in the same closure, with the same handler reference. The `set-state-in-effect` warnings hide effects whose cleanup does not mirror setup.

- [ ] **Step 1: Inventory**

Run: `cd frontend; Get-ChildItem -Recurse src -Include *.ts,*.tsx | Select-String -Pattern "addEventListener|setInterval|new WebSocket|ResizeObserver|IntersectionObserver|\.subscribe\(" | Select-Object -Unique Path`

- [ ] **Step 2: For each hit verify the triplet**

setup acquires -> cleanup releases the *same* object -> no ref holds the resource across runs. The canonical failure:

```ts
// leaks: two different arrow functions
window.addEventListener("scroll", () => handle(value));
return () => window.removeEventListener("scroll", () => handle(value));
// fixed: one reference, or an AbortController signal
const onScroll = () => handle(value);
window.addEventListener("scroll", onScroll);
return () => window.removeEventListener("scroll", onScroll);
```

- [ ] **Step 3: Test the rule**

Add one harness test that mounts the shell twice (StrictMode double-invoke) and asserts exactly one listener/interval per resource using stubs - the plan's "one network read per resource" requirement.

- [ ] **Step 4: Gate and commit**

`bun run test; bunx vitest run` -> commit `fix(frontend): mirror every effect setup with its cleanup`

---

## Task 5: INP instrumentation (field evidence)

**Files:** `frontend/src/main.tsx`, `frontend/src/lib/debug-log.ts` (the existing bounded, redacted sink), `frontend/src/lib/perf.ts` (new).

**Why:** every INP fix must be attributed (input delay vs processing vs presentation) before code changes. Lab runs cannot reproduce the operator's interactions.

- [ ] **Step 1: Add `web-vitals` (attribution build) as a devDependency** (it is small and only imported in production builds behind the existing debug flag).
- [ ] **Step 2: Report INP with attribution into the debug log**

```ts
import { onINP, onLCP, onCLS } from "web-vitals/attribution";
onINP((metric) => debugLog.warn("vitals.inp", {
  value: Math.round(metric.value),
  target: metric.attribution.interactionTarget,
  inputDelay: Math.round(metric.attribution.inputDelay),
  processing: Math.round(metric.attribution.processingDuration),
  presentation: Math.round(metric.attribution.presentationDelay),
}));
```

- [ ] **Step 3: Verify** the log stays bounded and redacted; no prompt or token content is recorded (the existing debug-log contract).
- [ ] **Step 4: Commit** with the plan reference.

---

## Task 6: Resource hints and idle prefetch

**Files:** `frontend/vite.config.ts` (a small `transformIndexHtml` plugin), `frontend/src/components/ChatView.tsx` or the workspace registry.

- [ ] **Step 1:** Emit `modulepreload` for the `react` and `icons` chunks only (they are needed by the first route); verify `dist/index.html` does not grow beyond those two entries.
- [ ] **Step 2:** Prefetch the two most-opened section chunks during idle:

```ts
if ("requestIdleCallback" in window) requestIdleCallback(() => { void import("@/components/sections/OverviewSection"); });
```

- [ ] **Step 3: Verify:** build; `index.html` hint list; the prefetched chunks are absent from the first route's waterfall but present in the cache after idle.
- [ ] **Step 4: Commit.**

---

## Task 7: Property tests for the hot reducers

**Files:** `frontend/tests/property/` (Vitest + fast-check already installed).

- [ ] `sse-reducer`: any sequence of events never throws and always returns a state with the same message ids.
- [ ] `transcript-window`: windowing is monotone and never drops a message that is visible.
- [ ] `api-envelope`: coercers never throw on arbitrary JSON and never turn an absent value into a measured zero.
- [ ] Gate: `bun run test:property` (26 tests today + the new ones).

---

## Task 8: CSS and asset leanness

- [ ] `tailwind.config.cjs` content globs still omit `src/lib` where class strings live (`ui-catalog.ts`, `status-vocabulary.ts`). Add `"./src/lib/**/*.{js,ts,jsx,tsx,mdx}"`, rebuild, and diff the CSS: any newly generated class is a missing style that was silently absent before. Re-record the budget if it grows.
- [ ] Logo: `phoenix.avif` 8.96 kB already ships beside the 150 kB PNG; confirm every `<img>` uses the AVIF with a PNG fallback (picture) and explicit dimensions (CLS).
- [ ] Fonts: system stack only - do not add webfonts.
- [ ] Gate: build + budget + a visual check of the affected views.

---

## Task 9: Browser-dependent verification (blocked here)

- [ ] When a browser exists: `bun run test:e2e`; Lighthouse on `/` (performance), record LCP/INP/TBT/CLS in `PHOENIX_PERFORMANCE_BASELINE.md`; axe scan per workspace view.
- [ ] Until then this task stays unrun - never reported as passed.

---

## Task 10: Formatting adoption (optional, incremental)

- [ ] `bun run format` only on files touched by a change, never a repo-wide reformat in the same commit as behavior. The pre-commit hook is lint-only by design.

---

## Task 11: Re-evaluate after the above

- [ ] Zustand only if ChatView still owns a giant shared state after the entry split (`lib/stores/` for selection state only).
- [ ] `compilationMode: annotation` only if a profiler run shows the compiler's cost outweighs its benefit on cold components.
- [ ] Router removal only if the react chunk still dominates after Tasks 1-6.

---

## Priority

| # | Task | Effort | Expected outcome |
|---|---|---|---|
| 1 | Task 1 codeSplitting | S | removes the last deprecated build option |
| 2 | Task 2 last 8 biome findings | M | biome clean or every entry documented |
| 3 | Task 3b mount-init suppression | M | ChatView fully compilable |
| 4 | Task 4 effect audit | M | leak class closed with a test |
| 5 | Task 5 INP instrumentation | S | field evidence before INP fixes |
| 6 | Task 7 property tests | M | reducers proven against arbitrary input |
| 7 | Task 6 hints/prefetch | S | cold-load RTT |
| 8 | Task 8 CSS/assets | S | missing styles fixed or confirmed |
| 9 | Task 3 oxlint triage | M | every finding has a written reason |
| 10 | Task 9 browser verification | L | blocked without a browser |
| 11 | Task 10 formatting | S | optional |
| 12 | Task 11 re-evaluation | S | only with a measurement |
