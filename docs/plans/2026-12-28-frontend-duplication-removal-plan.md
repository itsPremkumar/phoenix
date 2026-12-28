# Frontend Duplication Removal Plan (jscpd)

Date: 2026-12-28
Scope: `frontend/src` (full frontend source)
Baseline scan: `npx -y jscpd@4.0.5 frontend/src --min-lines 5 --min-tokens 30 --reporters console,json --output $env:TEMP/opencode/jscpd-frontend --gitignore`

## Baseline (measured)

- Total clones: **380**
- Duplicated lines: **4,200 (2.73%)**
- Duplicated tokens: **36,656 (2.72%)**
- Files analyzed: **729** (TS/TSX/JS/CSS)
- By format: TSX 247 clones / 2,226 dup lines; JS 58 / 1,378; TS 71 / 568; CSS 4 / 28.

Full machine-readable report: `%TEMP%/opencode/jscpd-frontend/jscpd-report.json`.
Full human report: `%TEMP%/opencode/jscpd-frontend/jscpd-full-report.md`.

## Safety rules (non-negotiable)

1. **No feature removal.** No prop/behavior/UI-state/capability deletion. Refactor is behavior-preserving only.
2. **No blind abstraction.** Extract only when duplication is real (identical or semantically equivalent). If two blocks look similar but have different semantics, keep separate or parameterize with explicit tests.
3. **Small verified batches.** One cluster per commit. Never mix unrelated clusters.
4. **Relink, don't fork.** After extraction, all duplicate sites import/call the shared owner; no copy-left-behind.
5. **Gates per batch (must pass before commit):**
   - `cd frontend; bun run typecheck` (exit 0)
   - `cd frontend; bun run test` (exit 0) when touched area is covered / always for safety
   - `cd frontend; bun run build` (exit 0) for UI-facing batches
   - `cd frontend; bun run check:bundle` when build artifacts/budget are relevant
   - Re-run jscpd and record clone delta for the touched cluster.
6. **No gate weakening.** Do not disable lint/type rules, do not `ts-ignore`, do not weaken tests.
7. **Commit hygiene.** Stage only the reviewed frontend refactor files. Do not commit unrelated dirty worktree files (`crates/*` changes already present). Commit message states cluster and verification.
8. **Rollback safety.** Each batch is independently revertible (single commit, isolated files).

## Execution order (lowest risk -> highest risk)

### Phase 0 — Baseline (done)
- Capture jscpd report + `bun run typecheck` baseline (exit 0).

### Phase 1 — Shared settings-panel pattern (high value, contained)
**Target pairs:** PluginsPanel/ToolsSkillsPanel (288 lines, 14 clones), ProvidersKeysPanel/SafetyApprovalsPanel (139, 11), plus small overlaps in MemoryContextPanel/VoiceSettingsPanel/InstructionsEditor/GeneralSettingsForm/ChatSettingsForm/BotLogsPanel/BotSettingsPanel/section-ui.
**Action:** extract a small typed shared hook/helper in `frontend/src/components/bots/settings/` for async load/reload/notice/action-error/draft-list state (only the repeated pattern). Keep each panel's domain logic local.
**Verify:** typecheck + unit tests + jscpd delta.
**Risk:** low-medium (contained folder, same pattern).

### Phase 2 — Menu/picker shared behavior (contained)
**Target:** FreeCatalogMenu/ModelMenu (151), InsertMenu/ModelMenu (33), ApexModePicker/ModelMenu/NavTabs/ReasoningEffortPicker, SwarmModeControl self-dup, ComposerModes overlap.
**Action:** extract shared floating-menu/open-positioning/keyboard-dismiss hook or tiny shell component in `frontend/src/components/` (or existing lib hook location) only for identical behavior; keep each menu's content/rendering local.
**Verify:** typecheck + tests + manual keyboard/click sanity if available.

