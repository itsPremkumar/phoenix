# SurrealDB runtime gap inventory

**Snapshot:** 2026-10-24, based on the current workspace source. This is a runtime cutover inventory, not a data migration plan. The local alpha currently refuses `database.engine = "surreal"`; this is an intentional fail-closed gate, not proof that the full runtime has SurrealDB parity.

## Executive status

`phoenix serve` is still composed around the concrete SQLite `phoenix_storage::Store`. The SurrealDB crate already opens one engine and implements a meaningful set of backend-neutral repositories, but the live CLI either injects SQLite `Store` adapters or passes `None` for those seams. Many API handlers, runtime services, and workers still call `Store` directly. The current composition therefore cannot switch its primary database just by opening `SurrealRepositories` and filling the existing API `Extras`.

The most important structural blocker is the concrete `Store` in `phoenix_api::AppState`, `AgentRunner`, `RuntimeExecutor`, `TaskScheduler`/`AgentTaskExecutor`, the Phoenix scheduler, tooling setup, recovery, and usage startup. The API also has a broad direct-Store surface across its route modules. Repository traits cover useful slices, but are not yet a complete application-storage contract. Current work adds Surreal-aware usage/jobs/automation management and CLI read paths for trace and audit, owner-scoped run messages, semantic-memory relationship edges in the Rust API/frontend, and frontend run API alignment; these slices do not change the full-runtime status.

## Serve composition: current wiring

Evidence: `crates/hosts/phoenix-cli/src/serve.rs`.

| Startup/runtime concern | Current code path | Cutover status |
|---|---|---|
| Engine selection | `run` returns an error immediately for `DatabaseEngine::Surreal` (line 13). | Explicit blocker; no Surreal server startup is currently reachable. |
| Primary store | `Store::new(&database)` (line 43) opens SQLite. | SQLite-only runtime root. |
| API health/readiness | `/api/health` and `/api/ready` use `StorageHealthRepository`; SurrealEngine implements it and `SurrealRepositories.health` exposes the shared connection. | Serve currently injects SQLite because Surreal startup is still gated. Surreal health also checks the engine marker so a reachable but uninitialized/mismatched datastore is not reported ready. The API probes can query the selected database once Surreal composition is wired. |
| Memory | `memory_repository = Arc::new(store.clone())` (line 44); same repo is used for expiry, agent, API, maintenance and sentinel. | The memory seam exists, but serve supplies SQLite. |
| Task/run/tool ledger | The three repository trait objects are all `Arc::new(store.clone())` (lines 48–51), then passed to workers/API. | Seams exist, but serve supplies SQLite. |
| Recovery | Startup calls `run_repository.recover_in_flight_runs()` (line 68). | Backend-neutral recovery contract; current serve injects SQLite. Surreal adapter is implemented for installation-wide recovery, but is not yet selected by serve. |
| Provider usage | `StoreUsageSink::new(store.clone())` (line 80). | Sink has a repository constructor, but serve uses SQLite. |
| Tool/plugin setup | `setup::build_tooling(&config, store.clone(), ...)` (line 94). | Tooling setup takes concrete `Store`. |
| Automations | `build_automation_service_with_repositories` receives `Arc::new(store.clone())` for automations (around line 119); the builder also passes `Store` to its executor. | Automation repository adapter exists, but is not selected; execution still persists threads/messages through Store. |
| Agent/subagent | `AgentRunner::new(store.clone(), ...)` with selected repositories added afterward; `AgentTaskExecutor::new(..., store.clone())`. | Partial repository injection; the runtime objects retain SQLite dependencies. |
| API extras | Memory, run, task and tool-ledger are supplied, but are SQLite-backed. Conversation, context-window, goal-contract, identity, ownership and usage are `None` (around lines 224–240). | Surreal-capable seams are not wired for most of these domains. |

The automation helper documents the limit directly: its executor still receives the host runtime store for operations whose repositories have not been ported. `crates/hosts/phoenix-cli/src/automation_runtime.rs` confirms `RuntimeExecutor` stores a concrete `Store` and uses it to resolve/create threads and insert messages. `crates/hosts/phoenix-cli/src/usage.rs` has `StoreUsageSink::with_repository`, but serve currently calls `new(Store)`.

## Existing SurrealDB adapters and their live wiring

`crates/platform/storage/phoenix-storage-surrealdb/src/runtime.rs` composes the currently implemented adapters over one `SurrealEngine`; `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs` exports them. `crates/hosts/phoenix-api/src/lib.rs` has optional `Extras` for many, but the CLI wiring above does not provide a Surreal composition.

