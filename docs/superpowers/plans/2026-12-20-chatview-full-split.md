# ChatView Full Split Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce `frontend/src/components/ChatView.tsx` (4,836 lines) to a thin orchestrator by moving each remaining concern into a focused module under `frontend/src/components/chat/`, preserving every line of behavior and every test assertion.

**Architecture:** One hook per concern, each with an explicit typed input/output interface and a docstring naming what it owns. ChatView keeps only composition (state owners that multiple hooks share, the render tree, the hook call order). Source-pin tests are re-anchored to the new module paths with byte-identical regexes in the same commit that moves the slice, so a pin never silently reads the wrong file.

**Tech Stack:** React 19.3, TypeScript 7.1.2, `node:test` data-URL harnesses (which slice source text between markers), Vitest render tests.

**Spec:** `docs/superpowers/plans/2026-12-20-frontend-large-file-splits.md` (the earlier split), `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md` (structure rules).

## Global Constraints

- **Nothing is deleted.** A block moves whole; only import lines change. Comments move with their code.
- Behavior identical: same exports from `ChatView.tsx` (or re-exported as the same binding), same hook order, same render output.
- No suppression comments, `as any`, `as unknown as T`, non-null `!`; never weaken a test.
- One task per commit. Gates per task: `bun run typecheck` exit 0 · `node --test tests/unit/chat-*.test.mjs` (210 baseline) · the specific suites whose pins moved · `bunx vitest run` · `bun run build` · `bun run check:bundle` within budget.
- Only one `vite build` at a time; scratch builds use `--outDir dist-<case>` and are deleted.

## Review Focus

- Hook order: an extracted hook is called at the exact position of the code it replaced.
- Shared state: if two hooks need the same `useState`, the state stays in ChatView and is passed down; never duplicate it.
- Pin migration: the path changes, the regex does not. A pin whose slice spans two files reads both sources in render order (the established pattern in `projects.test.mjs`).
- A helper that reads `ref.current` during render is a documented async cache - do not "fix" it into state without a measured reason.
- The current `chat/` modules must not import upward from `components/` (dependency-cruiser stays at 0).

---

## Current state (measured)

| Fact | Value |
|---|---|
| `ChatView.tsx` | 4,836 lines (was 5,025) |
| Already extracted to `chat/` | `use-inspector-wiring.ts` 188 · `use-bots-wiring.ts` 218 · `use-projects-wiring.ts` 90 |
| Remaining pinned slices (blockers for the next moves) | `projectDetailRequest`/`projectDetailNonceRef` (project-deep-links) · `projectBoardRequest`/`roomOpenRequest`/`companyOpenRequest`, `openProjectBoard`/`openRoomDetail`/`openCompany` (project-hub) · `ensureProjectWorkspace`, `handlePickProject`, `handleNewChat` (project-workspace) · `applyUrlTargets` (workspace-url) · active-bot restore (bot-thread-routing) · `openEmployeeBot` (company-employee-bot-links) · `handleNewChat` slices (history-store, initial-thread-selection) · `threadOwner` (the `/** Owner of a thread` marker) |
| Target | < 1,200 lines, each module < 400 |

---

### Task 1: Pin catalogue (no code change)

**Files:** none changed; the catalogue goes in this document.

- [ ] **Step 1:** `Get-ChildItem tests -Recurse -Include *.mjs,*.tsx | Select-String -Pattern "ChatView.tsx" -List` - every file that reads ChatView.
- [ ] **Step 2:** For each, list the slice markers (`source.indexOf("...")`, `between(source, a, b)`) and the target module that will own the slice.
- [ ] **Step 3:** Write the table below and commit it with the plan.

```markdown
| Test | Slice marker | Future owner |
|---|---|---|
| ... | ... | ... |
```

---

### Task 2: Navigation/URL wiring

**Files:**
- Create: `src/components/chat/use-navigation-wiring.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: `workspace-url` (`applyUrlTargets`)

**Interfaces:**
- Produces: `useNavigationWiring(input: { applyView; setView; setActiveContextTab; ... }): { applyUrlTargets }` - exact input list from the moved code.

- [ ] **Step 1:** Read the block: `applyUrlTargets` (the `useEffectEvent`), the popstate effect, the view seed.
- [ ] **Step 2:** Move it verbatim into the new hook, return what ChatView uses, call the hook at the same position.
- [ ] **Step 3:** Re-anchor `workspace-url`'s pin path only. Run `node --test tests/unit/workspace-url.test.mjs`.
- [ ] **Step 4:** `node --test tests/unit/chat-*.test.mjs` - 210/210.
- [ ] **Step 5: Gate + commit.**

---

### Task 3: Surface requests (project / room / company / employee bot)

**Files:**
- Create: `src/components/chat/use-surface-requests.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: `project-deep-links`, `project-hub`, `company-employee-bot-links`

