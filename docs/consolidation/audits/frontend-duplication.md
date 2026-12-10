# Frontend duplication audit — `frontend/`

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-05. READ-ONLY audit (no code edited, no cargo, no tests run).
Method: `rg` + Node file/symbol inventory over `frontend/src` and `frontend/tests`;
exact-duplicate detection by whitespace-normalised function bodies (≥80 chars)
and by 6-line shingles across files; exported-symbol and endpoint-literal
cross-referencing. Paths below are relative to `frontend/` unless stated.

## Inventory

| Scope | Count |
|---|---|
| `src/**/*.ts(x)` | 333 files, 5,704,599 bytes (`src/lib` 178, `src/components` 151 incl. `sections/` 60, `src/types` 2, `App.tsx`/`main.tsx`) |
| `src/lib/phoenix` / `src/lib/queries` / `src/lib/generated` | 9 / 1 / 2 files |
| `tests/unit/*.test.mjs` | 204 files; `tests/support` 4, `tests/e2e` 2 |
| Files >1,000 lines | 25+ (`components/sections/MessagesSection.tsx` 5,125; `components/ChatView.tsx` 5,099; `lib/completion.ts` 1,555 …) |

## Counts by duplication class

| Class | Count (evidence) |
|---|---|
| Duplicate exported symbol names (distinct files) | **92 names** (83×2 files, 9×≥3). Worst: `failureText`×5, `Tone`×5, `decideApproval`×4, `measuredCount`×4 |
| Duplicate type/interface names (distinct files) | **220 names** (incl. generic `Tone`, `Row`, `Section`, `Project`, `ChatMessage`, `WorkspaceView`) |
| Exact duplicate function bodies (normalised) | **26 clusters** (e.g. `objectOr`×3, `failureText`×3 exact, `formatUptime`×2) |
| Duplicate 6-line blocks across files | **232 clusters** (overlapping windows; largest: popover block ×5 files, agent-ui header ×5) |
| Duplicate endpoint literals in `src/lib` | **67 path patterns** in ≥2 files (incl. relay `phoenix/rules.ts` by design — see false positives) |
| View-registry lists for the same 42 view ids | **4 lists**: `NavTabs` union, `WORKSPACE_VIEW_IDS`, `WORKSPACE_TABS`, `ChatView` dynamic-import + render chain (+ `feature-navigation` entity map) |
| Hand-mirrored DTO families | Project trio ~8 types; group activity/coordination ~8 types; workspace-plugin types colliding with canonical names (4) |
| Raw `fetch(` bypassing `apiFetch`/`http.req` | 6 hits/6 files (2 intentional, see false positives) |
| `load`/`useEffect` state re-implementations | 70 `load` definitions (40 `useCallback` + 28 `async` + 2 `function`); `cancelled` flag 55 hits/13 files; `setInterval` polling 35/29 files |
| Inline `new Date().toLocale*` bypassing `lib/time.ts` | 29 hits/15 files (+ ~10 local `stamp`/`timeText`/`elapsedLabel`/`fmtEpoch` helpers) |
| `cn()` adoption | **0 callers** of `lib/utils.ts:4`; 473 template-literal `className={…}` in 112 files |
| Test-loader re-implementations | 133/204 files re-implement `transpileModule`; 159 read `src` via `readFileSync(new URL…)` (227 hits); only 24 import shared `tests/support/test-modules.mjs` |

## Summary table

Risk = risk of consolidating (behaviour/drift), not severity. “Canonical” = proposed single home.

