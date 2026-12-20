# Frontend Large-File Split Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce the four largest frontend files to focused modules by *moving* code - every line is preserved, no behavior changes, no feature removed - while keeping the full test suite green.

**Architecture:** Extract by responsibility, never by technical layer: a hook moves out whole, one panel moves out whole, and the original file keeps a thin composition surface. Where a section exports an API consumed by tests, the original path keeps a re-export so no importer changes unless the move is cleaner with it. Source-pin tests are re-anchored to the new path with their assertion unchanged.

**Tech Stack:** React 19.3, TypeScript 7.1.2, Vite 8, `node:test` harnesses (data-URL module loading), Vitest for render tests.

**Spec:** `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md` (structure rules), `docs/superpowers/plans/2026-12-19-frontend-full-optimization.md` (the earlier ChatView split this continues).

## Global Constraints

- **No code is deleted.** Every moved block keeps its exact code (comments included) except import lines that must change.
- Behavior is identical: same exports, same render tree, same hook order in the parent.
- No suppression comments, `as any`, non-null `!`; never weaken a test. A pin whose slice moved is re-anchored to the new file with the same assertion.
- One task per commit. Gates per commit: `bun run typecheck` exit 0 · `node --test tests/unit/*.test.mjs` (baseline 4854 tests, 0 failures) · `bunx vitest run` (61) · `bun run build` · `bun run check:bundle` within budget.
- Shared build: only one `vite build` at a time; agents use `--outDir dist-<case>` and delete it.

## Review Focus

- Hook order in the parent must not change when a hook moves out - the extracted hook is called at the same position.
- A re-export kept "for compatibility" must be the same binding, not a copy (no second source of truth).
- A pin that slices text between markers breaks silently when the marker moves - re-anchor the path *and* assert the same string.
- No file may import upward just to reach a moved helper (the dependency-cruiser rules stay at 0 violations).
- Each split is measured: the task is done only when the line counts moved and the suite count is unchanged.

---

## Task 1: `messages/useMessagesWorkspace.ts` (2,535 lines) - split by concern

**Files:**
- Create: `src/components/messages/use-room-list.ts`, `use-room-activity.ts`, `use-room-presence.ts`, `use-room-polls.ts`, `use-room-sse.ts`
- Modify: `src/components/messages/useMessagesWorkspace.ts` (composition only)
- Test: existing `tests/unit/messages-*.test.mjs` (unchanged)

**Interfaces:**
- Consumes: the `MessagesModel` type currently returned.
- Produces: `useMessagesWorkspace(model)` keeps its exact exported signature and return shape; the sub-hooks are internal.

- [ ] **Step 1: Record the baseline** - `node --test tests/unit/messages-*.test.mjs` (207 tests) and the line count.
- [ ] **Step 2:** Extract `use-room-sse.ts` (subscription + typing state) with the exact code block and its imports; parent calls it in the same position.
- [ ] **Step 3:** Run the messages tests - same count, same passes.
- [ ] **Step 4:** Repeat for `use-room-activity.ts` (poll + activity reads), `use-room-presence.ts`, `use-room-polls.ts`, `use-room-list.ts`, one extraction per commit-sized change, testing after each.
- [ ] **Step 5: Final gate** - typecheck 0, suite 4854, vitest 61, build, budget; record the new line count (target < 800).

## Task 2: `sections/TeamOpsSection.tsx` (2,861 lines) - one file per subtab

**Files:**
- Create: `src/components/teamops/worker-fleet-panel.tsx`, `groups-panel.tsx`, `inbox-panel.tsx`, `swarms-panel.tsx`, `arena-panel.tsx`, `jobs-panel.tsx`, `company-panel.tsx`
- Modify: `src/components/sections/TeamOpsSection.tsx` (tab switch + shared helpers only)
- Test: `tests/unit/teamops-design.test.mjs` and the other suites that read this file - re-anchor paths, keep assertions.

**Interfaces:**
- Produces: `TeamOpsSection` keeps its exported props and the `swarmActions(status)` export (tests import it) - re-export it from the section.

- [ ] **Step 1:** Baseline: test counts + `Select-String` the exported names the tests import.
- [ ] **Step 2:** Move `WorkerFleetPanel` (already a component, ~150 lines) to its file; import back. Test.
- [ ] **Step 3:** Move the arena panel, jobs panel, company panel, inbox panel, swarms panel, groups panel - one per step, testing after each.
- [ ] **Step 4:** Keep shared helpers (`swarmActions`, `rowStamp`, the mode table) in the section or a `teamops/shared.ts` if two panels need them.
- [ ] **Step 5:** Re-anchor source pins: each pin's read path changes to the panel file, the regex stays byte-identical.
- [ ] **Step 6: Final gate** and record the line count (target < 600).

## Task 3: `sections/ProjectsSection.tsx` (2,689 lines) - list / detail / panels

**Files:**
- Create: `src/components/projects/projects-list-panel.tsx`, `project-detail-panel.tsx`, `project-panels.tsx` (or the existing projects/ module that owns each surface - read first)
- Modify: `src/components/sections/ProjectsSection.tsx` (routing between panels)
- Test: `tests/unit/projects-*.test.mjs`, `project-*.test.mjs` - re-anchor paths only.

- [ ] **Step 1:** Baseline + list what the section exports (tests import `ProjectBot` etc.).
- [ ] **Step 2:** Extract the detail panel (the biggest JSX block) first; test.
- [ ] **Step 3:** Extract the conversation list rows and the staffing panel; test after each.
- [ ] **Step 4:** Re-anchor pins; run the full suite.
- [ ] **Step 5: Final gate** and record the line count (target < 600).

## Task 4: `components/ChatView.tsx` (4,895 lines) - the remaining wiring

**Files:**
- Create: `src/components/chat/use-bots-wiring.ts`, `use-projects-wiring.ts`, `use-inspector-wiring.ts` (names follow the existing chat/ modules)
- Modify: `src/components/ChatView.tsx`
- Test: chat suites + the 50+ files that read ChatView's source - pins re-anchored, assertions unchanged.

- [ ] **Step 1:** Baseline (210 chat tests) and record which hooks the file owns.
- [ ] **Step 2:** Extract one wiring hook at a time, keeping call order in the parent. After each: `node --test tests/unit/chat-*.test.mjs`.
- [ ] **Step 3:** Because many pins slice ChatView's text, run the full suite after each extraction and re-anchor only the moved slices.
- [ ] **Step 4: Final gate** and record the line count (target < 3,000 for this task; a later task continues).

## Task 5 (optional, only after 1-4 are green): the 2,400-line views

Same procedure for `WorkflowsSection`, `MemorySection`, `KanbanSection`, `ProjectInspectorSection`, `WorkforceSection` - one panel per file, pins re-anchored. Do not start until Tasks 1-4 are merged and green.

---

## Self-review notes

- Every task lists the exact gate and an unchanged test-count expectation, so a split that silently loses a test is caught.
- Re-pins are limited to path strings: assertion regexes stay byte-identical.
- The plan never deletes a block: extraction means "create the new file with the block, replace it in the parent with the call".
