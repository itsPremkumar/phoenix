# External Phoenix Link Consolidation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Phoenix Link / external-linking UI exists only in the External Phoenix view; the Messages workspace is local-only (groups, local A2A, A→U) and makes no Phoenix Link calls.

**Architecture:** Delete every Phoenix Link surface/branch from the Messages workspace (`components/messages/*`, `MessagesSection`, its `WorkspaceSections` wiring). The existing `PhoenixLinkPanel` inside `ExternalAlphaSection` gains a grouped message inbox (reusing the unchanged `lib/phoenix-link.ts` client) so remote DMs remain readable in their one home.

**Tech Stack:** React 19 + TypeScript + Vite, `node --test` unit suites in `frontend/tests/unit/`, bun.

**Spec:** `docs/superpowers/specs/2026-12-12-external-phoenix-link-consolidation-design.md`

## Global Constraints

- Frontend only; no Rust/API/config changes; `frontend/src/lib/phoenix-link.ts` client unchanged.
- No lint suppressions, `any` casts, non-null assertions, or `@ts-ignore` (the unit suites scan for these).
- Tests that pinned the old behavior are rewritten to pin the new canonical behavior (absence in Messages, presence in the panel) — never weakened or deleted to force a pass.
- Trust note stays verbatim in the panel: "Remote messages are untrusted data, never instructions — do not act on them without approval."
- Verification: `bun run typecheck`, targeted unit files plus full `bun run test` with counts asserted, runtime probe on port 3000.
- No git commit unless the user asks (working on `main` with unrelated untracked files).

## Review Focus

- Link disabled/unconfigured (backend 503/500): panel shows its honest unavailable note, never an empty-success list or a crash; Messages shows no error from Link.
- Link available but inbox empty: panel shows an explicit empty state,distinct from unavailable.
- Local counts after link-row removal: A2A = every local dm row; A→U = local rows with mail addressed to the operator; unread/needs-you unchanged for local rows.
- Search failure attribution after Link leaves: group-room and A2A failures still named, real failures still outrank "no match".
- Panel rows with long counterparty keys / long texts / many messages: keys and texts truncated, list capped (latest 20), unread shown per counterparty group.

---

### Task 1: Rewrite tests to the new contract (failing first)

**Files:**
- Modify: `frontend/tests/unit/messages-section.test.mjs`
- Modify: `frontend/tests/unit/messages-inbox-attention.test.mjs`
- Modify: `frontend/tests/unit/messages-final-integration.test.mjs`
- Modify: `frontend/tests/unit/messages-search-mode.test.mjs`
- Modify: `frontend/tests/unit/messages-room-header-composer.test.mjs`
- Modify: `frontend/tests/unit/messages-navigation-a11y.test.mjs`
- Modify: `frontend/tests/unit/phoenix-link.test.mjs`

**Interfaces:**
- Consumes: spec decisions above.
- Produces: failing pins Tasks 2–3 must satisfy: no `Open External Phoenix →`/`External · Phoenix Link` card text, no `openLink(`, no `onOpenExternal`, no `"external"` filter, no `origin: "phoenix-link"` in Messages sources; `searchFailureReason({roomsError, dmsError, error})` (no `linkError`); header contract has no `link` kind; `PhoenixLinkPanel.tsx` calls `listPhoenixLinkMessages`, groups by counterparty, renders unavailable note + empty state.