### Phase 3 — Agent UI block primitives (contained)
**Target:** TurnCostStrip/RunUsagePanel (48), FileWriteBlock/ReadBlock/ToolCallCard/SearchResultsBlock/BrowserBlock/ArtifactStrip/ThinkingBlock/AgentToolBlocks/DelegationGraph/SwarmBoard.
**Action:** extract shared block header/meta row/collapsible shell primitives under `frontend/src/components/agent-ui/`.
**Verify:** typecheck + render tests.

### Phase 4 — Chat header / shell shared pieces
**Target:** ChatHeader/ProjectContextHeader (138), BotDetailPanel/ProjectDetailPanel small overlaps, Omnisearch/WorkspaceTopBar small overlaps.
**Action:** extract shared header action/button cluster components.
**Verify:** typecheck + tests.

### Phase 5 — Section panel dedupe (highest risk/size, do last)
**Target:** BotOpsSection/ReliabilitySection (171), SentinelSection/SupervisorSection (117), UtilitiesSection internal (232), plus Channels/Skills/System/Scheduled/Overview/Agents/Runs/Effects/PeerNetwork/Integration/TeamOps cross-dups.
**Action:** split repeated table/status/action blocks into local section subcomponents in `frontend/src/components/sections/` with identical props/markup. Do one subcluster at a time (sentinel/supervisor, botops/reliability, utilities internal, then remaining).
**Verify:** typecheck + build + tests after each subcluster.

### Phase 6 — Lib/helper dedupe (semantic care)
**Target:** sentinel/supervisor (29), network-wait/network (29), chat-stream/idempotency (23), external-alpha/peer-network (26), bot-access-settings/runtime-config (22), mods/side-effects (+intelligence) (24), integration/systemMonitor (19), context-window/reliability (15), dynamic-plan-view/run-verification-view (7), comm/teamops (6), api-client/multimodal (8), api-envelope/supervisor (6), group-activity/group-coordination-model (10), groups-profile-model/groups-profile (8), bot-capabilities/bot-model-config (11), phoenix-link/bot-detail-loader (10), plus intra-file lib clones.
**Action:** only extract truly identical helpers (e.g. `strOrNull`, `record`, event failure reporter patterns) into existing `frontend/src/lib/` shared util; do NOT merge functions with different null/zero semantics.
**Verify:** typecheck + unit tests (especially lib tests).

### Phase 7 — Intra-file clone cleanup (safe mechanical)
**Target:** self-duplicates in WorkspaceVitals, WorkspaceSheet, MessageComposer, GroupProfilePanel, ProjectCrewPanel, ChannelsSection, RunsSection, EffectsSection, PeerNetworkSection, Bot* tabs, NotificationsBell, SwarmOpsStrip, NavTabs, lion-pet.css, globals.css, etc.
**Action:** extract local function/const/component inside same file; no new cross-file API.
**Verify:** typecheck.

### Phase 8 — Final verification & report
- Run full frontend gates: `bun run typecheck && bun run test && bun run test:render && bun run build && bun run check:bundle` (or the repo's required pre-push frontend subset).
- Run jscpd again with same args; publish before/after delta.
- Confirm no feature regressions by diff review (no removed props/routes/actions/labels).
- Commit/push verified batches per AGENTS.md.

## Per-cluster checklist (use for every batch)

- [ ] Identify exact clone lines from jscpd report.
- [ ] Read both/all affected files.
- [ ] Confirm semantic equivalence (not just text similarity).
- [ ] Extract smallest shared owner (hook/component/util) in correct owning folder.
- [ ] Replace all clone sites with relinked import/call.
- [ ] Keep names/exports/props stable; add adapter only if needed.
- [ ] Run typecheck/tests/build as applicable.
- [ ] Re-run jscpd for touched files and record delta.
- [ ] Commit only batch files with verification evidence.

## What "100% safe" means here

Absolute zero-risk is impossible in refactoring; this plan makes it *maximally safe* by constraining changes to behavior-preserving extractions, requiring gates after every batch, keeping commits small/revertible, and refusing semantic merges where clones differ.
