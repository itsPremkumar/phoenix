# Frontend typecheck & test-contract remediation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate every TypeScript error and every source-contract test failure recorded in the Phoenix frontend logs, and lock the fixes behind regression gates.

**Architecture:** Keep `exactOptionalPropertyTypes: true` and fix each failure at its owning boundary: shared primitive prop contracts first, then call sites, then wire/DTO mappers, then state updaters. Source-regex tests are satisfied by making the real source match the contract; a regex may only be replaced by an equivalent behavioral assertion that is reviewed as a strengthening, never deleted.

**Tech Stack:** React 19 + TypeScript 5.7 (`tsc --noEmit`), Node 24 test runner (`node --test tests/unit/*.test.mjs`), bun 1.4.4 for scripts.

**Spec:** `.tmp/log-bug-report.md` (complete 166-error inventory + 6 test-contract failures extracted from `typecheck-errors.txt`, `tc2–tc5.txt`, `test-run*.txt`).

**Current state (2026-12-12):** both gates are green (`bun run typecheck` exit 0; `node --test` 3905/3905 pass). The 2026-12-09 logs also end green. This plan is therefore the remediation playbook for the recorded failures *if they regress*, and the regression-hardening tasks apply now. Task 0 re-establishes which failures are actually present before any fix task runs; a task with zero present failures runs its verification step only.

## Global Constraints

- `exactOptionalPropertyTypes: true` stays enabled. Never add `@ts-ignore`, `@ts-expect-error`, `as any`, `as unknown as T`, non-null `!`, `eslint-disable`, or weaken `tsconfig`.
- Never delete, skip, or loosen a test to make it pass; a filter matching nothing is a failure, not a pass.
- One source of truth per behavior: normalize wire payloads in the decoder, not in components.
- Every task ends with `bun run typecheck` exit 0 and, when it touches runtime behavior, the owning unit test file green.
- Final gate: `node --test tests/unit/*.test.mjs` exit 0 with the full suite count asserted from output (3905 at plan time).
- Commit per task with a conventional message; never commit generated logs or `.tmp` artifacts.

## Review Focus

1. A wire field that is **absent** vs **null** – must decode to the domain's one honest representation, never default to `0`, `""`, or `false` (see `memory.ts`, `comm.ts`, `war-room.ts` fixes).
2. A **callback left undefined** at runtime – optional call must be guarded (`onX?.()`) or the prop must be total; a type widening must not create a runtime call on undefined.
3. **Request bodies**: `undefined` keys are dropped by `JSON.stringify`; confirm the Gateway treats absent and undefined identically before spreading conditionally (`CompanyWorkspacePanel`, `KanbanSection`, `WorkflowsSection`).
4. **DOM attributes**: `aria-current`, `disabled`, `title` must receive DOM-legal values (`undefined` is legal; `"page" | undefined` passed as a boolean-union prop is not).
5. **Source-regex tests**: they can pass while behavior is wrong and fail while behavior is right; any change to a regex must be reviewed as a contract change, never as a convenience.

---

## Fix policy (rules A–E)

Every task applies exactly one of these, chosen per site:

- **Rule A – omit the key (payload/state builders):**
  `...(value !== undefined ? { key: value } : {})`
- **Rule B – widen the prop when absent and undefined are semantically identical:**
  `prop?: T | undefined;` (React props, SSE option bags). Never widen a prop whose `undefined` would mask a real missing value.
- **Rule C – normalize at the decoder:** `field: raw.field ?? null` (nullable domain) or omit (optional domain). One mapper per module owns the decision.
- **Rule D – RequestInit:** `signal: signal ?? null`, `body: body ?? null` (the DOM type accepts `null`).
- **Rule E – state updaters:** return `Partial<T>` patches that omit undefined keys; never a full literal carrying `undefined`.

---

## Task 0: Baseline reproduction

**Files:** none (creates `.tmp/typecheck-baseline.txt` only if red).

**Interfaces:**
- Consumes: the inventory in `.tmp/log-bug-report.md`.
- Produces: the present-failure set that decides which later tasks are fix tasks vs verification-only.

- [ ] **Step 1: Typecheck baseline**

Run (in `frontend/`): `bun run typecheck; Write-Output "EXITCODE=$LASTEXITCODE"`
Expected: `EXITCODE=0`. If non-zero, save the output to `.tmp/typecheck-baseline.txt` and map each diagnostic to its task below.