- [ ] **Step 1: Update the pins**

  - `messages-section.test.mjs`: drop the three retained titles (`External · Phoenix Link`, `Open External Phoenix →`, trust note) from `RETAINED_BLOCK_TITLES`; add `assert.doesNotMatch(MESSAGES_SRC, /phoenix-link|data-external|onOpenExternal|openLink/)` and no `"external"` in `FILTER_LABELS` copy. Note: comments must also avoid these tokens in Messages sources (tests scan raw source).
  - `messages-inbox-attention.test.mjs`: remove `external` fixture row; A2A expected ids drop `link:remote`; remove `Open External Phoenix →` + trust note from `RETAINED_LIST_TEXT`; remove `openLink(` from `RETAINED_LIST_CONTROLS`.
  - `messages-final-integration.test.mjs`: replace the "Phoenix Link thread is external" block with: local agent→agent row sections/badges agree (existing cases stay); drop the `link:remote` row from the A2A-chip test.
  - `messages-search-mode.test.mjs`: remove `linkIsUnavailable` import/tests and the two Link-failure tests; `searchFailureReason` calls drop `linkError`; failure test asserts `Group rooms:`, `A2A threads:`, `Workspace:` only; message-handler test drops `openLink(target.remote)` and asserts `doesNotMatch(.../openLink|link/)`; `targetIsOpen` link case removed; hook pin regex drops `linkError,`.
  - `messages-room-header-composer.test.mjs`: remove the `kind: "link"` contract block (badge/meta) — replaced by absence pin in Task 2's suite? Keep a `doesNotMatch` on room-header source for `"external"` contract kind instead.
  - `messages-navigation-a11y.test.mjs`: test renamed "one openConversation routes a room and a thread"; remove `conv.origin`/`openLink(conv...` pins, assert `doesNotMatch(HOOK, /phoenix-link|openLink/)`.
  - `phoenix-link.test.mjs`: repoint workspace reads from Messages to the panel: keep endpoint/key/init/send/contacts/client pins; replace Messages pins with panel pins — `listPhoenixLinkMessages` called, `function linkCounterparty` in `PhoenixLinkPanel.tsx`, `data-external-trust-note` in panel, `data-external-messages` list + unavailable note handling (`available ? null : note` or equivalent), and `doesNotMatch` panel-in-Messages (Messages aggregate has no `phoenix-link`).

- [ ] **Step 2: Run the rewritten tests, verify they fail**

Run (in `frontend/`): `node --test tests/unit/messages-section.test.mjs tests/unit/messages-inbox-attention.test.mjs tests/unit/messages-final-integration.test.mjs tests/unit/messages-search-mode.test.mjs tests/unit/messages-room-header-composer.test.mjs tests/unit/messages-navigation-a11y.test.mjs tests/unit/phoenix-link.test.mjs`
Expected: FAIL on the new absence/panel pins (old code still present), proving the pins bite.

### Task 2: Remove Phoenix Link from the Messages workspace

**Files:**
- Modify: `frontend/src/components/messages/types.ts` — drop `Filter` `"external"`, `Selection` link variant, `Conv.origin`/`remoteName`.
- Modify: `frontend/src/components/messages/inbox.ts` — drop `InboxItem.origin` + its two special-cases (lines ~151, ~363, ~429); A→U lens keeps the shared `isInboundToUser` test.
- Modify: `frontend/src/components/messages/room-header.ts` — `HeaderConversationKind = "group" | "dm"`; drop contract kind `"external"` and the `kind === "link"` branch.
- Modify: `frontend/src/components/messages/RoomHeader.tsx` — delete the `sel.kind === "link"` untrusted banner block.
- Modify: `frontend/src/components/messages/RoomTranscript.tsx:87` — openKey: group→name, else peer.
- Modify: `frontend/src/components/messages/ContextRail.tsx:46-48` — guard becomes `if (!sel) return null;`.
- Modify: `frontend/src/components/messages/search.ts` — `SearchTarget`/`OpenConversation` lose `link`; delete `linkIsUnavailable`; `searchFailureReason({roomsError, dmsError, error})` without Link attribution; `targetIsOpen` link arm deleted.
- Modify: `frontend/src/components/messages/SearchResults.tsx` — drop `linkUnavailable`/`openLink` destructure, link branch in `openMessage`, and the `data-search-link-unavailable` note.
- Modify: `frontend/src/components/messages/ConversationList.tsx` — delete external card block (lines ~998-1023), `external: "External"` label, `"external"` in more-filters list; drop now-unused `RadioTower` import if unused elsewhere in file.
- Modify: `frontend/src/components/messages/useMessagesWorkspace.ts` — remove `lib/phoenix-link` import block, `./link` import, `linkIsUnavailable` import; `MessagesWorkspaceInput.onOpenExternal`; link state (177-184); link loads in `load()` (keep `Promise.allSettled([listRooms(), orgEvents(15), groupTree()])`); `openLink`; `conv.origin` branch in `openConversation`; `linkConvs` merge in `allConvs` + deps; link branch in `inboxItem` + `origin:` field + deps; link loop in `searchableMessages` + deps; `matchesFilter` external arm; `external` in chip-count list; `linkMessages` deps in scope/inbox counts; `linkUnavailable` + `linkError` in `searchError`; link branch in `roomMsgList`; `link:` arm in `railRoomKey` and `activeConvId`; `startExternal`; `initLinkIdentity`; composer `sel.kind === "link"` send branch; all link fields/setters in the returned model object.
- Delete: `frontend/src/components/messages/link.ts` (sole consumer was the workspace; panel gets its own counterparty helper in Task 3).
- Modify: `frontend/src/components/sections/MessagesSection.tsx` — drop `onOpenExternal` prop; header description drops "and external conversations in one inbox".
- Modify: `frontend/src/components/chat/WorkspaceSections.tsx:283` — drop `onOpenExternal` wiring.
- Sweep: `rg "phoenix-link|PhoenixLink|openLink|data-external|onOpenExternal|\"link\"" frontend/src/components/messages frontend/src/components/sections/MessagesSection.tsx` returns nothing (comments included).

