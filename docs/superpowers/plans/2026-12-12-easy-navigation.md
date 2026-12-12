# Easy Navigation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rail-first navigation on by default, one compact vitals line, Messages list always visible at ≥768px with a single filter row.

**Architecture:** Flip `ui.shell_v2` to default-on (explicit `enabled:false` still opts out; failed read keeps classic shell). Rewrite `AppRail` as a flat grouped list with a footer slot; hide `NavTabs`+full vitals in `WorkspaceNavHeader` when the rail is on; lower the Messages two-pane breakpoint to 768px; merge the three Messages chip rows into one primary row plus a More disclosure. No state-model, registry, or API changes.

**Tech Stack:** React 19 + TypeScript, existing tokens/patterns (`railGroups()`, `MasterDetail`, `PageHeader`), `node --test` suites.

**Spec:** `docs/superpowers/specs/2026-12-12-easy-navigation-design.md`

## Global Constraints

- No new dependencies; reuse `VIEW_REGISTRY`/`railGroups()` as the single grouping source.
- `NavTabs` component behavior unchanged in classic mode; registry ids/URLs/order untouched.
- No lint suppressions, `any` casts, or non-null assertions (suites scan for these).
- Tests pinning old shell/chip behavior are rewritten to the new canonical behavior, never weakened.
- No git commit unless the user asks.

## Review Focus

- `ui.shell_v2` explicitly disabled by the operator: classic shell returns exactly as before.
- Preference read fails (backend down): classic shell (no half-rendered rail).
- Narrow viewport (<768px): rail icon-only with accessible names; Messages single-pane with labelled Chats back button.
- Messages presets vs dimensions: every preset lands on the same `filter`/`scope` pair its old chip set, counts still measured by the same predicates.
- Rail footer vitals at tiny heights: list scrolls, footer stays pinned at the bottom.

---

### Task 1: Flat AppRail + compact vitals

**Files:**
- Modify: `frontend/src/components/shell/AppRail.tsx` (rewrite render; keep `useNarrowRail`)
- Modify: `frontend/src/components/WorkspaceVitals.tsx` (`compact` prop on `WorkspaceVitals` + `VitalsStrip`)
- Test: `frontend/tests/unit/app-shell-rail.test.mjs`, `shell-responsive.test.mjs`, `ui-cleanup-batch.test.mjs`, `ui-legibility.test.mjs`

**Interfaces:**
- Produces: `AppRailProps { activeView; onOpen; collapsed?; badge?: Partial<Record<WorkspaceView, number>>; footer?: ReactNode }`; flat list: group headings from `railGroups()`, one button per view (`data-rail-item`, `aria-current="page"` when active, badge pill when `badge[id] > 0`), footer slot pinned bottom (`mt-auto`).
- Produces: `WorkspaceVitals({ compact?: boolean })` / `VitalsStrip({ compact?: boolean })` — compact renders only Cluster 1 (gateway badge + version + readiness metric), still labelled; default render unchanged.

- [ ] **Step 1:** Rewrite the two test files' AppRail pins to the flat list (all views present without opening a menu; headings; footer slot; coarse-pointer sizing kept).
- [ ] **Step 2:** Run them; expect failure.
- [ ] **Step 3:** Implement flat rail (scrollable `flex-1 overflow-y-auto` list, ArrowUp/Down focus movement across `[data-rail-item]`, icon-only mode keeps `aria-label` + described tooltip) and vitals compact mode.
- [ ] **Step 4:** Run targeted suites + typecheck for these files' consumers.

### Task 2: Shell wiring — default-on rail, slim header

**Files:**
- Modify: `frontend/src/components/ChatView.tsx` (preference default, AppRail props, pass `railMode`)
- Modify: `frontend/src/components/chat/WorkspaceNavHeader.tsx` (`railMode` prop)
- Test: `app-shell-rail.test.mjs`, `chat-roster.test.mjs`

**Interfaces:**
- Consumes: Task 1 `AppRail` props, `WorkspaceVitals compact`.
- Produces: `WorkspaceNavHeader({ railMode?: boolean })` — when true, no `NavTabs`, no `WorkspaceVitals` row; slim row = `FreeCatalogMenu` + Settings button only.