- [ ] **Step 2: Test baseline**

Run: `node --test tests/unit/*.test.mjs; Write-Output "EXITCODE=$LASTEXITCODE"`
Expected: `EXITCODE=0` and a summary with `fail 0`. Assert the test count from the output (3905 at plan time); a count below it means silently missing test files – stop and report.

- [ ] **Step 3: Record the present set** at the top of this file (checked/unchecked task list). Tasks with no present diagnostics become verification-only. No commit.

---

## Task 1: Shared primitive prop contracts (11 errors)

**Files:**
- Modify: `frontend/src/components/ui.tsx:490`
- Modify: `frontend/src/components/TaskList.tsx:226`
- Modify: `frontend/src/components/WorkspaceVitals.tsx:391,489,573,618`
- Modify: `frontend/src/components/bots/settings/section-ui.tsx:68,88,113,152,184`

**Interfaces:**
- Consumes: nothing.
- Produces: widened prop contracts used by Tasks 2–5:
  - `Button`: `title?: string | undefined; disabled?: boolean | undefined;`
  - `Badge`: `tone?: BadgeTone | undefined;`
  - `Stat`: `sub?: string | undefined;`
  - `Section`: `hint?: string | undefined; note?: string | undefined;`
  - `WorkspaceVitals`: `onOpenVitals?: (() => void) | undefined;` and the card's `onOpen?: (() => void) | undefined;`
  - `TaskList` metric row: `className?: string | undefined;`

- [ ] **Step 1: Reproduce** – `bun run typecheck` and confirm the 11 diagnostics at the lines above (Rule B: absent and undefined render identically).
- [ ] **Step 2: Widen each optional prop to `T | undefined`** in the primitive's own props type (one edit per primitive, not per call site). `ui.tsx:490` is a `disabled: boolean | undefined` pass-through – widen the `Button` prop, do not coerce.
- [ ] **Step 3: Verify** – `bun run typecheck; Write-Output "EXITCODE=$LASTEXITCODE"` → `EXITCODE=0`; `node --test tests/unit/ui*.test.mjs` (or the owning primitive tests) → pass.
- [ ] **Step 4: Commit** – `fix(ui): accept undefined for optional primitive props`.

---

## Task 2: Chat surface (25 errors)

**Files:**
- Modify: `frontend/src/components/ChatView.tsx:718,778,2360,2599,3078,3082,4148,4204,4333,4572,4728`
- Modify: `frontend/src/components/Composer.tsx:1314,1338,1472`
- Modify: `frontend/src/components/DelegationPlanPreview.tsx:67`
- Modify: `frontend/src/components/swarm-ops/SwarmOpsStrip.tsx:71`
- Modify: `frontend/src/components/workspace/CompanyWorkspacePanel.tsx:217,333,568,569`
- Modify: `frontend/src/components/chat-shell/BotWorkspaceRail.tsx:693`
- Modify: `frontend/src/components/chat-shell/ChatShell.tsx:65`
- Modify: `frontend/src/components/chat-shell/Honest.tsx:105,202`
- Modify: `frontend/src/components/chat-shell/ProjectContextHeader.tsx:155`

**Interfaces:**
- Consumes: Task 1's widened primitives.
- Produces: `SwarmRunBoardProps.swarmId?: string | undefined` (board renders its empty state when absent) – required by Task 8/T4.