| Area | Files | Evidence (file:line) | Risk | Canonical target |
|---|---|---|---|---|
| **A. View registries (4-place wiring)** | `components/NavTabs.tsx`, `lib/workspace-view.ts`, `components/ChatView.tsx`, `lib/feature-navigation.ts`, `lib/phoenix/view-ids.ts` | Hand union `NavTabs.tsx:58-128` vs `WORKSPACE_VIEW_IDS` `workspace-view.ts:1-92` (same 42 ids, **different order**; past missing-id bugs documented `workspace-view.ts:13-15,44-48`, rule stated `NavTabs.tsx:48-54`); `WORKSPACE_TABS` `NavTabs.tsx:141ff`; 42 dynamic imports `ChatView.tsx:185-483` + 42-way render ternary `ChatView.tsx:4012ff`; `ENTITY_VIEW` `feature-navigation.ts:63-73`. `OverviewSection.tsx:7` imports the NavTabs union while most files import `lib/workspace-view`. | Med (tests pin order/positions, e.g. `NavTabs.tsx:94-128`) | One registry in `lib/workspace-view.ts`: `VIEW_IDS` + metadata map (label/icon/blurb/category/component-loader); NavTabs/ChatView derive from it |
| **B. Exact-copy helpers (`failureText`, clamps, asserts)** | `lib/completion.ts`, `lib/harness-lab.ts`, `lib/mods.ts`, `lib/sentinel.ts`, `lib/side-effects.ts` | `failureText`×5: `completion.ts:1074`, `harness-lab.ts:931`, `mods.ts:553`, `sentinel.ts:427`, `side-effects.ts:322` — 3 byte-identical, sentinel drifts (`>=400` guard, `sentinel.ts:428-432`). Same clone family: `clampEventLimit` (`completion.ts:984`/`harness-lab.ts:835`), `clampLimit` (`sentinel.ts:319`/`side-effects.ts:255`), `assertReason` (`completion.ts:1011`/`harness-lab.ts:856`/`side-effects.ts:298`), `REASON_MIN/MAX_LENGTH` (`completion.ts:156-157`/`side-effects.ts:58-59`), `optCounts` exact (`mods.ts:269`/`side-effects.ts:164`). | Low | `failureText(err,{verbatimStatus})` + `clampLimit(limit,fallback,max)` + `assertReason` in `lib/http.ts`/`lib/api-envelope.ts`; domain allow-list asserts stay local |
| **C. Envelope/record readers reinvented** | `lib/api-envelope.ts` (canonical) vs `lib/phoenix/transform.ts`, `lib/external-alpha.ts`, `lib/peer-network.ts`, `lib/dynamic-plan-view.ts`, `lib/run-verification-view.ts`, `lib/swarm-structure-view.ts`, `lib/chat-shell.ts`, `lib/bots.ts` | Canonical `asRecord/rows/optStr/optNum/record` at `api-envelope.ts:13,48,111-136` (only 9 importers). Exact copies: `objectOr`×3 (`dynamic-plan-view.ts:62`, `run-verification-view.ts:65`, `swarm-structure-view.ts:66`); `record` (`external-alpha.ts:179`, `group-activity.ts:166`, `peer-network.ts:140`); `measuredCount` (`chat-shell.ts:53`, `dynamic-plan-view.ts:57`, `run-verification-view.ts:60`, local `bots.ts:253`); `str/numOrNull` (`external-alpha.ts:140,170`/`peer-network.ts:130,177`); `asRecord` (`memory.ts:185`/`runs-inspector.ts:87`); `transform.ts:25,32,42` redefines `record/str/rows` (note `{}`-vs-`null` semantics differ). | Low (Med for `phoenix/transform.ts` semantics) | `lib/api-envelope.ts` for all; keep transform wrappers only if `{}` default is required, documented |
| **D. Formatting: bytes/duration/count** | `components/WorkspaceVitals.tsx`, `components/sections/SystemMonitorSection.tsx`, `components/sections/VitalsSection.tsx`, `lib/activity.ts`, `lib/network-wait-view.ts`, `lib/war-room-model.ts`, `lib/runs.ts` | `formatGiB`×3 (`WorkspaceVitals.tsx:204` renders `0G`, others `0 GiB` at `SystemMonitorSection.tsx:36`, `VitalsSection.tsx:56`); `formatBytes`×2 drifted (`SystemMonitorSection.tsx:42` vs `VitalsSection.tsx:67`); `formatUptime` exact ×2 (`SystemMonitorSection.tsx:63`/`VitalsSection.tsx:85`); `formatDuration`×3 **different units/signatures** (`activity.ts:135` timing+now, `network-wait-view.ts:72` seconds, `war-room-model.ts:277` ms); plus `formatMeasuredCount` `apex.ts:33`, `formatCount` `runs-inspector.ts:1387` + local `TeamOpsSection.tsx:128`, `formatTokenCount/formatCost` `runs.ts:427,438`, `costView` re-derives cost in `WorkspaceVitals.tsx:151`. | Low | New `lib/format.ts` (bytes/GiB/duration-ms/duration-s/count/cost) or extend `lib/time.ts`; rename unit explicitly (`formatDurationMs/S`) |
| **E. Dates bypassing `lib/time.ts`** | 15+ files | Canonical `parseTime/relTime/clockTime/dayLabel/absoluteStamp/stampOr` in `lib/time.ts:50-154` (56 call hits/21 files) yet 29 inline `new Date(…).toLocale*` (e.g. `bots/BotDetailPanel.tsx:251`, `sections/KanbanSection.tsx:1266,1360,1713`, `sections/ProjectsSection.tsx:1180`); local `formattedTimestamp/elapsedLabel` (`ConversationGoalPanel.tsx:33,43` vs `GroupActivityPanel.tsx:71`), `stamp`×2 (`RunInspectorSection.tsx:104`/`RunInspectorTimeline.tsx:58`), `timeText`×2 (`MemorySection.tsx:120`/`ModsSection.tsx:99`), `fmtEpoch`×3 (`ForgeSection.tsx:44`, `SupervisorSection.tsx:52`, `WorkflowsSection.tsx:155`), `tz` exact (`ScheduledSection.tsx:63`/`bot-routines.ts:237`). | Low | `lib/time.ts` (+ `lib/format.ts`); delete locals |
| **F. `errMsg` bypassed inline** | 50 files | Canonical `errMsg` `lib/http.ts:100` has 484 calls/73 files, but 104 inline `instanceof Error ? .message : String(…)` ternaries in 50 files (e.g. `api.ts:21`, `chat-shell/BotDetailPanel.tsx:77`). | Low | `errMsg` everywhere; `failureText` variant from B for verbatim server refusals |
| **G. Duplicate API functions (same endpoint)** | `lib/api.ts`, `lib/commands.ts`, `lib/model-providers.ts`, `lib/workforce.ts`, `lib/goals.ts`, `lib/policy.ts`, `lib/benchmarks.ts`, `lib/teamops.ts`, `lib/workflows.ts`, `lib/project-detail.ts`, `lib/project-inspector.ts` | `searchCommands`: live `commands.ts:24` (used `SystemSection.tsx:80`) vs dead copy `api.ts:803` (no src caller). Configure-provider: live `api.ts:717` `configureProviderCredentials` (used `Composer.tsx:1339`, `SettingsSection.tsx:918`) vs unused typed `model-providers.ts:54` — both POST `/models/providers/configure` (`api.ts:731`/`model-providers.ts:55`), different error handling. `workforce.ts` untyped re-implements typed clients: `createMission/listMissions` (`workforce.ts:114,118` vs `goals.ts:269,276`), `decideApproval/fetchPendingApprovals` (`workforce.ts:236,241` vs `policy.ts:145,168` — identical endpoint), `runBenchmarkSuite` (`workforce.ts:123` vs `benchmarks.ts:89`). `listJobs/cancelJob` (`teamops.ts:566,579` vs `workflows.ts:1315,1389`, same `/jobs` endpoints, divergent returns). Project endpoints `/projects/{}/state|decisions|constitution|locks` in `project-detail.ts:126-242`, `project-inspector.ts:117ff`, `workforce.ts:78,161,165`. Quota-claims raw fetch duplicated: `apex.ts:201,229` vs `model-menu.ts:119,233`. | Med (callers differ; error-body handling differs) | Feature lib owns endpoint (`commands.ts`, `model-providers.ts`, `goals.ts`, `policy.ts`, `benchmarks.ts`, `project-inspector.ts`); others re-export or delete |
| **H. Error-capturing bot clients** | `lib/bot-capabilities.ts`, `lib/bot-model-config.ts` | Near-identical clients: `messageFromBody` (`bot-capabilities.ts:221`/`bot-model-config.ts:160`), `netFetch` (`:245`/`:427`), `capturingFetch`+`errorBodies` (`:251-262`/`:433-448`) wrapping `createApiClient`. | Low–Med | Shared `createCapturingClient`/`messageFromBody` in `lib/api-client.ts`; keep typed domain parsers local |
| **I. Transport layers** | `lib/api-client.ts`, `lib/http.ts`, `lib/api.ts`, `lib/phoenix/{client,proxy}.ts`, `lib/multimodal.ts` | Layering is mostly intentional: `createApiClient` (`api-client.ts:165,306`) → `req/get/send` (`http.ts:71,87,91`, 140 importers) → feature libs; `phoenixFetch` relay installed `main.tsx:17`. Duplication: two per-timeout client caches — `http.ts:50-68` `clientFor` vs `api.ts:39-54` `pageFetch/singleAttemptFetch` (+ `fetchThreadPage` retry `api.ts:78-102`); direct `apiFetch` in 26 files bypassing `http` error mapping (justified for SSE/multipart, e.g. `files.ts:28-32`). Only 3 files import `lib/api` (`ChatView.tsx:54`, `Composer.tsx:24`, `SettingsSection.tsx:40`). | Med | Keep layers; fold `api.ts` timeout-cache/retry policy into `http.ts` (`req(…, {timeoutMs, retry})`) |
| **J. Project DTOs hand-mirrored ×3** | `lib/projects.ts`, `lib/project-inspector.ts`, `lib/project-detail.ts` | Same types copied with drift: `CrewMember` identical (`projects.ts:283`/`project-inspector.ts:192`); `CrewRoom.message_count/parked` `number/boolean` (`projects.ts:299`) vs `number\|null` (`project-inspector.ts:202`); `CollaborationSettings` non-null (`projects.ts:310`) vs nullable (`project-inspector.ts:212`); `ProjectMemory/TranscriptMessage/TranscriptDigest` (`projects.ts:531-554`/`project-inspector.ts:388-402`); `ProjectStateDigest` (`project-detail.ts:22`/`project-inspector.ts:142`, inspector adds `project_id`); `ProjectDecision/ProjectEvent/ProjectConstitution` (`project-detail.ts:39,49,66`/`project-inspector.ts:465,513,540`). Three project panels consume them: `ProjectInspectorSection.tsx`, `chat-shell/ProjectDetailPanel.tsx`, `sections/ProjectOverviewPanel.tsx`+`ProjectCrewPanel.tsx`. | Med (nullability is honesty-bearing) | `lib/projects.ts` types canonical (nullable forms); inspector/detail import + extend |
| **K. Group activity/coordination DTOs ×2** | `lib/group-activity.ts`, `lib/group-coordination-model.ts` | Parallel type families with drift: `ActivityState/ActivityTone/ClaimState` (`group-activity.ts:28-42`/`group-coordination-model.ts:26-45`); `Attribution` values **disagree** (`explicit/roster_match` vs `run/heartbeat/claim`); `ActivityEvidence` nullability (`group-activity.ts:51`/`group-coordination-model.ts:58`); `AgentActivity.activity: string` vs `ActivityState`, `since: number\|null` vs `number`; `WorkClaim/SoftConflict` (`group-activity.ts:78,90`/`group-coordination-model.ts:85,105`). Pure-model/network split itself is intentional (see false positives). | Med–High (two server payloads may genuinely differ) | Shared core unions + per-endpoint adapters; do not blind-merge payload types |
| **L. Workspace-plugin types shadow canonical names** | `lib/workspace-api.ts` vs `lib/company.ts`, `lib/projects.ts`, `types/chat.ts`, `lib/workspace-view.ts` | Plugin DTOs (`workspace-api.ts:11` `CompanySummary`, `:46` `Project`, `:86` `ChatMessage`, `:136` `WorkspaceView`) vs Company-OS DTOs (`company.ts:36`), `projects.ts:4`, `types/chat.ts:108`, route `WorkspaceView` union. Used by the parallel company directory (below). `createWorkspaceApi` (`workspace-api.ts:181`) is a second client factory using raw `apiUrl`. | Med | Namespace plugin types (`WorkspacePluginProject` etc.) or move under `lib/workspace-plugin/`; keep client (different backend plugin `/api/plugins/phoenix.company.workspace/v1`, `workspace-api.ts:8`) |
| **M. Same-screen panels: vitals/system** | `sections/VitalsSection.tsx` (890 lines), `sections/SystemMonitorSection.tsx` (496), `components/WorkspaceVitals.tsx` (682), `sections/SystemSection.tsx` | `VitalsSection` and `SystemMonitorSection` both fetch `fetchSystemVitals/History/Alerts/Processes` (`VitalsSection.tsx:299-303`/`SystemMonitorSection.tsx:182-185`, client `systemMonitor.ts:198,313,337,357`) and render CPU/RAM/storage/network/process tiles with duplicated helpers (D). `SystemSection.tsx` imports `SystemMonitorSection` while `?view=vitals` shows `VitalsSection` — two full system screens. `WorkspaceVitals` header strip reuses `fetchSystemVitals` (`:185`) legitimately. | Med (different density/polling) | One `SystemVitalsPanel` with `variant: "full"\|"monitor"`; strip stays a consumer |
| **N. Same-screen panels: company ×2 directories** | `sections/CompanySection.tsx`, `components/workspace/CompanyWorkspacePanel.tsx`, `lib/company.ts`, `lib/workspace-api.ts` | `CompanySection` toggles between Company-OS (`CompanyDetail`, `CompanySection.tsx:235-322`) and plugin workspaces (`CompanyWorkspacePanel` at `:215` and route wrapper `CompanyWorkspaceRoute:325-349`); comment admits ids don’t match (`:184-186`). Two clients, two DTO sets, two detail UIs for “companies”. | High (different backend plugins) | Decide one directory long-term; short-term rename/namespace (L) and share presentational shell only |
| **O. Bot detail surfaces ×3, same export name ×2** | `components/bots/BotDetailPanel.tsx`, `components/chat-shell/BotDetailPanel.tsx`, `components/bots/BotDetailView.tsx` | Two different `BotDetailPanel` components: read-only drawer + create-project (`bots/BotDetailPanel.tsx:17`, props `bot\|null/onClose/onChat`, used `ChatView.tsx:5075`) vs field editor (`chat-shell/BotDetailPanel.tsx:45`, props `bot/onSaved`, used `BotDetailView.tsx:1067`); plus full-page `BotDetailView` (`App.tsx:29`, route `/bots/:name` `App.tsx:36`). Editor-vs-page split is documented intentional (`BotDetailView.tsx:5-8`); the name collision and hand-rolled dialog (comment admits copied `Modal` variant, `bots/BotDetailPanel.tsx:59-63`) are not. | Low (rename) / Med (merge UI) | Rename drawer `BotProfileDrawer`; keep editor/page split; drawer uses shared `Modal` (`components/ui.tsx:317`) |
| **P. Popover/menu behaviour ×8** | `ApexModePicker.tsx`, `FreeCatalogMenu.tsx`, `InsertMenu.tsx`, `ModelMenu.tsx`, `NavTabs.tsx`, `chat-shell/{BotDropdownMenu,ProjectDropdownMenu,Menu}.tsx` | Geometry already shared (`placeFloatingPanel`, `lib/workspace-menu-geometry.ts`), but every menu re-implements `placePanel` + resize/scroll listeners + outside-click + Escape: exact 6-line blocks ×5 (`ApexModePicker.tsx:142-147`, `FreeCatalogMenu.tsx:173-178`, `InsertMenu.tsx:123-128`, `ModelMenu.tsx:150-155`, `NavTabs.tsx:302-306`), `onDoc` exact (`bot-dropdown`/`project-dropdown`); `useIsomorphicLayoutEffect` alias redefined (17 hits/5 files). | Low–Med | `useFloatingMenu(triggerRef,panelRef,{open,setOpen})` hook in `lib/` (owns listeners/Escape/outside-click); keep geometry fn |
| **Q. Agent-UI collapsible blocks** | `components/agent-ui/{ArtifactStrip,BrowserBlock,FileWriteBlock,ReadBlock,SearchResultsBlock,TerminalBlock,ToolCallCard,AgentToolBlocks,ThinkingBlock,SubagentCard}.tsx`, `shared.tsx` | 5 files share the header/body/chevron block (6-line ×5 at `ArtifactStrip.tsx:64`, `BrowserBlock.tsx:55`, …); chevron `-rotate-90` in 11 files. `fileIconFor` duplicated and drifted: full version `ReadBlock.tsx:34` vs truncated `FileWriteBlock.tsx:51` (loses py/rs/etc. icons other than code/text). `shared.tsx:35` already hosts shared `CopyButton`/tone maps but no block shell. Timing effect duplicated (`AgentToolBlocks.tsx:71`/`ToolGroup.tsx:43`). | Low | `ToolBlockShell` + `fileIconFor/languageOf` in `agent-ui/shared.tsx`; `useNowWhileRunning` hook |
| **R. Mention/composer wiring ×3** | `components/Composer.tsx`, `components/sections/MessagesSection.tsx`, `components/groups/MentionComposer.tsx` | All use canonical `lib/agent-mentions.ts` helpers, but Composer and Messages each re-wire trigger/filter/sections state identically (`Composer.tsx:745-758` vs `MessagesSection.tsx:1601-1614`, roster memo `ChatView.tsx:2399` vs `MessagesSection.tsx:1503`); `MentionComposer.tsx:81` is a third composer. | Med | `useMentionPalette(input, agents, {onApply})` hook in `lib/agent-mentions.ts` (or `lib/use-mention.ts`); composers keep own submit paths |
| **S. Async state/polling re-implemented per section** | ~70 `load` sites in `components/sections/*`, `components/bots/*` | No shared data hook (only `useNoticeTimer`, `useCopyButton`, a11y hooks exist in `lib/use-*.ts`); patterns repeat: `const [loading,setLoading]/[error]`, `load`+`useEffect(load,[refreshKey])` (Forge/Protocols/Workflows `refreshKey` 62 hits/5 files), `let cancelled` guard (55/13 files), `setInterval(load,POLL)` (35/29 files, intervals 1s–30s). Tri-state `{state:"loading"}` redeclared per panel (`BotGallery.tsx:156-159`, `BotDetailView.tsx:80`, `AgentStatusPanel.tsx:22`). | Med (race/cleanup semantics differ) | `useAsyncData(loader,{pollMs,refreshKey})` + shared `Read<T>` type in `lib/`; migrate section-by-section |
| **T. Dead react-query layer** | `lib/queries/memory.ts` | Only react-query consumer in `src` (`useQuery/useMutation`, `:37-87`); **zero importers** in `src`/`tests`. `MemorySection.tsx:68` uses `lib/memory.ts` directly. `QueryClientProvider` still mounted (`main.tsx:26,41`) and used by `BrowserSessionGate.tsx:32`. | Low (verify e2e) | Delete `queries/memory.ts` or adopt it for MemorySection — pick one; do not keep both |
| **U. Two copy implementations + inline bypasses** | `components/agent-ui/shared.tsx`, `lib/use-copy-button.ts`, 6 inline sites | Component `CopyButton` (`shared.tsx:35`) vs hook `useCopyButton` (`use-copy-button.ts:34`, type also named `CopyButton` `:24`); inline `navigator.clipboard.writeText` remains at `ChatView.tsx:2312`, `agent-ui/CodeBlock.tsx:64`, `MessageItem.tsx:193`, `MessagesSection.tsx:1931`, `PeerNetworkSection.tsx:304`, `UtilitiesSection.tsx:372`. | Low | One `copyText()` in `lib/` + headless hook; `CopyButton` component consumes it |
| **V. `detail-primitives` vs `ui.tsx` shadow names** | `components/bots/detail-primitives.tsx`, `components/ui.tsx` | Same export names, different contracts: `Section` (state-machine generic, `detail-primitives.tsx:46`) vs page `Section` (`ui.tsx:7`); `Notice` (`:200` vs `ui.tsx:108`); `Row` (`:93`) vs `DetailRow` (`ui.tsx:625`) — near-identical “not reported” rendering. `Tone` vocabularies differ per file (see false positives). | Low | Rename bot primitives (`BotSection/BotRow`) or fold `Row` into `DetailRow`; keep state-machine `Section` distinct |
| **W. Storage-preference adapters ×2** | `lib/delegation-preference.ts`, `lib/swarm-preference.ts`, `lib/preferences.ts` | Self-described mirror (`swarm-preference.ts:3`): `StorageLike` (`:32`,`:25`), `defaultStorage()` (`:85`,`:104`), server-backed cached adapter (`:53-83`,`:70-102`) copied; domain shapes differ (string vs object). | Low | `createServerBackedStorage(ns,key,serialize)` factory in `lib/preferences.ts`; keep domain codecs local |
| **X. Test harness re-implemented per file** | `tests/unit/*.test.mjs` (204), `tests/support/{test-modules,transitive-import-stubs,rust-route-contract}.mjs` | Shared loader exists (`test-modules.mjs:12` `moduleUrl`, transitive stubs) but only 24 files import it; 133 files hand-roll `ts.transpileModule`, 43 use `new Function` loaders (`loadFn` 18 files), 159× `readFileSync(new URL("../../src/…"))`, stub-url helpers 115 hits/32 files (`httpStubUrl/STUB_URL/uiUrl`), `globalThis.fetch=` in 6 files, `stripComments` redefined (`operator.test.mjs:145`, `tailwind-class-guard.test.mjs:108`, `ui-legibility.test.mjs:1562`). | Low (tests only) | Grow `tests/support/test-modules.mjs`: `loadLib(name,{deps})`, `readSrc()`, `stripComments()`, fetch stub factory; migrate incrementally |