| Feature | Surreal adapter present | API/repository injection available | Current limitation |
|---|---|---|---|
| Agent memory and memory graph | `SurrealMemoryStore` implements `MemoryRepository` (`memory.rs`). | API `Extras.memory_repository`; `AgentRunner::with_memory_repository`; serve workers accept `MemoryRepository`. | Serve injects SQLite `Store`. Memory-specific endpoints can use `MemoryService`, but API analytics/other operations still include direct Store calls. |
| Conversations and transcripts | `SurrealConversationRepository` (`conversation.rs`) also persists thread state, ordered thread history using an atomic per-thread sequence, and thread branches. Thread search now uses native SurrealDB `LIMIT … START …` paging with stable ordering. | API `Extras.conversation_repository`; `AgentRunner::with_conversation_repository`; owner-scoped repository paths cover thread create/list/detail/search/update/move/delete, transcripts and queues, paginated messages, state, history, goals, compaction, undo, and branch creation. The Surreal API integration test exercises these paths and checks the SQLite sentinel remains empty. | CLI passes `None`; run summaries, browser/session/project routes and many adjacent thread/run endpoints still use Store. |
| Transcript discovery/scroll/read/browse | `SurrealSessionSearchRepository` (`session_search.rs`) uses the `message.search_text` FULLTEXT BM25 index. | API `/api/sessions/search` and `/api/threads/search/content` accept `Extras.session_search_repository`; local integration coverage exercises discovery, content search, read, scroll and browse with an empty SQLite sentinel and a second owner. The agent `session_search` tool now accepts the same injected repository and scopes it per authenticated owner. The SQLite compatibility repository applies owner constraints within discovery, read, scroll and browse queries. | CLI currently passes `None` because Surreal serve is still gated; the SQLite-backed compatibility path remains the default. |
| Context windows | `SurrealContextWindowRepository` (`context_windows.rs`). | API `Extras.context_window_repository`; `AppState::context_windows()` centralizes optional fallback. | CLI passes `None`, so the helper falls back to SQLite Store. |
| Runs and run events | `SurrealRunRepository` (`run_repository.rs`) now includes installation-wide interrupted-run recovery, reconciled atomically per owner. | API `Extras.run_repository`; agent and API use `with_run_repository`/repository branches. Thread-scoped run listing/inspection, active-run listing, AgentRunner child-run activity, startup recovery, `GET /api/threads/{thread_id}/runs/{run_id}/events`, browser SSE replay and run-event inspection use the contract, including owner-scoped latest-event lookup. Surreal startup recovery enumerates owners and reconciles each in a transaction. It reconciles eligible runs, journals transitions, expires approvals on terminal runs, and marks pending tool intents indeterminate in one transaction. | CLI still injects SQLite Store and the Surreal serve gate remains. Surreal recovery currently resumes only proven root chats; interrupted subagent resumption parity is not implemented. Other API and runtime paths remain Store-backed. |
| Workforce bots | `SurrealBotRepository` (`bot_repository.rs`) now persists owner-scoped bot profiles, revisions, workforce events, usage/inbox views, and the shared fleet kill switch. | It is exported through `SurrealRepositories.bots`; storage-level lifecycle and owner-isolation coverage has been added. API and AgentRunner now accept/inject it for bot profile reads, lifecycle operations, usage, events, and catalog listings. | `phoenix serve` still injects SQLite; tool/model config, routines, managed subagents, swarms and the remaining workforce surface are still Store-backed. |
| Agent-to-agent messages | New `AgentMessageRepository` and `SurrealAgentMessageRepository` cover direct messages, swarm blackboard messages, inbox reads, and read/ack updates. `phoenix-api/src/workforce.rs` routes now use `AppState::agent_messages()` for DM, inbox, swarm messages, read, and ack operations. | SQLite Store adapter preserves the current message methods. Surreal tables use owner-scoped messages and existing bot/swarm graph references; focused storage coverage exercises inbox and acknowledgement owner isolation. | API Extras and runtime composition expose the seam, but `phoenix serve` must inject `SurrealRepositories.agent_messages`. Swarm create/member/state/task operations, managed subagents, and incidents remain coupled to Store. Verify SurrealQL and run focused tests after shared Cargo jobs finish. |
| Workforce bot settings and routines | New `BotConfigRepository` with Store compatibility and `SurrealBotConfigRepository` adapters covers model overrides and routine CRUD. `routes/workforce.rs` uses `AppState::bot_config()` for these paths and routine counts. | Surreal schema includes owner-scoped `bot_model_config` and `bot_routine` records, with unique owner/bot and owner/bot/name indexes; storage coverage checks CRUD and owner isolation. | `phoenix serve` must inject `SurrealRepositories.bot_config`. Managed subagents, incidents, and swarm lifecycle/membership/task orchestration remain Store-backed. Verify SurrealQL and run focused tests after shared Cargo jobs finish. |
| Managed subagents | `ManagedSubagentRepository` and `SurrealManagedSubagentRepository` now persist adopted subagent profiles, checkpoints, heartbeats and results. All persistence in the `/api/subagents` control-plane handlers uses `AppState::managed_subagents()`. | Surreal schema is owner/name unique; storage coverage checks CRUD lifecycle updates and owner isolation. SQLite behavior remains behind the Store adapter. | `phoenix serve` must inject `SurrealRepositories.managed_subagents`. Swarm lifecycle/membership/task orchestration and incidents remain Store-backed. Verify SurrealQL and tests after shared Cargo jobs finish. |
| Tasks and dependency edges | `SurrealTaskRepository` (`task_repository.rs`); core facade also has owner-scoped task, lease, dependency and event operations. | API `Extras.task_repository`; agent, task routes, browser task inspection and run-to-task verification consume the trait. | CLI injects SQLite Store. Rich task/workforce paths continue to call Store directly; scheduler/executor also retain Store for assignment, dispatch, budget, result and swarm behavior. |
| Goal contract/integrity | `SurrealGoalContractRepository` (`goal_contract_repository.rs`). | API `Extras.goal_contract_repository`; goal completion and contract routes have repository-aware branches. | CLI passes `None`; core goal create/list/state and several goal-task graph paths remain Store-backed. |
| Tool invocation ledger | `SurrealToolLedgerRepository` (`tool_ledger.rs`). | API extra and `AgentRunner::with_tool_ledger_repository`. | CLI injects SQLite Store; startup pending-invocation reconciliation and some API reads still use Store. |
| Approval lifecycle | `SurrealApprovalRepository` now exposes owner-scoped pending reads, create with run checkpoint, decision, expiry, one-time consume and revoke. Core approval lifecycle operations use transactions to update run state and append run events. | API extras wires list/decision routes through caller-scoped repository; `AgentRunner` routes approval creation, lookup, expiry, consume and revalidation revoke through the injected repository. API-level list/decision test and storage-level checkpoint/decision/consume/expiry lifecycle test pass. | CLI still selects SQLite and Surreal server startup remains gated. Agent-initiated park/resume and revoke behavior still need end-to-end verification. |
| Peer identities, invites, pairings and receipts | `SurrealPeerRepository` persists these records with installation ownership; invite acceptance transitions the invite, records identity and creates pairing in one SurrealDB transaction. | `/api/peers` accepts an injected `PeerRepository`; runtime composition anchors it to `NETWORK_OWNER` to preserve the installation-wide legacy semantics. Storage/API tests cover the lifecycle and empty-SQLite behavior. | The live CLI remains SQLite behind the serve gate. Peer transport is still reported unavailable, and message/DM transport is outside the current peer storage contract. |
| Project records and collaboration | `SurrealProjectRepository` supports owner-scoped CRUD and persists project domain rows. Event journal writes now allocate a per-project sequence transactionally and enforce a unique owner/project/sequence index. | API project routes consume `Extras.project_repository`; the Surreal adapter is part of `SurrealRepositories`. | Serve still injects `None` because the Surreal runtime is gated. The adapter needs compatibility verification across each project domain family, and project/thread calls still include Store-backed operations. |
| Identity and resource ownership | `SurrealIdentityRepository` implements both `IdentityRepository` and `OwnershipRepository` (`identity.rs`). | API `Extras.identity_repository` and `ownership_repository`; AuthService now uses only `IdentityRepository`, and router composition selects the injected identity repository. PAT resolution uses the same repository. | CLI passes `None`, so the compatibility `Store` adapters remain selected. |
| Provider usage | `SurrealUsageRepository` (`usage_repository.rs`). | API `Extras.usage_repository`; `/api/usage`, diagnostics usage totals, and the usage sink have repository paths. | CLI serve still injects SQLite and constructs the compatibility usage sink; Surreal usage is not selected by the live server. |
| Automations | `SurrealAutomationRepository` (`automation.rs`). | `AutomationService::new(Arc<dyn AutomationRepository>)`; CLI helper accepts an automation repository. | Serve passes Store. Even after repository selection, `RuntimeExecutor` uses Store for thread/message persistence. |
| Scheduled jobs | `SurrealScheduledJobRepository` (`scheduled_repository.rs`) implements the scheduled-job repository contract, including an atomic occurrence ledger. | `phoenix_scheduler::Scheduler::with_repository` can use the contract. | API `AppState::scheduler()` and CLI serve still construct the scheduler from SQLite Store; it is not wired into the Surreal runtime. Cron jobs are a separate family. |
| Cron API jobs | `SurrealCronRepository` persists owner-scoped cron definitions and run history, and exposes due-job queries. | Cron CRUD/status/history routes accept `Extras.cron_repository`; the API repository branch is principal-scoped, storage/API coverage checks owner isolation, and `CronScheduler::with_repository` consumes the cron persistence contract. | The live serve path does not construct this scheduler or inject its Surreal repository; the scheduler still uses Store for thread creation and AgentRunner execution. Scheduled execution is not a complete SurrealDB runtime path. Keep the serve gate enabled until worker wiring, owner policy, retries and recovery are implemented and verified. |
| Audit reads | `SurrealAuditRepository` (`audit_repository.rs`) implements the cursor, kind-filter, recent, and detail read contract and is now part of `SurrealRepositories`. | API `Extras.audit_repository` and audit routes use the injected contract. | CLI serve does not supply it. Surreal audit appends are currently limited to a compatibility-shaped core event; general `AuditEvent` write/recovery parity is not complete. |
| Operator benchmark and credential request records / RSI calibration | `SurrealOperationsRepository` stores benchmark results, credential-request metadata, and calibration predictions in the shared Surreal engine. Credential secrets remain outside these records. | `OperationsRepository` is part of `SurrealRepositories`; benchmark, credential-request, and calibration API handlers use `Extras.operations_repository`, with a SQLite compatibility implementation. The Surreal API test checks that the SQLite sentinel remains empty. | `phoenix serve` still runs the SQLite composition; SurrealDB startup remains gated. These installation-level operator records are not owner-partitioned, matching the existing SQLite tables. |
| Mod policy rules, review holds, and decision ledger | `SurrealModRepository` persists ordered rules, open/resolved holds, and mod decisions in schema-defined `mod_rule`, `mod_hold`, and `mod_audit` tables. Hold resolution is a conditional update so concurrent reviewers cannot resolve the same held row twice. Rule upsert preserves its original creation order. | `SurrealRepositories.mods` is shared by owner-scoped compositions; API `/api/mods` reads, preview, hold queue, resolution, and audit routes use the injected `ModRepository`. Storage and API tests exercise the Surreal adapter while checking the SQLite sentinel remains empty. | SQLite `serve` injects its Store adapter, and Surreal server startup remains gated. Mod policy itself remains installation-wide, matching the existing tables; this addition does not establish full runtime cutover. |
| Installed skills and curation | `SurrealSkillRepository` persists installed-skill metadata, tiers, proposals, usage counters, pins, revision snapshots, graph edges and curator journal records. Surreal schema has unique skill names, tier names, revision `(skill_name, version)`, and graph `(from_skill, to_skill, relation)` constraints. | `SurrealRepositories.skills` is injected through API `Extras.skill_repository`; database-backed operations in `routes/skills.rs` use `SkillRepository`, with the Store implementation as SQLite fallback. Storage and API sentinel tests cover the Surreal adapter and confirm the API does not write the SQLite sentinel. SQLite serve explicitly injects its Store adapter for compatibility. | Discovery and authoritative skill files (`SKILL.md`, custom skill content and export/import files) remain filesystem-backed. The `/api/skills/workshop/evolution` routes are the proposal lifecycle already represented by skill proposals and revisions. The independent `phoenix-skill-evolution` crate also has its own SQLite registry for library/workflow tests. Surreal serve startup remains gated. |
| OpenAI-compatible assistants | `SurrealAssistantRepository` stores owner-scoped assistant, compat-thread and compat-run id mappings in Surreal tables; assistant resources are native bot/thread/message/run records accessed through the existing repositories. `thread.bot_id` and `thread.chat_scope` preserve specialist selection. | `SurrealRepositories.assistants` is composed over its owner-scoped bot, conversation and run repositories. The API's `/v1/assistants`, `/v1/threads`, message and run routes use `AssistantRepository`; SQLite remains the default compatibility adapter. Storage and API sentinel tests cover owner isolation and Surreal-only writes. | The Surreal API repository is not yet selected by `phoenix serve`, which still fails closed for Surreal and opens SQLite. Other Store-backed cross-surface operations such as `/api/operator` still require separate adapters. |
| Native self-evolution candidate workflow | `EvolutionRepository` defines the backend-neutral contract for experiments, candidates, evaluations, benchmark examples, traces, version history and decisions. `SurrealEvolutionRepository` stores these domains in schema-defined Surreal tables and binds queries, mutations, target versions and child evidence to an owner. Version promotion and rollback use transactions. | `SurrealRepositories.evolution` composes an owner-scoped adapter. Each native `/api/evolution` persistence handler derives `memory_owner_for_principal` and scopes its repository before reading or writing. Storage and API tests cover owner isolation and confirm the SQLite sentinel remains empty on the injected Surreal path. | The SQLite `Store` adapter deliberately ignores `scoped_to` to retain the existing installation-wide compatibility behavior; this is a legacy limitation for SQLite mode. SurrealDB mode filters each evolution domain by owner. The serve path still needs to inject `SurrealRepositories.evolution`, and the serve gate remains. `phoenix-skill-evolution` remains a separate SQLite registry used by standalone workflow tests. |