- [ ] **Step 1: Reproduce** the 25 diagnostics with `bun run typecheck`.
- [ ] **Step 2: Apply per family:**
  - `ChatView:718,778` → Rule A on the `setProjectDetailRequest` / company-request literals (`tab`, `panel` omitted when undefined). `ChatView:2360,2599` → Rule A for `ChatMessage` optional fields (`autonomousDetection`, `thinking`, `toolCalls`, `runId`).
  - `ChatView:3078,3082` → Rule E: patch `{ ...(rating !== undefined ? { rating } : {}) }`.
  - `ChatView:4148` → `?? null` for `botRole`/`botAvatar` (target is `string | null`). `ChatView:4204` → adapt `onRetry` to the prop's `() => void` (`onRetry={onRetry ? () => { void onRetry(); } : undefined}`) or widen the prop to accept a promise-returning callback (decide by who owns the contract; document in the commit).
  - `ChatView:4333` → make `swarmId` optional on `SwarmRunBoardProps`, pass `swarmId={pinnedSwarmId ?? undefined}` (also T4). `ChatView:4572,4728` → Rule B (`botDisplayName`, `message`).
  - `Composer:1314,1338,1472` → Rule B on `ModelMenuProps.onRefresh`, `InsertMenuProps.onAttach`, `VoiceControlsProps.onVoiceTranscript` (or conditional spread at the call site).
  - `DelegationPlanPreview:67` → Rule B on `PlanInputs` measured fields.
  - `SwarmOpsStrip:71` → `evidence?: string | undefined` on `ConsensusVoteInput`.
  - `CompanyWorkspacePanel:217,333,568,569` → Rule A (`tagline`, `project_id`, `projectId`, `roomName`).
  - `BotWorkspaceRail:693` / `ChatShell:65` / `ProjectContextHeader:155` → thread the handler literally (Task 8 T5/T6) and resolve the `| undefined` conflict by making the handler total at its owner or widening the receiving prop to `((...) => void) | undefined`; see Task 8 decision note.
  - `Honest:105,202` → Rule B (`windowSeconds`).
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/chat*.test.mjs tests/unit/swarm-run-board.test.mjs tests/unit/project-deep-links.test.mjs`.
- [ ] **Step 4: Commit** – `fix(chat): resolve exactOptionalPropertyTypes errors in chat surface`.

---

## Task 3: Bots settings panels (12 errors)

**Files:**
- Modify: `frontend/src/components/bots/BotCreateDialog.tsx:76`
- Modify: `frontend/src/components/bots/BotGallery.tsx:485,755`
- Modify: `frontend/src/components/bots/BotLivenessStrip.tsx:117`
- Modify: `frontend/src/components/bots/BotModelConfigPanel.tsx:207,714`
- Modify: `frontend/src/components/bots/BotRoutinesPanel.tsx:128`
- Modify: `frontend/src/components/bots/settings/BotLogsPanel.tsx:209`
- Modify: `frontend/src/components/bots/settings/ProvidersKeysPanel.tsx:138,421`
- Modify: `frontend/src/components/bots/settings/SafetyApprovalsPanel.tsx:281`
- Modify: `frontend/src/components/bots/settings/ToolsSkillsPanel.tsx:314`

**Interfaces:**
- Consumes: Task 1's `Button`/`Badge`/`Section` widened props.
- Produces: nothing used later.

- [ ] **Step 1: Reproduce** the 12 diagnostics.
- [ ] **Step 2: Fix** – DOM pass-throughs (`title`) rely on Task 1; payload drafts (`BotCreateInput.template`, `BotRoutineDraft.cron/interval_seconds`) use Rule A; `BotLivenessStrip.onRetry` and `BotProfileCardProps.working` use Rule B (`working?: WorkingStatus | undefined` only if the card renders absence honestly, else `?? null`).
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/bot*.test.mjs`.
- [ ] **Step 4: Commit** – `fix(bots): resolve optional-property errors in bot panels`.

---

## Task 4: Sections batch A (25 errors)

**Files:**
- Modify: `frontend/src/components/sections/BotOpsSection.tsx:157`
- Modify: `frontend/src/components/sections/CompanySection.tsx:217,290,458,470,477,1415`
- Modify: `frontend/src/components/sections/CompletionSection.tsx:609,1305`
- Modify: `frontend/src/components/sections/DashboardSection.tsx:90,100`
- Modify: `frontend/src/components/sections/EffectsSection.tsx:337`
- Modify: `frontend/src/components/sections/ExecutionModesSection.tsx:70`
- Modify: `frontend/src/components/sections/ExternalAlphaSection.tsx:185`
- Modify: `frontend/src/components/sections/GroupProfilePanel.tsx:460,495,496,498`
- Modify: `frontend/src/components/sections/IntegrationSection.tsx:110,234`
- Modify: `frontend/src/components/sections/IntelligenceSection.tsx:157,353`
- Modify: `frontend/src/components/sections/KanbanSection.tsx:657,1229,1416`

**Interfaces:**
- Consumes: Task 1 primitives.
- Produces: nothing used later.

