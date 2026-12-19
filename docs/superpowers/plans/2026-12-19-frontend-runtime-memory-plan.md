# Phoenix Frontend Runtime-Memory & Remaining-Cost Plan (advanced)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn "memory is designed bounded" into "memory is measured and bounded", cap the last unbounded caches, and close the remaining runtime-cost items only where a measurement names them.

**Architecture:** A repeatable heap-measurement protocol run through the in-app browser, a tiny shared bounded-cache utility applied to the per-room caches, and regression tests for the eviction contract. Audio/QR worker work stays parked until the INP attribution proves a cost.

**Tech Stack:** React 19.3, TypeScript 7.1.2, in-app browser heap tools (`heap.snapshot`, `heap.compare`, `heap.query`), `node:test` + Vitest, TanStack Virtual.

**Spec:** `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md` (baseline), `docs/superpowers/plans/2026-12-19-frontend-full-optimization.md` (completed program).

## Global Constraints
- No suppression comments, no `as any`, no non-null `!`; never weaken a test.
- One case per commit, gate: typecheck 0 · unit suite (4779 baseline) · vitest (54) · build · bundle budget.
- Heap work needs the running app; a case without a measurement stays **OPEN**, never reported as passed.

## Review Focus
- An LRU must not evict the room currently open (its read would re-fetch on every switch).
- Evicting cached messages must not clear unread/seen state derived from them.
- A heap comparison measures retained size, not allocation spikes - two snapshots prove growth, not a leak.
- Every cache needs one owner; a second map of the same data is how caches drift apart.

---

## Evidence

| Fact | Value | Source |
|---|---|---|
| Per-room message cache | `Record<string, ChatMsg[]>` - grows with every room opened, cleared only on selection change | `useMessagesWorkspace.ts:183,702,856` |
| Rooms are read into it | only on a successful read | `:238` comment + `:856` |
| Debug log | bounded 200 entries | `debug-log.ts` |
| PWA runtime cache | bounded 120 entries / 30 days | `vite.config.ts` |
| Subscriptions | paired cleanups, StrictMode-tested | `tests/render/strict-mode-subscriptions.test.tsx` |
| Heap measurement | **none taken** | - |
| Main-thread audio | `lib/voice.ts` per-frame resampling | audit |

---

### Task 1: Heap-measurement protocol (no code change)

**Files:** `PHOENIX_PERFORMANCE_BASELINE.md` (record only).

- [ ] **Step 1:** With the app running and the backend responsive, open `http://127.0.0.1:3000` in the in-app browser.
- [ ] **Step 2:** `heap.snapshot` (baseline), then open and close 30 different rooms/conversations, then `heap.snapshot` again and `heap.compare` the two.
- [ ] **Step 3:** Record: total retained delta, and the top 10 classes by growth (`heap.summary`). Anything growing <-> consumed by `roomMsgs` is the target of Task 2.
- [ ] **Step 4:** Repeat once to prove reproducibility (two identical deltas ±10%).
Expected: growth concentrated in `ChatMsg` arrays (the per-room cache) if the leak is real; flat otherwise.

---

### Task 2: Bounded per-room cache

**Files:**
- Create: `frontend/src/lib/bounded-cache.ts`
- Modify: `frontend/src/components/messages/useMessagesWorkspace.ts`
- Test: `frontend/tests/unit/bounded-cache.test.mjs`

**Interfaces:**
- Produces: `boundedRecord<T>(record, key, value, limit): Record<string, T>` and `const DEFAULT_ROOM_CACHE_LIMIT = 20` used by the workspace hook.

- [ ] **Step 1: Write the failing test** - inserting 21 keys into a limit-20 record keeps the newest 20, drops the oldest, never drops the most recently *read* key (touch on read).
- [ ] **Step 2: Implement the pure helper** (one file, no React):

```ts
/** Insert/touch one key and evict the least-recently-used beyond `limit`. */
export function boundedRecord<T>(
  record: Readonly<Record<string, T>>,
  key: string,
  value: T,
  limit: number,
): Record<string, T> {
  const entries = Object.entries(record).filter(([existing]) => existing !== key);
  entries.push([key, value]);
  return Object.fromEntries(entries.slice(-Math.max(1, limit)));
}
```

- [ ] **Step 3:** In `useMessagesWorkspace`, replace `setRoomMsgs((prev) => ({ ...prev, [name]: room.messages }))` with `boundedRecord(prev, name, room.messages, DEFAULT_ROOM_CACHE_LIMIT)`, and touch the open room on selection. Keep the `:702` clear-on-switch behavior if tests pin it (check first).
- [ ] **Step 4:** Run the messages suites (`node --test tests/unit/messages-*.test.mjs`) - 207+ tests - plus the new one.
- [ ] **Step 5: Re-measure** with Task 1's protocol: the retained delta for `ChatMsg` must plateau instead of growing linearly with rooms opened.

---

### Task 3: Inspector / detail payload caps

**Files:** `frontend/src/lib/runs-inspector.ts`, `frontend/src/components/sections/RunInspectorSection.tsx` (only where a map persists across selections).

- [ ] **Step 1:** Find Map/array state that persists after a selection changes (grep `new Map`, `useState<Map`, module-level arrays). The `byModel`/`byId` maps at `runs-inspector.ts:649,845` are per-call (fine) - confirm, and cap anything that survives.
- [ ] **Step 2:** Apply the same bounded helper or explicit `slice(-N)` to each survivor, with a comment naming why N.
- [ ] **Step 3:** Gate as in Task 2.

---

### Task 4: Retained-closure audit

**Files:** event-handler sites in `ChatView.tsx`, `ThreadSidebar.tsx`, `useMessagesWorkspace.ts`.

- [ ] **Step 1:** Every `addEventListener`/subscription callback that closes over a large value (messages array, thread list) must read it through a ref (latest-ref) instead of capturing the array for the listener's lifetime.
- [ ] **Step 2:** Use the compiler's `react(refs)` findings as the map: each documented ref cache is intentional; each *capture* is a retention. Fix captures, leave caches.
- [ ] **Step 3:** Gate + re-measure.

---

### Task 5: Worker work - only with a driver

- [ ] **AudioWorklet for `lib/voice.ts`**: adopt only if the INP attribution (`vitals.inp` entries in the debug log) shows processing time during voice sessions. Otherwise stays parked.
- [ ] **jsQR Web Worker**: adopt only if a camera-scan session shows long tasks > 50 ms. Otherwise parked.
- [ ] Each starts as: reproduce with the browser's `cpu.start`/`cpu.stop`/`cpu.analyze`, record the hot function, then decide.

---

### Task 6: Browser verification baseline

- [ ] Record in `PHOENIX_PERFORMANCE_BASELINE.md`: Lighthouse scores (accessibility/best practices), DOM node count per view, and heap after Task 1's protocol.
- [ ] Add the numbers to the release checklist so a regression is visible.

---

## Priority
| # | Task | Effort | Expected |
|---|---|---|---|
| 1 | Heap protocol (Task 1) | S | the number that decides everything else |
| 2 | Bounded room cache (Task 2) | M | memory plateaus with rooms opened |
| 3 | Payload caps (Task 3) | M | same, inspector side |
| 4 | Retained closures (Task 4) | M | removes captures, not caches |
| 5 | Browser baseline (Task 6) | S | regression visibility |
| 6 | Worker work (Task 5) | L | only with a measured driver |

## Non-goals
- No `<Activity>`-hiding of views (unmount-on-navigate keeps resting memory low).
- No speculative worker rewrite of audio or QR without a profile.
- No cache without an eviction policy; no second cache of the same data.