Other copy-paste notes (counted above, not separate rows): local `SubTabs` component
(`ForgeSection.tsx:96`/`ProtocolsSection.tsx:82`/`WorkflowsSection.tsx:176`, exact body);
`Panel` props type (`RunInspectorSection.tsx:124`/`RunInspectorTimeline.tsx:80`);
`severityTone` (`RunInspectorTimeline.tsx:51`/`RunReplayControls.tsx:22`/`SentinelSection.tsx:773`);
`statusOf` (`TurnCostStrip.tsx:32`/`BotGallery.tsx:222`); `reasonOf` (`BotModelConfigPanel.tsx:61`/
`CompanySection.tsx:80`/`bot-detail.ts:282`); `parseJson` (`ForgeSection.tsx:50`/
`ProjectsSection.tsx:539`/`WorkflowsSection.tsx:166`); `act` wrapper within `WorkflowsSection.tsx:1666,2210`;
SSE reader loops (`chat-stream.ts:176`/`external-alpha.ts:513`/`swarm-events.ts:79` — framing
differs, share only the pump if at all); `phoenixBaseUrl` defined twice
(`lib/phoenix/config.ts:28` vs `lib/phoenix/endpoints.ts:38`, different return shapes).

## Top 10 — ranked by safe consolidation value

“Safe” = exact/near-exact copies with a canonical home already present, low behaviour risk.

