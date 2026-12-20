# Phoenix Local-Desktop Frontend Plan (advanced, 2026-12-20)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Optimize the Phoenix frontend for what actually matters in a local-only desktop AI agent - idle cost, long-session memory, cold start, crash/data durability and main-thread smoothness - instead of web-deployment metrics.

**Architecture:** Tauri 2 shell (WebView2 on Windows, WebKit on macOS/Linux) loading a React 19 SPA served by the local phoenix-api. Measurements come from the in-app browser (heap, CPU, traces), the local debug log (web-vitals attribution) and the existing strict gate set.

**Tech Stack:** React 19.3, TypeScript 7.1.2, Vite 8 (Rolldown/Oxc), React Compiler (native Oxc), Tailwind 4, TanStack Virtual, web-vitals attribution, Tauri 2.12, Bun 1.5.

**Spec:** `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md`, `docs/superpowers/plans/2026-12-19-frontend-runtime-memory-plan.md`, `docs/superpowers/plans/2026-12-19-frontend-strict-compiler-plan.md`.

## Global Constraints
- No feature removal; every change behavior-preserving.
- No suppression comments, `as any`, non-null `!`; never weaken a test.
- One case per commit. Gates: `bun run typecheck` 0 · `node --test` (4789 baseline) · `bunx vitest run` (54) · `bun run build` · `bun run check:bundle`.
- Browser-measured cases need the running app; an unrun measurement is **OPEN**, never reported as passed.
- Cargo is serialized (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) and only one process at a time.

## Review Focus
- A paused poll must still refresh the moment its view becomes visible again (pause without catch-up is a stale-data bug).
- An interval kept "for safety" must name the state it updates; an interval with no visible consumer is a bug.
- Heap comparisons measure retained size after GC; two snapshots prove growth, not a leak.
- A cache without an eviction policy is unbounded; a cache with one must never evict what is currently open.
- Startup work must be inside the measured critical path before it is called an optimization.

---

## Profile: what matters for a local desktop agent (researched)

| Concern | Why it dominates locally | Evidence / source |
|---|---|---|
| **Idle CPU** | The window stays open for hours. Energy scales steeply: 1% CPU ≈ 10% more power than idle, 10% CPU ≈ 2× idle. | Apple Energy Efficiency guide; our 35 `setInterval` audit |
| **Long-session memory** | No tab reload ever resets state; WebView2 docs recommend heap snapshots, event-listener and detached-DOM checks for long-running pages. | Microsoft WebView2 performance guide |
| **Cold start** | Every launch pays it. Tauri 2 hello-world cold start is ~200-500 ms; the webview still runs the same JS. | Tauri 2 vs Electron 2026 benchmarks |
| **Crash resilience** | No server holds the truth; the local operator loses work if the UI dies. | Repo history store + Backup/Restore surface |
| **Main-thread smoothness** | A frozen UI on the operator's own machine is felt immediately; heavy work should live on the Rust side where possible. | WebView2/Tauri guidance ("heavy CPU work in the WebView" is a common mistake) |
| **Update path** | There is no deployment; the Tauri updater is the only delivery channel. | Update control + `/api/evolution/update-state` |

Deliberately **not** priorities locally (already documented as such): Brotli/zstd tuning, Early Hints, CDN cache headers, modulepreload micro-tuning, PWA offline completeness (the service worker is gated off inside Tauri by design).

Measured assets this plan starts from: entry 794.6 kB (921.75 before FE-B2), total JS 3942.3 KiB / 1183.1 gzip, CSS 150.6 / 23.4 gzip, PWA precache bounded to 2.43 MB, one shared 1 s clock, 4 virtualized lists, 0 lint errors, 0 dependency-cruiser violations, 4789 unit + 54 Vitest tests.

---

### Task 1: Idle-cost audit

**Files:** every file with `setInterval`/`setTimeout` chains (35 intervals measured), `src/lib/clock.ts`.

- [ ] **Step 1:** Enumerate every interval that can run while the window is idle (no run in flight, no message streaming): `Get-ChildItem -Recurse src -Include *.ts,*.tsx | Select-String -Pattern "setInterval\("`.
- [ ] **Step 2:** For each, record: cadence, what state it updates, whether a visible consumer exists when idle. Keep the table in this document.
- [ ] **Step 3:** Apply, per site: (a) no visible consumer -> remove or pause; (b) visible view but hidden document -> pause on `visibilitychange` (TeamOps already does); (c) long cadence with no active run -> back off (e.g. 30 s probe only while the view is open).
- [ ] **Step 4:** Add a test per paused poll: no tick while hidden, immediate refresh on show (the TeamOps test is the template).
- [ ] **Step 5:** Re-measure idle CPU with the Performance Monitor (or `cpu.start`/`cpu.stop` on an idle page for 30 s), record before/after.
- [ ] **Gate + commit.**

### Task 2: Heap measurement and the bounded room cache