- [ ] **Step 1: Reproduce** the 25 diagnostics.
- [ ] **Step 2: Fix** – repeated shapes first: `tone={maybe}` → Task 1 Badge; `title={maybe}`/`hint={maybe}`/`sub={maybe}` → Task 1; callback props (`onOpenProjectDetails`, `onOpenRoom`, `onReview`, `onOpenEmployeeBot`) → Rule B or conditional spread; query drafts (`ScopeListQuery.status`, `SideEffectListQuery`, `SubstrateFilters`) → Rule A; `KanbanSection:657` payload `comment` → Rule A; `GroupProfilePanel:495–498` → `?? null` (target is `string | null`).
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/company*.test.mjs tests/unit/kanban*.test.mjs tests/unit/group*.test.mjs`.
- [ ] **Step 4: Commit** – `fix(sections): resolve optional-property errors in sections batch A`.

---

## Task 5: Sections batch B (44 errors)

**Files:**
- Modify: `frontend/src/components/sections/AgentsSection.tsx:67`
- Modify: `frontend/src/components/sections/AuditLogPanel.tsx:40`
- Modify: `frontend/src/components/sections/MemorySection.tsx:440,546,567,667`
- Modify: `frontend/src/components/sections/MessagesSection.tsx:2378,2914,4088,4537,4586,4707,4736`
- Modify: `frontend/src/components/sections/OverviewSection.tsx:174`
- Modify: `frontend/src/components/sections/ProjectInspectorSection.tsx:341,479,1176,2117,2125,2129`
- Modify: `frontend/src/components/sections/ProjectsSection.tsx:666,1210,1620`
- Modify: `frontend/src/components/sections/ReliabilitySection.tsx:52`
- Modify: `frontend/src/components/sections/RunInspectorSection.tsx:1825`
- Modify: `frontend/src/components/sections/ScheduledSection.tsx:83`
- Modify: `frontend/src/components/sections/SentinelSection.tsx:140`
- Modify: `frontend/src/components/sections/SubagentsSection.tsx:221,272,480,605,643,654,897,927`
- Modify: `frontend/src/components/sections/SystemSection.tsx:323`
- Modify: `frontend/src/components/sections/TeamOpsSection.tsx:365,746`
- Modify: `frontend/src/components/sections/WarRoomRunsSection.tsx:160`
- Modify: `frontend/src/components/sections/WorkflowsSection.tsx:407,536,2269`
- Modify: `frontend/src/components/sections/WorkforceSection.tsx:2043,2050`

**Interfaces:**
- Consumes: Task 1 primitives.
- Produces: nothing used later.

- [ ] **Step 1: Reproduce** the 44 diagnostics.
- [ ] **Step 2: Fix** – same families: primitive pass-throughs (Task 1), callback props Rule B/conditional spread, query/draft payloads Rule A (`SubstrateFilters`, `SubstrateRememberInput`, `TaskDraft`, `WorkflowDraft`, `TurnRequest`, `JobSubmitRequest`), `avatars` Rule A (three duplicate rows in `MessagesSection`), `RunInspectorSection:1825` Rule E (`errors.verification` omitted when undefined), `WarRoomRunsSection:160` → pass the real `aria-current` attribute instead of a mis-typed boolean-union prop.
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/messages*.test.mjs tests/unit/memory*.test.mjs tests/unit/workflow*.test.mjs`.
- [ ] **Step 4: Commit** – `fix(sections): resolve optional-property errors in sections batch B`.

---

## Task 6: `src/lib` network & SSE (28 errors)

**Files:**
- Modify: `frontend/src/lib/api.ts:547`
- Modify: `frontend/src/lib/api-client.ts:325`
- Modify: `frontend/src/lib/auth-session.ts:30,35,47,48`
- Modify: `frontend/src/lib/bot-capabilities.ts:247`
- Modify: `frontend/src/lib/bot-model-config.ts:432`
- Modify: `frontend/src/lib/comm.ts:96,270,800`
- Modify: `frontend/src/lib/groups-profile.ts:320`
- Modify: `frontend/src/lib/http.ts:92`
- Modify: `frontend/src/lib/kanban.ts:600`
- Modify: `frontend/src/lib/memory.ts:733,1008`
- Modify: `frontend/src/lib/multimodal.ts:102,194`
- Modify: `frontend/src/lib/phoenix/proxy.ts:62,142`
- Modify: `frontend/src/lib/sse-reducer.ts:240,631,650,651,652,743,880`
- Modify: `frontend/src/lib/voice.ts:190`