| # | Consolidation | Evidence | Effort/risk |
|---|---|---|---|
| 1 | **`failureText` + clamps/asserts → `lib/http.ts`/`api-envelope.ts`** | 5 copies, 3 identical (`completion.ts:1074` etc.); sentinel drift `sentinel.ts:428-432`; clone family in B | XS / Low |
| 2 | **Record/envelope readers → `lib/api-envelope.ts`** | `objectOr`×3 exact, `measuredCount`×4, `record/str/numOrNull` copies (C); canonical already exists, only 9 importers | XS / Low |
| 3 | **Formatters → `lib/format.ts` (new) + `lib/time.ts`** | `formatGiB`×3 (G-vs-GiB drift), `formatBytes`×2, `formatUptime`×2 exact, `formatDuration`×3 unit clash (D/E) | S / Low |
| 4 | **Delete dead duplicate API functions** | `api.ts:803` `searchCommands` (0 src callers; live `commands.ts:24`); `model-providers.ts:54` vs `api.ts:717` — keep typed one, delete/alias other; delete or adopt `lib/queries/memory.ts` (T) | XS / Low (verify callers first) |
| 5 | **Quota-claims single fetch** | `apex.ts:229` duplicates `model-menu.ts:233` incl. path constant (`apex.ts:201`/`model-menu.ts:119`); apex imports `loadQuotaClaims` from model-menu | XS / Low |
| 6 | **Capturing-client factory for bot clients** | `capturingFetch/errorBodies/messageFromBody/netFetch` duplicated (H) | S / Low–Med |
| 7 | **`useFloatingMenu` hook for popovers/dropdowns** | Identical listener/outside/Escape blocks in 8 files (P); geometry already shared | S / Low–Med |
| 8 | **Agent-UI shell + `fileIconFor`** | Header block ×5 files, icon fn drifted (Q); `shared.tsx` is the natural home | S / Low |
| 9 | **Project DTOs → `lib/projects.ts`** | 8 copied types, nullability drift (J); inspector/detail import from one definition | M / Med (honesty nullability — pin with existing honesty tests) |
| 10 | **Test loader → `tests/support/test-modules.mjs`** | 133 files re-transpile locally vs 24 using shared support (X) | M (mechanical) / Low |