**Interfaces:**
- Produces: `useSurfaceRequests(...): { openProjectBoard; openRoomDetail; openCompany; openProjectDetails; openEmployeeBot; projectDetailRequest; projectBoardRequest; roomOpenRequest; companyOpenRequest }` - the exact names the current code exposes.

- [ ] **Step 1:** Move the open/request block verbatim (requests, nonce refs, the handlers that write them).
- [ ] **Step 2:** Re-anchor the three pin files by path only. Run them.
- [ ] **Step 3:** Chat suites 210/210. **Gate + commit.**

---

### Task 4: Draft scope (`handleNewChat`, `handlePickProject`, `ensureProjectWorkspace`)

**Files:**
- Create: `src/components/chat/use-draft-scope.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: `project-workspace`, `history-store`, `initial-thread-selection`

- [ ] **Step 1:** Move the draft-scope block verbatim (the generation ref, the scoped project state, the three handlers).
- [ ] **Step 2:** The `/** Owner of a thread` docstring stays in ChatView (it is a slice marker for two suites) - if the move would carry it away, re-anchor those pins to the new path in the same step instead.
- [ ] **Step 3:** Re-anchor pins by path; run the three files; chat suites. **Gate + commit.**

---

### Task 5: Thread owner + active bot restore

**Files:**
- Create: `src/components/chat/use-thread-owner.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: `bot-thread-routing`, `history-store`

- [ ] **Step 1:** Move `threadOwner` (the async ref cache), the active-bot restore effect, `rememberBot` if it is not already in `useBotsWiring`.
- [ ] **Step 2:** Keep the ref-cache docstring with the code; do not convert it to state.
- [ ] **Step 3:** Re-anchor pins; run the suites. **Gate + commit.**

---

### Task 6: The send path (`sendMessage`, regenerate, edit)

**Files:**
- Create: `src/components/chat/use-send-message.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: `chat-request-error` (it slices `sendMessage` from ChatView and evals it)

- [ ] **Step 1:** Read `chat-request-error.test.mjs`'s slice markers first; the re-anchor is part of this task.
- [ ] **Step 2:** Move `sendMessage` verbatim plus its refs (`abortRef`, generation refs) - the shared refs stay in ChatView if other code reads them, and are passed in.
- [ ] **Step 3:** Re-anchor the harness to the new file (same markers, same assertions). Run it - all 27 cases.
- [ ] **Step 4:** Chat suites. **Gate + commit.**

---

### Task 7: Transcript / model wiring

**Files:**
- Create: `src/components/chat/use-transcript-wiring.ts`
- Modify: `src/components/ChatView.tsx`
- Test pins: the transcript/markdown suites (`fe-virtualize`, `transcript-window`, chat shell tests)

- [ ] **Step 1:** Move the transcript window state, the scroll/follow refs, the model/effort state that only the composer uses.
- [ ] **Step 2:** Keep `MessageItem` memo boundaries intact.
- [ ] **Step 3:** Re-anchor; run the suites. **Gate + commit.**

---

### Task 8: Final composition and documentation

- [ ] **Step 1:** With ChatView under the target, add a short header table to `src/components/chat/README.md`: one row per hook - name, owns, inputs, outputs.
- [ ] **Step 2:** Fix the `exhaustive-deps` warnings the split surfaced in the new hooks (10 recorded) one at a time, testing each.
- [ ] **Step 3:** Final gate: typecheck 0, full suite, vitest, build, budget, depcruise 0. Record the final line count in this document.
- [ ] **Step 4: Commit.**

---

## Priority

| # | Task | Effort | Outcome |
|---|---|---|---|
| 1 | Pin catalogue | S | makes every later move safe |
| 2 | Navigation wiring | M | unlocks `workspace-url` |
| 3 | Surface requests | M | unlocks 3 suites |
| 4 | Draft scope | M | unlocks 3 suites |
| 5 | Thread owner + bot restore | M | unlocks 2 suites |
| 6 | Send path | L | the biggest block, harness re-anchored |
| 7 | Transcript/model | M | remaining state |
| 8 | Composition + docs + dep fixes | S | final measurement |

## Non-goals
- No behavior change, no new features, no state moved into context just because it crosses a hook boundary (prop-passing stays).
- No module split by "lines moved" alone: each hook has one named responsibility.