- [ ] **Step 1:** Update tests: default-on unless `enabled === false`; failed read keeps classic; `railMode` hides NavTabs/vitals in header.
- [ ] **Step 2:** Run; expect failure.
- [ ] **Step 3:** Implement: preference effect `result.ok && result.value?.enabled !== false`; `<AppRail badge={{bots: bots.length, projects: projects.length}} footer={<WorkspaceVitals compact onOpenVitals={() => setView("vitals")} />} />`; header `railMode={shellV2}` (rename prop `shellV2` if clearer — builder settles, tests pin behavior not name... keep `railMode`).
- [ ] **Step 4:** Run targeted suites.

### Task 3: Messages two-pane from 768px

**Files:**
- Modify: `frontend/src/components/messages/layout.ts` (`rail: 1024 -> 768`, comments/table)
- Modify: `frontend/src/components/messages/RoomHeader.tsx` (back button `md:hidden`, visible "Chats" label)
- Test: `messages-navigation-a11y.test.mjs`

**Interfaces:**
- Produces: `messagesLayout(768..1279) === "rail-drawer"` (list column + conversation; rail is sheet), `messagesLayout(<768) === "single"`, `>=1280` unchanged.

- [ ] **Step 1:** Update boundary pins (767 single, 768 rail-drawer, 1023 rail-drawer, 1279 rail-drawer, 1280 three-column).
- [ ] **Step 2:** Run; expect failure.
- [ ] **Step 3:** Implement breakpoint + back-button class/label; update stale 768-1023 comments in ConversationList/MessagesSection only where they describe the sheet (they now describe <768 behavior).
- [ ] **Step 4:** Run suite.

### Task 4: Single Messages chip row

**Files:**
- Modify: `frontend/src/components/messages/ConversationList.tsx` (replace Scope+Filter+legacy-More rows with one primary row + More disclosure)
- Test: `messages-inbox-attention.test.mjs`, `messages-section.test.mjs`, `messages-final-integration.test.mjs`

**Interfaces:**
- Consumes: existing model fields `scope/setScope`, `filter/setFilter`, `inboxFilter/setInboxFilter`, `scopeCounts`, `inboxFilterCounts`, `chipCounts` (unchanged semantics).
- Produces: primary presets — All (`scope=all` + `setInboxFilter("all")`), Unread (`scope=all` + unread), Groups (`scope=groups` + all), Direct (`scope=direct` + `a2a`); More panel items: Needs you, A→U, Decisions, Blockers (legacy `setFilter`), Projects/Companies/Archived (`setScope` keeping lens). Active-preset derivation documented in code from `(scope, inboxFilter, filter)`.

- [ ] **Step 1:** Update retained-text/control pins to the single row (keep `direct: "A2A"`/`a2u: "A→U"` label pins — `FILTER_LABELS` record stays for More items).
- [ ] **Step 2:** Run; expect failure.
- [ ] **Step 3:** Implement the single row + More disclosure (reuse `moreFilters` state, `id="messages-more-filters"`, `CHIP_CLASS`, hidden/unsearched/A→U notes unchanged).
- [ ] **Step 4:** Run suites.

### Task 5: Full verification

- [ ] **Step 1:** `bun run typecheck` in `frontend/` — exit 0.
- [ ] **Step 2:** Targeted suites, then full `bun run test` — counts asserted, 0 fail.
- [ ] **Step 3:** Browser screenshots: desktop shell (rail + slim header), Messages with chat open at ~900px (list visible), Messages list (single row), narrow <768 (single pane + Chats back).
- [ ] **Step 4:** `git status --short` scoped to touched paths; report exact commands/results. No commit unless asked.

## Self-review

- Spec coverage: default-on rail (T2), flat rail (T1), footer vitals (T1+T2), slim header (T2), 768px two-pane (T3), single chip row (T4), verification incl. screenshots (T5). Pinned chats / `is:` syntax explicitly non-goals.
- Step scan: every step names files and checkable outcomes; preset mappings are the only undecidable-by-codegen part and are pinned exactly in T4.
- Type consistency: `AppRailProps` (T1) consumed verbatim in T2; `railMode` named once; `compact` prop name used identically in T1/T2.
- Review Focus: disabled-preference and failed-read cases pinned in T2 tests; narrow layouts in T1/T3 pins; preset equivalence in T4 pins; footer pinning asserted by structure (`mt-auto` scroll list) in T1 + screenshot in T5.
- Proportion: plan shorter than the diff it will produce (AppRail rewrite is the bulk).