Next tier (valuable, not “safe-first”): single view registry (A — high value, pinned-order tests);
`useAsyncData` hook migration (S); `workforce.ts`→typed feature libs (G);
`useMentionPalette` (R); Vitals/SystemMonitor merge (M); `cn()` adoption or deletion
(0 callers — either adopt in agent-ui/sections or remove `lib/utils.ts`);
`createServerBackedStorage` factory (W); unified `copyText` (U).

## False positives — intentional variants to leave alone (rename ≠ merge)

1. **Compat shims/re-exports, not copies:** `components/LionPet.tsx:1-3` (3-line re-export);
   `lib/theme.ts:5-6` and `lib/operator.ts:211` re-export generated keys from
   `lib/generated/protocol.ts:15,18,21` (single source, aliases are the duplication-free pattern);
   `export * from "./group-coordination-model"` (`group-coordination.ts`) and the pure-model/
   network split (`groups-profile-model.ts` vs `groups-profile.ts`) exist so tests run bundler-free.
2. **Phoenix relay layer** (`lib/phoenix/{client,proxy,rules,transform,sse}.ts`, wired `main.tsx:17`):
   intentional Alpha→Phoenix path/contract translation in front of `createApiClient`
   (`api-client.ts:176-178`); `rules.ts` endpoint tables mirror endpoints by design.
   Only its `record/str/rows` helpers overlap `api-envelope` (C) — and semantics differ (`{}` vs `null`).