**Files:** `docs/superpowers/plans/2026-12-19-frontend-runtime-memory-plan.md`, `src/lib/bounded-cache.ts` (new), `src/components/messages/useMessagesWorkspace.ts`.

- [ ] **Step 1:** Run the heap protocol (snapshot -> open/close 30 rooms -> snapshot -> compare) and record the retained delta.
- [ ] **Step 2:** Implement `boundedRecord()` (LRU insert/touch, limit 20) with its unit test; never evict the open room.
- [ ] **Step 3:** Apply to `roomMsgs` (and any other surviving cache found by the protocol), re-run the protocol, and confirm the delta plateaus.
- [ ] **Gate + commit** with the two measured deltas.

### Task 3: Cold start

**Files:** `src-tauri/tauri.conf.json` (only if a measured change is needed), `frontend/src/main.tsx`.

- [ ] **Step 1:** Measure time from process start to first interactive paint in the real Tauri window (not the dev server) - three runs, median.
- [ ] **Step 2:** Only if the number is poor (> 1 s): defer non-critical mount work (the perf/vitals installer runs after paint; verify), check whether the window shows before the webview paints, and whether the entry chunk's parse time dominates.
- [ ] **Step 3:** Record before/after; no speculative change without a number.
- [ ] **Gate + commit.**

### Task 4: Durability and crash recovery

**Files:** `src/lib/history-store.ts`, the Backup/Restore surface, `src/components/ErrorBoundary.tsx`.

- [ ] **Step 1:** Verify by test: a corrupted or truncated local history file surfaces an error and never silently resets the archive; Backup produces a file that Restore round-trips.
- [ ] **Step 2:** Verify a crashed section is contained by its ErrorBoundary without unmounting the shell (existing tests cover the boundary; add one for the section-level case if missing).
- [ ] **Step 3:** Record the recovery matrix (corrupt store / failed write / crashed section) in this document.
- [ ] **Gate + commit.**

### Task 5: Update path

**Files:** `src/components/UpdateControl.tsx`, `/api/evolution/update-state` consumer.

- [ ] **Step 1:** Verify the three states render honestly (up to date / update available / check failed) and that a failed check is never shown as "up to date".
- [ ] **Step 2:** Add the missing test if a state is unpinned.
- [ ] **Gate + commit.**

### Task 6: Main-thread audio (driver-gated)

- [ ] **Step 1:** Reproduce with the browser CPU profiler during a voice session (`cpu.start` -> speak -> `cpu.stop`/`cpu.analyze`).
- [ ] **Step 2:** Only if resampling/encoding is a hot function: move it to an `AudioWorklet` (voice.ts) with the existing frame contract unchanged.
- [ ] **Step 3:** Otherwise record the profile and close the case.

### Task 7: Field metrics ritual

- [ ] Keep `vitals.inp/lcp/cls` entries in the debug log (already wired); after each release review the worst entries and open a case for anything over INP 200 ms / LCP 2.5 s / CLS 0.1.
- [ ] Record the current values from one real session in this document.

---

## Priority

| # | Task | Effort | Expected outcome |
|---|---|---|---|
| 1 | Idle-cost audit (T1) | M | the biggest desktop cost: CPU/battery while open |
| 2 | Heap + bounded cache (T2) | M | memory plateaus instead of growing per room |
| 3 | Durability matrix (T4) | S | no silent data loss |
| 4 | Update path (T5) | S | the only delivery channel stays honest |
| 5 | Cold start (T3) | S | measured, changed only if poor |
| 6 | Audio worker (T6) | L | only with a profile proving it |
| 7 | Metrics ritual (T7) | S | regressions visible in the log |

## Measured so far (2026-12-20)

| Measurement | Value | Tool |
|---|---|---|
| Idle CPU on the landing view | **99.3% idle** - 10,014.9 ms idle of 10,081.6 ms over 10 s; ~7 ms/s of real work; no hot function above 1.6 ms | in-app browser CPU profile |
| Production JS heap at first paint | **13.3 MB** used, **678 DOM nodes** | in-app browser `performance.memory` |
| Heap after 10 view switches | snapshot exceeded the tool's 5 MiB compressed-transfer cap - growth indicated, class attribution not possible | in-app browser heap snapshot |
| Idle-cost audit | 23 poll sites through `followVisibility` (pause + catch-up), shared clock sleeps when hidden, `ThreadBatchRunBoard` backs off | code + timer tests (28 new) |
| Room cache | `boundedRecord()` LRU limit 20, open room never evicted | 8 TDD tests |

Still OPEN: heap class comparison (needs an uncapped DevTools session), cold-start timing in the real Tauri window, the audio CPU profile, and field INP/LCP/CLS.

## Non-goals
- No web-delivery work: CDN headers, Early Hints, zstd, PWA offline completeness.
- No `<Activity>`-hiding of views (unmount-on-navigate keeps resting memory low).
- No worker rewrite of audio or QR without a profile.
- No cache without an eviction policy; no second cache of the same data.