**Interfaces:**
- Consumes: nothing.
- Produces: `SseChannelOptions` optional callbacks accept `| undefined` (Rule B) – consumed by `comm.ts`, `groups-profile.ts`, `kanban.ts`, `memory.ts`; `http.ts` request-init helper consumed by `auth-session.ts`, `multimodal.ts`, `phoenix/proxy.ts`.

- [ ] **Step 1: Reproduce** the 28 diagnostics.
- [ ] **Step 2: Fix** –
  - Rule D for every `RequestInit` (`auth-session`, `multimodal:194`, `http:92`, `phoenix/proxy:62`): `signal ?? null`, `body ?? null`.
  - Rule B once in `SseChannelOptions` (`onStatus`, `onConnectionError`, `onReopen`) instead of at each caller.
  - `api.ts:547` → Rule A (`resumeCursor` omitted when undefined).
  - `comm.ts:96,270` → decide `read` absent-vs-null once (Rule C) and apply at both producer sites.
  - `memory.ts:733` → `about: raw.about ?? null` (target `string | null`); `memory.ts:1008` → Rule B via `SseChannelOptions`.
  - `sse-reducer.ts:240,631,743,880` → Rule A; `650–652` → Rule E (assign only defined fields).
  - `multimodal.ts:102` → Rule E.
  - `voice.ts:190` → conditional spread of `signal`.
  - `bot-capabilities`/`bot-model-config`/`api-client` → Rule A on `baseUrl`/`fetch`/`getCookie` option bags.
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/sse*.test.mjs tests/unit/api*.test.mjs tests/unit/comm*.test.mjs`.
- [ ] **Step 4: Commit** – `fix(lib): resolve optional-property errors in network and SSE clients`.

---

## Task 7: `src/lib` domain mappers (21 errors)

**Files:**
- Modify: `frontend/src/lib/bots.ts:59`
- Modify: `frontend/src/lib/chat-stream.ts:178,242,254`
- Modify: `frontend/src/lib/commands.ts:11`
- Modify: `frontend/src/lib/external-alpha.ts:567`
- Modify: `frontend/src/lib/integration.ts:214`
- Modify: `frontend/src/lib/notifications.ts:97`
- Modify: `frontend/src/lib/phoenix-link.ts:39`
- Modify: `frontend/src/lib/proactive.ts:461,494`
- Modify: `frontend/src/lib/scheduled.ts:43`
- Modify: `frontend/src/lib/skills.ts:53`
- Modify: `frontend/src/lib/speech.ts:361`
- Modify: `frontend/src/lib/teamops.ts:19,407`
- Modify: `frontend/src/lib/transcript-search.ts:87`
- Modify: `frontend/src/lib/war-room.ts:79,187`
- Modify: `frontend/src/lib/workflows.ts:65,1296`

**Interfaces:**
- Consumes: nothing.
- Produces: domain types whose optional fields are either omitted or nullable – consumed by Tasks 2–5 call sites.

- [ ] **Step 1: Reproduce** the 21 diagnostics.
- [ ] **Step 2: Fix** – for every mapper choose Rule B (optional domain field) or Rule C (nullable) once per field, then apply in the single mapping function: `model`, `runId`, `usage`, `seq`, `error`, `valid_types`, `to_addressed`, `policy_version`, `admission`, `schedule_label`, `reason`, `externalSignal`, `mode`, `maxConcurrency`, `thinking`, `strategy`, `topic`, `executor`, `title`. Never patch the consumer.
- [ ] **Step 3: Verify** – `bun run typecheck` exit 0; `node --test tests/unit/bots*.test.mjs tests/unit/chat-stream*.test.mjs tests/unit/war-room*.test.mjs tests/unit/workflows*.test.mjs`.
- [ ] **Step 4: Commit** – `fix(lib): normalize optional wire fields in domain mappers`.

---

## Task 8: Test contracts T1–T6

**Files:**
- Modify: `frontend/src/components/sections/CompanySection.tsx`
- Modify: `frontend/src/components/ChatView.tsx`
- Modify: `frontend/src/components/chat-shell/ProjectDropdownMenu.tsx`
- Modify: `frontend/src/components/chat-shell/ProjectContextHeader.tsx`
- Modify: `frontend/src/components/chat-shell/BotWorkspaceRail.tsx`
- Test: `frontend/tests/unit/company-employee-bot-links.test.mjs`, `frontend/tests/unit/project-deep-links.test.mjs`, `frontend/tests/unit/swarm-run-board.test.mjs`

**Interfaces:**
- Consumes: Task 2's `SwarmRunBoardProps.swarmId?: string | undefined`.
- Produces: source contracts that the three test files assert.

- [ ] **Step 1: Reproduce** – `node --test tests/unit/project-deep-links.test.mjs tests/unit/swarm-run-board.test.mjs tests/unit/company-employee-bot-links.test.mjs` and confirm which of T1–T6 fail.
- [ ] **Step 2: Fix each contract in source:**
  - **T1** `CompanySection`: declare `onOpenEmployeeBot?: (handle: string) => void;` exactly.
  - **T2** `ChatView`: `setProjectDetailRequest({ projectId, nonce: projectDetailNonceRef.current, tab })`.
  - **T3** `ProjectDropdownMenu`: declare `onOpenDetails?: (projectId: string) => void;`.
  - **T4** `ChatView`: `<SwarmRunBoard swarmId={pinnedSwarmId ?? undefined} onOpenTeamOps={...}`.
  - **T5** `ProjectContextHeader`: `onOpenDetails={onOpenProjectDetails}` literally.
  - **T6** `BotWorkspaceRail`: `onOpenDetails={onOpenProjectDetails}` literally.
- [ ] **Step 3: Resolve the T3/T6 type conflict explicitly.** A literal `onOpenDetails={maybeHandler}` only compiles if the receiving prop accepts `undefined` (a property typed `((p: string) => void) | undefined`, not an optional property) or the handler is total at the owner. Choose one and document it in the commit: (a) make `onOpenProjectDetails` total with a no-op default where the menu is always rendered; or (b) type the menu prop as `onOpenDetails: ((projectId: string) => void) | undefined` (required key, undefined value). Do not weaken the regex.
- [ ] **Step 4: Verify** – the three test files pass; `bun run typecheck` exit 0.
- [ ] **Step 5: Commit** – `fix(chat): satisfy project deep-link and swarm board source contracts`.

---

## Task 9: Full verification & regression gates

**Files:** none (CI configuration only if a frontend gate is missing).

**Interfaces:**
- Consumes: all tasks.
- Produces: a green, evidenced baseline.

- [ ] **Step 1: Full typecheck** – `cd frontend; bun run typecheck; Write-Output "EXITCODE=$LASTEXITCODE"` → `EXITCODE=0`.
- [ ] **Step 2: Full unit suite** – `node --test tests/unit/*.test.mjs; Write-Output "EXITCODE=$LASTEXITCODE"` → `EXITCODE=0`, `fail 0`, count asserted (3905 at plan time).
- [ ] **Step 3: Forbidden-construct scan** on the diff: no `@ts-ignore`, `@ts-expect-error`, `as any`, `eslint-disable`, `!` non-null assertions, deleted tests. Command: `git diff | Select-String -Pattern '@ts-ignore|@ts-expect-error|as any|eslint-disable'` → no output.
- [ ] **Step 4: Evidence report** – record exact commands, exit codes, and test counts in the commit message or PR body. No success claim without them.

---

## Execution strategy

- **Parallel tracks (disjoint files):** Task 1 must land first (shared primitives). Then Tasks 2–7 can run in parallel, one subagent per task, each with its own worktree or disjoint file set. Task 8 depends on Task 2. Task 9 runs once after merge.
- **Per-task gate:** each subagent runs `bun run typecheck` (expect exit 0) and its owning test files before handoff; the full suite runs once in Task 9.
- **Merge order:** 1 → (2, 3, 4, 5, 6, 7) → 8 → 9.
- **Review:** after each task, a fresh reviewer checks the diff against the Global Constraints and the Review Focus list before the next dependent task starts.

## Definition of done

- `bun run typecheck` exit 0 with zero diagnostics.
- `node --test tests/unit/*.test.mjs` exit 0, `fail 0`, full count asserted.
- No suppression, no `as any`, no weakened or deleted test in the diff.
- Every wire field has one documented absent-vs-null decision.