3. **Raw `fetch` exceptions (documented):** `lib/multimodal.ts:142-153` (keeps error bodies),
   `lib/phoenix/proxy.ts:62` (backend relay), streaming/multipart via `apiFetch` directly
   (`lib/files.ts:28-32`, `lib/chat-stream.ts:292`, `lib/swarm-events.ts:69`).
4. **Same name, different endpoint/domain — rename, don’t merge:** `decideApproval`×4
   (company `company.ts:683` vs policy `policy.ts:168`/`workforce.ts:241` vs utilities
   `utilities.ts:237`); `listApprovals` (`company.ts:669`/`policy.ts:145`);
   `fetchInbox` (thread `inbox.ts:56` vs bot-DM `workforce.ts:144`);
   `fetchNotificationPreferences` (`notifications.ts:87` vs `proactive.ts:212`);
   `createCheckpoint` (project `workforce.ts:429` vs filesystem `workflows.ts:1213`).
   Exception: policy-vs-workforce `decideApproval` *is* the same endpoint (row G).
5. **`Tone`×5 are different vocabularies:** semantic (`detail-primitives.tsx:32`),
   traffic-light (`run-verification-view.ts:57`, `swarm-structure-view.ts:53`),
   extended sentinel (`sentinel.ts:437`), Tailwind palette (`ui-catalog.ts:39`).
   Namespace them (`TrafficTone`, `PaletteTone`); do not force one union.