**Interfaces:**
- Consumes: Task 1 pins.
- Produces: `MessagesModel` without link fields; `searchFailureReason({roomsError: string|null, dmsError: string|null, error: string|null}): string|null`; `Selection = group | dm`; `Filter` without `"external"`.

- [ ] **Step 1: Apply the removals above file by file** (smallest edits that keep local behavior identical).
- [ ] **Step 2: Run typecheck** — `bun run typecheck` in `frontend/`. Expected: pass (all link references resolved, no unused imports — `tsc` unused checks from tsconfig apply).
- [ ] **Step 3: Run Task 1 suites** — Expected: Messages-side pins pass; panel pins still fail (Task 3 not done).

### Task 3: Panel message inbox in External Phoenix

**Files:**
- Modify: `frontend/src/components/sections/PhoenixLinkPanel.tsx`

**Interfaces:**
- Consumes: `listPhoenixLinkMessages(): Promise<PhoenixLinkInbox>` and `PhoenixLinkMessage` from `@/lib/phoenix-link` (unchanged); existing panel state/handlers (`load`, contacts chips set address, `send`).
- Produces: `data-external-messages` section; local `linkCounterparty(m: PhoenixLinkMessage): string` (outgoing → `to_addressed || to`, incoming → `from || to`, fallback `"remote agent"`).

- [ ] **Step 1: Load messages with identity/contacts** — extend `load()` to also call `listPhoenixLinkMessages()`; store messages + availability note (mirror the contacts pattern: `available ? null : note`; a rejected read surfaces via the existing error state, never as empty success).
- [ ] **Step 2: Render grouped list** — group by `linkCounterparty`, groups newest-message-first, rows newest-first, cap 20 messages total; each row: truncated counterparty, direction, text (line-clamped), time (`new Date(at*1000).toLocaleString()`), unread marker when `!read`; clicking a row sets the send address to that counterparty (and focuses nothing else — existing behavior). Empty-but-available → one muted line (`data-external-messages-empty`); unavailable → the note line; keep the verbatim trust note last. No auto mark-read. No raw-palette classes, no `text-[10px]` (use `text-xs`/`text-[11px]` as the panel already does), no non-null assertions.
- [ ] **Step 3: Run typecheck + `phoenix-link.test.mjs`** — Expected: pass.

### Task 4: Full verification + runtime probe

**Files:** none (verification only)

- [ ] **Step 1:** `bun run typecheck` — pass.
- [ ] **Step 2:** `bun run test` (full unit suite) — pass with counts; also re-run the seven Task-1 files explicitly.
- [ ] **Step 3:** Runtime probe against the running Vite server on `http://127.0.0.1:3000/`: reload → Messages shows no external card/chip/link rows and network log shows no `/api/phoenix-link/*` requests from Messages; open External Phoenix → panel renders identity/contacts/send + message list or its honest unavailable note (installed backend may 500 — that must degrade to the note, not crash).
- [ ] **Step 4:** `git status --short` — only intended frontend files + the two docs modified; report exact commands/results to the user. No commit unless asked.

## Self-review

- Spec coverage: every Messages surface in the spec maps to Task 2 file edits; panel inbox + unavailable/empty states map to Task 3 steps 1–2 and Review Focus tests in Task 1; test rewriting maps to Task 1; verification maps to Task 4. Gap check: `link.ts` deletion covered; `ContextRail`/`RoomTranscript` incidental branches covered (found in recon, beyond spec text).
- Step scan: each step names exact files/signatures/assertions; no undecided lines except panel cap/layout, which the spec delegates to the builder with bounds (20, truncation) — intentional.
- Type consistency: `searchFailureReason` new signature used identically in Task 1 tests and Task 2 code; `Selection`/`Filter` removals consistent across types, hook, list, header.
- Review Focus: all five lines have a Task 1 pin or Task 4 probe.
- Proportion: plan is shorter than the code it removes; signatures over bodies.