These rows mean an adapter and a seam exist; they do **not** mean full route or runtime parity. In particular, a backend-neutral trait implementation can serve a route branch while another path in the same feature still bypasses it through `state.store`.

## CLI commands now selecting Surreal repositories

The CLI `trace` command uses `SurrealRepositories.runs` for thread run listing and
cursor-pages the run event journal. The CLI `audit list` and `audit show` commands
use `SurrealRepositories.audit`. These are read paths over the configured Surreal
database; they do not enable `phoenix serve` or prove server-side Surreal usage
recording. CLI config loading for these paths treats a missing config as defaults,
but propagates malformed or invalid config instead of silently selecting SQLite.

The CLI `threads` commands now use the configured conversation and run repositories
for listing, display, archive/unarchive, deletion, import, and export. API thread
export and token-usage reads use the same owner-scoped repositories. Surreal thread
posture and session-name metadata now lives on the Surreal thread record, with a
database unique index for session names, and the API, agent runner and CLI read/write
it through `ConversationRepository`. Cross-session peer registration, inbox queries,
message decisions, expiry, and unread state now have a backend-neutral repository
and a SurrealDB adapter. The API routes, `phoenix sessions` CLI, and agent peer
registration accept that repository. The live server still supplies SQLite and the
agent runtime still has other direct Store operations, so this adapter alone does
not unblock server cutover.

