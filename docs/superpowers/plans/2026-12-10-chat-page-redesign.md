# Chat Page Redesign Implementation Plan

> **Point-in-time document (2026-12-10).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. Execute one phase at a time; each phase leaves the app working.

**Goal:** Make the chat composer quiet by default, give every execution mode one home, make swarm an explicit mode of sending, and split the 3,800-line `ChatView` into focused modules without removing any feature.

**Architecture:** Extract the mode catalog first (pure data, no visual change), then simplify the composer, then consolidate the header/inspector and roster, then the new-conversation state and swarm preflight, then responsive/a11y hardening. Move-only commits precede behavior changes.

**Tech Stack:** React 19 + TypeScript + Vite + Tailwind 3, node:test, Playwright.

**Spec:** `docs/superpowers/specs/2026-12-10-chat-page-redesign-design.md`

## Global Constraints

- No feature, mode, panel, control or route is deleted. Every current option stays reachable; a retention test proves it.
- No `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!`, lint suppression, or test weakening.
- Semantic `agent-*` Tailwind classes only; no raw palette, no hex, no `text-[10px]`.
- No `window.confirm`; destructive actions use `ConfirmDialog`.
- A failed read is never rendered as an empty success.
- No backend or schema change in this plan.
- Frontend gates: from `frontend/`: `bun run typecheck`, `node --test tests/unit/*.test.mjs`, `bun run test:e2e` where a phase adds an e2e check.
- Every phase that changes UI gets the screenshot loop: open the route, capture the screenshot and accessibility snapshot, read console errors, list problems, fix, re-screenshot.

## Review Focus

- A mode disappearing from the UI after the catalog extraction.
- Swarm being dispatched accidentally, or becoming unreachable.
- A voice control hidden while the engine is available.
- The inspector losing a panel at narrow widths.
- A move-only refactor changing behavior.
- New-conversation chrome creeping back in.

---

### Task C0: Extract the chat execution-mode catalog

**Files:**
- Create: `frontend/src/lib/chat-modes.ts`
- Create: `frontend/tests/unit/chat-modes.test.mjs`
- Modify: `frontend/src/components/Composer.tsx`, `frontend/src/components/SwarmModeControl.tsx` (consume the catalog only; no visual change)

**Interfaces:**
- Produces: `ChatModeId`, `ChatModeGroup`, `ChatMode`, `CHAT_MODES`, `chatModeById(id)`, `chatModesByGroup()`, `chatModeFromSubagentValue(value)`, `subagentModeValue(id)`.

- [ ] **Step 1:** Read the current option list in `Composer.tsx` and the swarm values in `SwarmModeControl.tsx`; write them down exactly (value, label, description).
- [ ] **Step 2:** Write the failing test: every current option value appears exactly once in `CHAT_MODES`; ids are unique; each mode has a non-empty label and description; groups are `answer | delegate | multi-agent | swarm`; the subagent value round-trips (`chatModeFromSubagentValue(subagentModeValue(id)) === id`).
- [ ] **Step 3:** Implement `chat-modes.ts` with the catalog and helpers.
- [ ] **Step 4:** Replace the inline option lists in the two components with the catalog. No visual or behavioral change.
- [ ] **Step 5:** Run `node --test tests/unit/chat-modes.test.mjs`, the existing composer/swarm suites, and `bun run typecheck`. All green.
- [ ] **Step 6:** Commit: `refactor(frontend): extract the chat execution-mode catalog`.

---

### Task C1: Simplify the composer

**Files:**
- Create: `frontend/src/components/chat/composer/ComposerModes.tsx`
- Create: `frontend/src/components/chat/composer/ComposerModelChip.tsx`
- Create: `frontend/src/components/chat/composer/ComposerVoice.tsx`
- Modify: `frontend/src/components/Composer.tsx`, `frontend/src/components/ChatView.tsx` (props only)
- Test: `frontend/tests/unit/composer-simplified.test.mjs`

**Interfaces:**
- Consumes: `CHAT_MODES` from C0.
- Produces: `<ComposerModes value onValueChange swarm onSwarmChange />`, `<ComposerModelChip />`, `<ComposerVoice />`.

- [ ] **Step 1:** Write the failing test: the composer source renders the mode chip, the model chip and the core row; the modes sheet contains every `CHAT_MODES` id; "Send as swarm" is conditional on swarm being selected; voice controls are grouped and hidden when the engine is unavailable; APEX and workspace toggles live in the overflow menu.
- [ ] **Step 2:** Implement the mode chip + modes sheet (grouped, described, searchable if more than 8).
- [ ] **Step 3:** Implement the model chip and the grouped voice control; move APEX/workspace/advanced toggles into the overflow.
- [ ] **Step 4:** Swarm becomes a mode: the send button reads "Send as swarm" only while Swarm is selected; remove the standalone button.
- [ ] **Step 5:** Run the test, the existing composer tests, `bun run typecheck`; screenshot the new conversation, list problems, fix, re-screenshot.
- [ ] **Step 6:** Commit: `feat(frontend): simplify the chat composer`.

---

### Task C2: Header and one inspector

**Files:** Create `frontend/src/components/chat/ChatHeader.tsx`, `frontend/src/components/chat/ChatInspector.tsx`; modify `ChatView.tsx`.
- Move the Conversation/Files/Tasks/Knowledge/Agent tabs into the inspector; the header keeps identity, project, status and actions.
- The two right asides become inspector tabs; every panel stays.
- Test: every existing aside panel id is still rendered under some tab; screenshot at 1440/1024/768.
- Commit: `feat(frontend): consolidate the chat header and inspector`.

### Task C3: Roster sidebar role cleanup

**Files:** Create `frontend/src/components/chat/ChatRoster.tsx`; modify `ChatView.tsx`, `ThreadSidebar.tsx`.
- One roster for agents and chats; keep the workspace rail separate. No thread-loss.
- Test: the roster lists every thread the current sidebar lists; screenshot.
- Commit: `feat(frontend): give the chat roster one role`.

### Task C4: New-conversation state

**Files:** Modify the landing/empty-state component and `ChatView.tsx`.
- Greeting + three suggested starters + quiet mode/model chips. No swarm, voice or APEX until asked for.
- Test: a new conversation renders no swarm button and no voice buttons when unavailable; starters open a draft.
- Commit: `feat(frontend): quiet the new-conversation state`.

### Task C5: Swarm preflight and run card

**Files:** Create `frontend/src/components/chat/swarm/SwarmPreflight.tsx`, `SwarmRunCard.tsx`; modify `ChatView.tsx`.
- Preflight line above the composer while Swarm is selected; docked run card after dispatch; the full board opens on demand.
- Test: preflight shows mode/concurrency; dispatch still posts the same request; the board is not rendered when idle.
- Commit: `feat(frontend): add swarm preflight and run card`.

### Task C6: Responsive, accessibility and the final matrix

**Files:** the shell/composer/inspector modules.
- Breakpoints per the spec; focus order; ARIA tabs; reduced motion; 44px coarse targets.
- Screenshot matrix: 1440, 1024, 768 and 390 widths, light and dark; axe or manual a11y checklist.
- Commit: `feat(frontend): harden the chat layout`.

## Verification matrix

| Gate | Command | Applies |
|---|---|---|
| Types | `bun run typecheck` | Every task |
| Unit | `node --test tests/unit/*.test.mjs` | Every task |
| Mode retention | `chat-modes.test.mjs` + `composer-simplified.test.mjs` | C0, C1 |
| E2E | `bun run test:e2e` | C2-C6 |
| Screenshot | browser loop per phase | Every UI change |