6. **Bot editor vs read-only page:** `chat-shell/BotDetailPanel` (PATCH editor) vs
   `BotDetailView` (read-only survey) is deliberate (`BotDetailView.tsx:5-8`, `chat-shell/BotDetailPanel.tsx:23-27`).
   Only the drawer’s name collision/dialog hand-roll (O) should change.
7. **Different screens that look alike:** `OverviewSection` (navigation catalogue, `lib/overview.ts`)
   vs `DashboardSection` (ops stats, `lib/workspace.ts`+`lib/supervision.ts`);
   `AgentsSection` (custom agents, `lib/agents.ts`) vs `SubagentsSection` vs `BotOpsSection`;
   `RunsSection` vs `RunInspectorSection` (list vs inspector — the former embeds the latter);
   `WorkspaceVitals` header strip vs full vitals page; `detail-primitives.Section`
   (generic over `DetailState`) vs `ui.Section` (page chrome) — different props/behaviour (V).
8. **Plugin vs Company-OS company systems** (N/L) and **group activity vs coordination
   payloads** (K) may be genuinely different server contracts — consolidate shared
   presentation/helpers and naming first; merge screens/types only after contract comparison.
9. **Source-reading tests are partly by design:** many `tests/unit/*honesty*.test.mjs`
   files assert on source text intentionally. Consolidate the loader/read helpers (X),
   not the assertions. Likewise `optStr/optNum` “×3” in `api-envelope.ts:111-121` are
   overload signatures in one file, not duplication.
10. **SSE reader loops** (`chat-stream.ts`, `swarm-events.ts`, `external-alpha.ts`,
    `phoenix/sse.ts`) differ in framing/reconnect semantics — share a byte-pump
    only if framing is unified.

## Verification note

Counts were produced with `rg` and throwaway Node inventory scripts (outside the repo);
no `cargo`, build, or test commands were run, per scope. Line numbers are current as of
this audit; re-run `rg -n "failureText|formatGiB|searchCommands"` etc. to confirm before
acting on any row.