The semantic memory endpoint now adds an `edges` array to its existing `data`
envelope. Each edge is a subject–predicate–object projection of a returned
owner/scope-filtered semantic row. It is intentionally not queried from
`memory_relation`: that table links generic `memory_item` ids, while semantic
beliefs have separate `memory_semantic` ids. The frontend accepts old responses
without `edges` and renders relationships when the API provides them. Serve still
injects SQLite memory, so this API change is not evidence that the served UI is
already reading SurrealDB.

## Frontend boundary and remaining contract issue

The frontend does not connect to SQL directly. Browser API requests pass through
`apps/frontend/src/app/api/[...path]/route.ts` and `apps/frontend/src/lib/phoenix/proxy.ts`
to the Rust API, so database selection and SurrealDB support belong in Rust storage and
runtime composition. Keep the existing HTTP payloads, owner scoping, and error/empty
semantics stable while replacing persistence underneath them.

`apps/frontend/src/lib/history-store.ts` uses browser IndexedDB for the optional local chat
archive (with a legacy localStorage import). This is client-side cache/archive state, not a
SQL database or server source of truth; explicitly preserve and document that boundary.

Thread search pagination now has an end-to-end offset contract: `threads-ext.ts` walks bounded
200-row pages, `transform.ts` forwards `limit` and `offset`, the Rust API reads an owner-scoped
repository page, and the Surreal repository uses native `LIMIT … START …` with stable ordering.
The adapter retains a compatibility offset fallback for older unpaged responses. This closes
the earlier 200-thread truncation in the migrated thread-search path; it does not establish
Surreal runtime parity for other routes that still call `Store` directly.

The frontend has no client for `/api/sessions/search`; it currently exposes that tool name in
`src/lib/agent-ui.ts`. Verify that agent retrieval tools call the same owner-scoped Surreal
session-search repository as the API route, rather than treating the existence of that route as
proof that the agent UI can use it.

### Thread route repository coverage

`crates/hosts/phoenix-api/src/routes/threads.rs` now uses the injected, principal-scoped
`ConversationRepository` for thread search/content search, detail/update/move/delete, message
listing and pagination, thread state/history, thread goals, compaction/undo, branch creation, and
queued-message draining. Each corresponding `state.store` occurrence in those paths is the
existing SQLite-mode fallback. The Surreal conversation integration test exercises the routes,
including foreign-owner denial and non-disclosure for thread and transcript search.

The remaining direct Store calls in `routes/threads.rs` are a separate set of dependencies:
run inspection/event reads use the optional `RunRepository` with a SQLite fallback;
Thread artifact, feedback, upload, agent-message, agent-roster, and thread-scheduled-task
operations plus suggestion listing now use owner-scoped `ConversationRepository` methods with
SurrealDB records and schema definitions; the SQLite adapter remains the compatibility
implementation.
This route-level coverage does not remove the CLI serve gate or the SQLite Store required by
`AppState` and AgentRunner.

### Partial operations-route repository wiring

`routes/operations.rs` now reads database health through `AppState::database_health` and reads
recent runs through the owner-scoped `RunRepository` for runtime, metrics, resources thread
counts, event-loop, reliability, security-audit summaries, system vitals/history/alerts/processes,
console run summaries, run supervision, and their event reads. It reads usage aggregates through
`UsageRepository` for console stats and usage. This is partial route wiring only:
the notification endpoints and unread-count summaries now use the owner-scoped
`NotificationRepository` (with a legacy SQLite adapter). The authenticated RSI forecast now
obtains completed and unsuccessful run counts through an owner-scoped `RunRepository`; SurrealDB
performs native owner-filtered aggregations, and SQLite includes that owner's rows plus unclaimed
legacy rows. A storage error returns an API failure instead of being presented as a zero-run
forecast. Benchmark results, credential-request metadata, and RSI calibration records now use the
injected `OperationsRepository`, with Surreal tables in the shared runtime composition; credential
secrets remain outside these records. Provider usage detail, event artifacts and several other
operations handlers remain Store-backed. Most route families listed below still require repository
contracts and Surreal parity.

The repair queue now has a `RepairRepository` contract and Surreal tables for attempts and operator
handoffs. API reads/resolution and `phoenix repair queue|resolve` now select the configured
repository; the Surreal storage integration test covers attempt persistence and the open-to-resolved
handoff lifecycle. There is no active repair executor/producer in the current runtime, so this
closes the exposed persistence paths but does not remove the broader Surreal serve gate.

The notification repository is included in `SurrealRepositories`; its Surreal tables enforce
owner-scoped inbox and preference reads/updates. The API integration coverage exercises create,
unread-count, and mark-read against SurrealDB while checking that the SQLite compatibility store
remains empty for those records. SQLite's existing notification tables have no owner column, so
the compatibility adapter deliberately retains their single-operator global semantics.

## SQLite Store usage that remains in the request/runtime path

### Other SQLite databases in the workspace

The primary `phoenix_storage::Store` is not the only SQLite database. A repository-wide
dependency and connection scan (`rg -l "rusqlite|sqlx" crates -g Cargo.toml` and
`rg -n "Connection::open|sqlx::" crates -g '*.rs'`) found these additional cases:

| Component | SQLite usage | Cutover treatment |
|---|---|---|
| `apps/backend/packages/harness/alpha/peer_network` reference copy | Contains a Python `PeerNetworkStore` backed by SQLite, but `apps/backend/README.md` explicitly says the directory is not a service and nothing in it is started, imported, or served. `git ls-files apps/backend` confirms only the 15 contract-pin source files are checked in; the Python runtime/config/dependencies are absent. | **Not a live database and not part of the Rust runtime cutover.** Do not add a second Python runtime or SurrealDB database for this reference copy. Preserve its frontend contract pins while implementing the corresponding live peer-network surface in Rust. |
| `phoenix-skill-evolution` | `src/registry.rs` implements a standalone SQLite registry used by its workflow tests and library API. Separately, the native `/api/evolution` routes now use `EvolutionRepository`, with SQLite and SurrealDB adapters. | The native Surreal adapter is implemented but is not yet selected by `phoenix serve`; runtime composition remains a serve-startup integration task. The standalone SQLite registry remains test/library-only and is not opened by `phoenix serve`. |
| `phoenix-turso-bench` | SQLite is one side of a comparative benchmark. | Keep SQLite as an explicitly test/benchmark-only dependency; it is not an application persistence database. |
| `phoenix-storage` examples | Turso probing/conversion utilities read or write SQLite files. | Keep as explicit import/compatibility tools; they must not be part of the normal Surreal runtime. |
| `phoenix-storage-surrealdb` migration module and integration tests | SQLite is opened as a migration source and fixture. | Keep as migration-only code and tests. The source database must remain read-only during migration. |

This inventory distinguishes application persistence from compatibility tooling. A successful
Surreal server must not open the primary Store or the skill-evolution registry as hidden SQLite
backends. Test fixtures and an explicit SQLite-to-Surreal import command may continue to use
SQLite by design.

### API state and all-route dependency

`crates/hosts/phoenix-api/src/lib.rs` defines `AppState.store: Store` and constructs `AgentRunner::new(store.clone(), ...)` inside `router_with_extras`. Its `scheduler()` method also constructs `phoenix_scheduler::Scheduler` directly from Store. That makes Store a mandatory API/runtime object even when optional repositories are supplied.

The direct-call scan `rg -n "state\\.store\\." crates/hosts/phoenix-api/src/lib.rs crates/hosts/phoenix-api/src/routes` finds Store calls across the API root and many route modules. High-density groups include:

| Feature family | Direct Store call sites to port or route through repositories |
|---|---|
| Goals, task graph and task lifecycle | API root `lib.rs`; `routes/contracts.rs`; `routes/browser.rs`. Repository-aware task/contract branches already cover only part of these handlers. |
| Threads, messages and browser run surfaces | API root `lib.rs`; `routes/threads.rs`; `routes/sessions.rs`; `routes/browser.rs`; `routes/assistants.rs`; `routes/projects.rs`. Conversation injection covers some transcript/thread operations, not the full route family. |
| Workforce, swarms, groups and collaboration | `routes/workforce.rs`; plus API-root task operations remain SQLite-backed. Group API routes now use `GroupGraphRepository` across CRUD, membership, messages/reactions/readers, presence/activity, claims, rules, links, goals/events and nested parent/relay operations. The Surreal adapter and runtime composition exist, but CLI serve still injects Store; group ownership scoping, transaction boundaries, natural-key uniqueness and sequence concurrency need review before cutover. Swarm repository operations are incomplete and are not exposed through API Extras/runtime composition. Workflow route persistence has an injectable `WorkflowRepository` with Store and Surreal adapters, but serve does not inject it; workflow execution and trigger workers still need a parity audit. |
| Projects and project coordination | `routes/projects.rs`; `routes/project_instructions.rs`; `routes/company.rs`. Owner-scoped project CRUD (create/list/get/update/archive/restore) now has a `ProjectRepository`, Surreal adapter/schema, runtime composition and an API sentinel test. Decisions, project goals/claims/approvals, crew/presence, events/journal, locks/handoffs/conflicts/checkpoints/trajectories, and project/thread linkage remain Store-backed. |
| Runtime operations, approvals, notifications and audit | `routes/operations.rs`; `routes/audit.rs`; `routes/effects.rs`; `routes/estop.rs`; `routes/repair.rs`; `routes/harness.rs`. Basic operations/console thread and bot counts now consume the injected conversation and bot repositories, alongside existing run, usage, memory and notification repository paths. Repair queue list/resolve reads use the injected repair repository, and the CLI queue/resolve commands select the configured engine; the core retry/executor does not yet produce repair attempts through that contract. Surreal core schema/facade coverage is not equivalent to the remaining operations API behavior. |
| Learning feedback, decision cache, and legacy beliefs | `routes/learning.rs` now uses an injectable `LearningRepository`; the SQLite `Store` is its compatibility adapter and `SurrealLearningRepository` persists feedback events, feedback statistics/opportunities, decisions, and legacy key/value beliefs in schema-defined Surreal tables. API and storage tests cover the injected Surreal path and SQLite sentinel. | This vertical does not cover scoped epistemic `memory_beliefs` (a distinct subsystem), nor the remaining `routes/engines.rs`, `routes/inventory.rs`, `routes/brain.rs`, and `routes/recipes.rs` persistence. `phoenix serve` still selects SQLite behind the startup gate; runtime composition must be wired by the serve cutover before production SurrealDB usage. |
| Channels, scheduling/cron and contracts/deliveries | `routes/channels.rs`; `routes/contracts.rs`. Cron API CRUD/history now has a Surreal repository branch, but the cron worker/dispatcher remains Store-backed. Surreal automation repository coverage is not a replacement for the separate Phoenix scheduler, channel bindings, or deliveries. |
| Assistant compatibility and cross-surface operations | `routes/assistants.rs`; `routes/operator.rs`; `routes/tool_permissions.rs`; `routes/war_rooms.rs`. `/api/peers` now has a `PeerRepository` branch, but the served CLI does not inject it while SurrealDB startup remains gated. |

Some API handlers now select an injected repository for the main operation and still perform Store reads/writes for adjacent operations, fallback behavior, graph assembly, run events, ownership metadata, or compatibility response construction. A route-by-route parity audit is necessary before replacing the Store field or removing the gate.

### Runtime crates outside the API

* `crates/plugins/scheduling/phoenix-scheduler/src/lib.rs`: `Scheduler` can now own `ScheduledJobRepository`, but the live `AppState::scheduler()` still calls the SQLite compatibility constructor; CLI serve must inject the Surreal adapter after the wider runtime is ready.
* `crates/plugins/delegation/phoenix-orchestrator/src/lib.rs`: `TaskScheduler` stores `Store` alongside `TaskRepository`; fallback paths query assignment, dispatch blockers, swarm budgets and dependency results through Store. `AgentTaskExecutor` accepts Store for workforce/run/thread operations. `crates/plugins/delegation/phoenix-orchestrator/src/scheduler.rs` separately owns Store for cron jobs.
* `crates/hosts/phoenix-cli/src/automation_runtime.rs`: concrete Store for automation thread/message persistence.
* `crates/hosts/phoenix-cli/src/usage.rs`: Store constructor exists alongside repository constructor; the live serve path uses the Store constructor.
* `crates/hosts/phoenix-cli/src/setup.rs` (called by serve): tooling setup is passed Store. Inspect/port its persisted tool permissions and related startup state before cutover.
* `crates/plugins/agents/phoenix-agent/src/lib.rs`: `AgentRunner::new` requires Store. Repository setters cover memory, conversation, context windows, runs, tasks, goal loops, tool ledger, and cross-session messaging; child-run activity now reads through `RunRepository`. The thread goal-loop API and interactive/scheduled agent continuation loops use the injected owner-scoped `GoalRepository`; SQLite remains their compatibility fallback. Other agent state and operations still depend on Store, and CLI serve currently supplies SQLite adapters.

## Separate persistence that a Surreal engine switch would not automatically absorb

These are separate from `phoenix_storage::Store`; they should be explicitly included or excluded in the product persistence boundary rather than treated as migrated automatically:

* `crates/hosts/phoenix-api/src/routes/checkpoints.rs` opens `phoenix_checkpoint::CheckpointStore` on filesystem roots.
* `crates/hosts/phoenix-cli/src/serve.rs` calls `phoenix_letta::service_from_config`, whose stateful-agent service has its own configured store/memory root.
* The skill curator and skill library read/write skill files through filesystem paths (`phoenix_skills::SkillLibrary`). Some skill metadata is additionally persisted in Store through API routes.

## Dependency-aware migration order

1. **Freeze the persistence boundary and parity checklist.** Enumerate every Store method used by API, agent, schedulers, orchestrator, tooling, and startup. Match each operation to an existing trait or define the missing domain contract. Treat direct Store references as blockers, even when an adapter or schema table exists.
2. **Make runtime construction backend-selectable without a fallback.** Open one `SurrealRepositories` instance from configured local Surreal endpoint/path, select the configured owner policy, and build all downstream services from that one engine. Keep the current fail-closed gate until each required operation below is implemented and wired.
3. **Identity and ownership.** Wire the Surreal identity/ownership adapter first so API authentication, resource ownership, and owner-scoped repository behavior share one identity source. Add owner-scoped route coverage before enabling multi-user paths.
4. **Agent conversation and context state.** Wire Surreal conversations and context windows into API and AgentRunner; remove Store fallbacks from those paths only after thread/message/context operations used by UI and tools have parity.
5. **Agent execution ledger.** Wire run/event, tool-ledger, and usage adapters together. Port startup recovery and reconciliation, event streaming/replay, pending tool recovery, provider usage accounting, and their API readers so records remain consistent across interruption.
6. **Goals, tasks and orchestrator.** Finish parity for goals/contracts, dependency graph, leases/claim lifecycle, cancellations, review, verification events, task-run linkage, swarm/assignment/budget/settlement operations. Replace Store inside `TaskScheduler`, `AgentTaskExecutor`, and corresponding API branches as one dependency group.
7. **Automation and scheduler families.** Wire Surreal automation persistence and refactor `RuntimeExecutor` to repository contracts; separately port Phoenix scheduled jobs and cron jobs. Ensure both API-triggered and background executions share the same repositories.
8. **Remaining application domains.** Port grouped Store-only API families (workforce/groups/project collaboration, approvals and operations, audit, learning/skills, channels, capabilities/evolution, operator tooling, and war rooms) to typed repositories and verify each endpoint's ownership, failure, and deletion behavior. Project CRUD alone does not cover collaboration tables. Schema-only/core-facade support does not satisfy this gate.
9. **Separate persistence decisions and local operations.** Document whether checkpoints, Letta state, and filesystem skill artifacts stay separate or move behind Surreal-backed interfaces. Verify local config, backup/restore, schema upgrades and recovery for the chosen boundary.
10. **End-to-end cutover evidence.** Run the full local server with Surreal selected; prove it opens only the configured Surreal database, then exercise frontend/API flows for auth, memory graph/hybrid retrieval, conversations, runs/events, tools/usage, tasks/goals, automations, and the remaining enabled routes. Verify restart/recovery and backup/restore. Remove the startup gate only after this evidence is green and there is no SQLite fallback in the selected Surreal mode.

This ordering prioritizes the foundational owner model and the agent's persistence chain before the wider UI feature surface. Some work can proceed in parallel after contracts are defined, but the runtime composition and end-to-end parity gate depend on those domain contracts being complete.
