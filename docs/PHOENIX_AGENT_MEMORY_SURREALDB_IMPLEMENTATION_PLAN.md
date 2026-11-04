# Phoenix agent memory on SurrealDB: implementation plan

**Status:** implementation in progress; the application has not cut over to SurrealDB.  
**Date:** 2026-10-23  
**Goal:** use a local SurrealDB database for Phoenix's durable state and build Rust memory components only where Phoenix needs application behavior that the database does not provide. Keep one source of truth, one backup/restore story, offline-capable operation, and the existing authenticated Phoenix API for the browser.

## Decision

Use SurrealDB's embedded Rust engine with a persistent local SurrealKV directory as the intended local target, behind Phoenix-owned domain repositories. Keep the existing SQLite `MemoryService` behavior as the compatibility baseline and migration source until parity is proven. Add Rust modules for agent-memory policy and workflows—source capture, reconciliation, bounded retrieval planning, context assembly, lifecycle, and outbox work—not a second general-purpose datastore.

### Storage selection rule

For each durable capability, first map it to an existing SurrealDB primitive and use that primitive as the source of truth: records and transactions for canonical memory, full-text and vector indexes plus database-side rank fusion for retrieval, relation records and traversal for the graph, changefeeds/live queries for change propagation, and the database export/import format for backup and restore. Add Phoenix-owned Rust code only for domain policy or for an explicit gap in those primitives; do not build a parallel key/value, graph, vector, journal, or backup engine. A gap must name the missing behavior, its owner, and the compatibility evidence before it gets a custom implementation.

SurrealDB Agent Memory is a separate product. Current official documentation says it has no supported in-process API, describes self-hosted/air-gapped deployment as a qualifying Enterprise engagement, and lists the free Sandbox as a one-off hosted token allowance. Phoenix's free/local profile therefore uses the database engine plus Phoenix's own Rust memory code, not the Agent Memory product binary/service.

### User priority: SurrealDB first, custom Rust only for demonstrated gaps

The implementation order is a hard project constraint: for each memory or storage capability, first determine whether the already-selected SurrealDB local engine supports it in the free local profile. Use SurrealDB's records, schema, transactions, indexes, full-text and vector search, graph relations/traversal, live queries/changefeeds, and backup/import/export directly wherever they fit. Prefer this existing database capability over adding a Phoenix-specific persistence mechanism.

Build Rust components only for Phoenix application semantics that SurrealDB does not provide (for example consent/retention decisions, provenance policy, context assembly, and workflow orchestration), or for a narrowly evidenced database gap that blocks a required behavior. Each gap implementation must document: the missing primitive, why existing SurrealDB functionality cannot satisfy the behavior, the smallest compatible Rust adapter, and the test or compatibility evidence. It must not become a second general-purpose database. Keep the local profile fully offline and free of hosted or Enterprise-only dependencies. Do not switch the app's default database, or claim end-to-end support, until every active runtime repository uses the chosen SurrealDB source of truth and migration/restart/restore/API acceptance gates pass.

**Repository gate:** the previously reported merge-conflict state is no longer present. Preserve the existing local edits in `phoenix-agent`, API session ownership coverage, and the SurrealDB storage/schema files while continuing integration.

## Current implementation status (2026-10-23)

- Added an explicit `phoenix memory surreal` CLI path for connection status, scoped active-memory listing, explicit writes with the deterministic local embedder, hybrid recall, graph expansion, and owner-filtered forgetting. It is intentionally separate from the legacy SQLite commands until domain parity exists.
- Added the `phoenix_storage::MemoryRepository` contract and retained `Store` as its SQLite reference implementation. `MemoryService` now consumes the contract. The advanced and cognitive memory route modules create a request-local service view using the authenticated user ID (or the local single-operator owner); routes that still call legacy `AppState.store` methods remain SQLite-bound. The SurrealDB adapter implements owner-scoped canonical record write/read/list/update/delete, keyed lookup, access reinforcement, embedding projection, relation writes/reads, lexical search, beliefs and experiences (including evidence/revision/retirement workflows), all five cognitive tier writes and reads, pending proposal staging/review, expiry transitions and physical pruning, owner-scoped health and age/capture profiles, and native recall. Physical expiry pruning delegates each canonical delete to SurrealDB-backed `forget`, which also removes vector and graph projections under the same owner boundary. SurrealDB maintains full-text indexes transactionally with canonical rows, so health reports those index consistency counts as zero while separately counting live and all vectors. Remaining unsupported operations fail closed with an explicit backend-unavailable error. The API/server cutover remains gated until the remaining memory contract and non-memory repositories reach parity.
- SurrealDB's BM25/KNN/RRF retrieval is now called through the Phoenix `HybridRetriever` capability for equal lexical/vector weights. Phoenix continues to apply its signal score, filters, reranker, journal and reinforcement steps. The fixed vector index dimension is 384; embeddings with a different dimension are not attached to this index. Forgetting removes the canonical record and derived rows in a transaction. Datetime fields use SurrealDB's typed datetime value. Consolidation proposals, conflicts, and approvals use typed Surreal tables with owner-scoped access, preserved call/argument/decision context, and legacy approval ID fallback when older SQLite schemas have no tool-call ID. SQLite migration explicitly maps consolidation proposals, conflicts, canonical memory records, all five Phoenix cognitive memory tiers, typed preferences/summaries/beliefs/experiences/lifecycle policies, retrieval and consolidation journals, core thread/run/message record links, Phoenix baseline goal/run/task/workforce/approval payloads, and task/swarm join tables as native Surreal relations. Tables without a domain mapping are retained in a reversible typed `legacy_row` archive, with per-table counts in the migration report; archival preserves data but does not provide runtime behavior parity. Full-text virtual tables and their FTS5 shadow tables are discovered and omitted for rebuild. Optional timestamps use source creation/start times when required by the target schema; integer cancellation flags are strictly validated. `phoenix serve` still requires SQLite for run, identity, task, workforce, approval, and operational repositories; conversation rows can now be routed through the injected backend-neutral contract.
- The current SurrealDB `search::rrf` API takes result lists, limit, and the RRF constant; it has no per-list weights ([official reference](https://surrealdb.com/docs/reference/query-language/functions/database-functions/search)). Phoenix now uses native fusion when lexical and vector weights match and fails explicitly for unsupported weighted combinations, avoiding a silent change in ranking. If weighted fusion is needed, the bounded gap is to fetch each candidate list natively from SurrealDB and apply only the weighted rank formula in Rust.
- API extras can inject one `MemoryRepository` shared by the API memory routes and `AgentRunner`. API agent turns now scope that injected repository to the authenticated principal before executing, matching the existing owner rule used by memory routes. The SurrealDB API integration fixture now proves browser-facing HTTP record creation, native graph relation create/read, hybrid recall, run detail, event-list and terminal SSE replay all use the injected SurrealDB repositories, with canonical memory/thread/run records absent from SQLite. These are in-process integration tests, not a browser acceptance run. The server still passes no SurrealDB repository because other memory route families and application repositories remain incomplete; the default frontend and `phoenix serve` still use SQLite.
- The existing lightweight Memory page uses `/api/memory`, separate from the typed `/api/memory/records` API. Its create/search/delete handlers now use the injected memory service with the authenticated owner's SurrealDB scope, while the SQLite compatibility path retains its resource-owner filter. The page sends the API's `q` search parameter and unwraps the established ranked-hit response shape. The API integration fixture verifies create/search/delete against SurrealDB and confirms the memory rows do not land in SQLite; the SQLite API unit test also passes for the compatibility path. A full browser acceptance run is still pending.
- The `/api/experience` and `/api/world` surfaces now use the same owner-scoped `MemoryRepository` as canonical memory. All-scope experience and belief listing are supported by both the SQLite compatibility adapter and SurrealDB's native owner-filtered queries. The SurrealDB API integration test verifies experience create/list/outcome, world-belief listing, cross-owner isolation, and absence of SQLite writes. The broader cognitive-memory, learning-belief, and legacy memory route families still have SQLite-bound operations; this does not unblock the `phoenix serve` SurrealDB gate.
- The `/api/memory` cognitive routes now use the injected owner-scoped repository for episodic, semantic, procedural, prospective, and working records, including tier deletion and consolidation journaling. Consolidation copies eligible episodes into semantic records through the domain contract. The API integration test verifies tier creation, consolidation, listing, deletion, and working-memory flow against SurrealDB, with no corresponding SQLite records. This route coverage does not port the remaining non-memory Store domains.
- SQLite migration now maps `users`, `sessions`, and `personal_access_tokens` to typed SurrealDB identity tables. Session and PAT owners become native user record links with delete cascades, and token hashes remain the only persisted token material. The focused migration fixture verifies user hashes, token hashes, scopes, and both owner links. This advances data migration coverage; `AuthService` still consumes the SQLite `Store`, so authentication runtime parity and the server cutover remain incomplete.
- SQLite migration also maps `automations`, `automation_runs`, and `automation_receipts` to typed SurrealDB tables. Scheduler enable/silent flags become booleans, job-history and receipt rows link to their job, run timestamps retain datetime types, and the occurrence uniqueness constraint is enforced by SurrealDB. Runtime scheduler repositories are still SQLite-backed; this is migration/schema parity only.
- `cargo test -p phoenix-storage-surrealdb --test migration -j 1` passes all 17 migration tests after adding typed identity and automation coverage. The complete-schema accounting fixture confirms every source table is still accounted for; the separate archive count remains for tables that do not yet have a native domain mapping.
- The automation decision service now depends on the backend-neutral `AutomationRepository`; SQLite `Store` implements it for compatibility, and `SurrealAutomationRepository` implements job CRUD, owner filtering, run history, atomic due claims, unique idempotent receipts, and receipt completion using the native tables and transaction API. Snapshot write conflicts retry up to three times, so concurrent schedulers resolve to one claim. The CLI exposes a builder accepting an injected scheduler repository, while the current server still selects SQLite because agent execution and other runtime domains require `Store`. The Surreal scheduler integration test passes concurrent claim, receipt retry, run update, and cascade behavior; all 59 existing `phoenix-automations` service tests pass against SQLite, and `cargo check -p phoenix-cli` succeeds.
- Identity now has a backend-neutral `IdentityRepository` used by `AuthService` and account-management HTTP routes. SQLite remains the default implementation; `SurrealIdentityRepository` covers account lookup/admin updates, sessions, PATs, signing-key KV, and legacy ownership claiming. Its local SurrealDB round-trip test passes for normalized email lookup, session and PAT revocation, and durable signing-key storage. The CLI has not wired this adapter into the Surreal runtime because ownership enforcement and numerous active application repositories still depend directly on SQLite; the server remains gated.
- Resource ownership now has an `OwnershipRepository` contract injected into API middleware. The SQLite adapter preserves the existing storage path, while the Surreal identity adapter can resolve, assign, claim, count and list owners over native Surreal records. The middleware fails closed with HTTP 500 if ownership storage cannot decide, replacing a prior fail-open path. Two in-memory SurrealDB identity/ownership integration tests pass, including foreign-owner denial and missing-record behavior. CLI startup still selects SQLite and remains gated until the agent runtime and the remaining operational repositories are ported.
- The API identity regression suite now passes all 17 tests. It exposed that the viewer/PAT execution test targeted the GET-only run-list path; the test now targets the actual streaming-run endpoint, which now enforces `threads:execute` before starting an agent turn. The targeted permission regression passes and the full identity suite passes 17/17.
- Surreal identity record decoding now rejects malformed account/session/token IDs as storage errors instead of silently substituting default IDs. `cargo check -p phoenix-storage-surrealdb -j 1` and the two embedded identity/ownership tests pass after this change.
- Context-window archives now have a `ContextWindowRepository` contract, SQLite compatibility adapter, and SurrealDB adapter with typed thread links, atomic window-plus-message writes, native FULLTEXT/BM25 search and transactional pruning. The same injected repository seam reaches the agent's context tools, compaction archive path and HTTP archive routes. The SQLite importer maps both archive tables into these native tables and converts the `truncated` flag correctly. An embedded-engine test exercises write/read, search, pagination/count and pruning. Full runtime selection is still gated by the agent runner's remaining non-archive SQLite calls and other operational repositories.
- The default engine is SQLite until all application repositories are ported. When `database.engine = surreal` is selected, the server and SQLite-backed CLI commands fail closed instead of silently writing SQLite; `phoenix memory surreal ...` is the explicit supported CLI surface.
- `cargo test -p phoenix-storage-surrealdb --test memory -j 1` passes all 18 tests, including duplicate-pruning cleanup and owner-scoped failed-run counts. The suite covers cognitive tiers, beliefs/experiences, proposal review, expiry, health, native vectors, shared `MemoryService`, typed preferences/summaries, local embeddings, BM25/KNN/RRF recall, graph relations, and all-scope retrieval. The expanded `cargo test -p phoenix-api --test surreal_conversations -j 1` passes, as does `cargo test -p phoenix-storage-surrealdb --test core -j 1` with all 14 core tests. Relevant Rust files pass rustfmt checks. The API request-time owner binding is implemented, but the server still refuses `database.engine = surreal` because the other application repositories are incomplete; browser acceptance, full SQLite domain parity and production cutover remain unverified.
- Backup manifest verification requires the expected SurrealDB export filename, a valid single digest and byte count, and an exact byte-size match before import. The persistent SurrealKV export/restore integration test passes. Production crash recovery and backup compatibility across every supported SurrealDB version still require deployment-level validation.
- SQLite migration inventories every non-internal table. Explicit domain mappings use Phoenix's typed SurrealDB schema; unhandled tables are preserved in a typed, reversible `legacy_row` archive; derived full-text indexes are skipped for rebuilding. The archive prevents data loss but does not make those tables available through Phoenix domain operations.
- Phoenix database settings now resolve through one SurrealDB config builder, which rejects simultaneous local-path and server-endpoint settings and keeps the default SurrealKV path separate from the SQLite filename. The embedded engine now creates the local path's parent directory for every caller.
- The existing SurrealDB transactional core now exposes owner-bound thread read, transcript list, message append, and cascade-delete operations. Appending verifies thread ownership and writes the message in one SurrealDB transaction. A real in-memory-engine test confirms another owner cannot read, append to, delete the thread, or list its messages, while the owner can, and native cascade still removes the transcript. These methods use SurrealDB's own record, transaction, and relation features; they add no custom storage mechanism. Trusted migration/operator methods remain available, so runtime repositories must choose the owner-bound variants.
- Added `phoenix_storage::ConversationRepository`, with the existing SQLite `Store` as its compatibility implementation and `SurrealConversationRepository` as its SurrealDB implementation. The API thread create/list/transcript routes and `AgentRunner` thread/transcript operations can now share an injected, owner-scoped repository; the frontend continues using the existing HTTP shape. An end-to-end API test proves create/list/transcript use SurrealDB and that the created thread is absent from the SQLite store. `phoenix serve` still refuses the Surreal engine, so the production process does not yet inject these repositories; run, approval, identity, scheduler, tool/audit, and other operational storage are still SQLite-bound.
- Added run creation and ordinary journal append to `phoenix_storage::RunRepository`. The SQLite adapter preserves transactional creation/append while enforcing scoped thread/parent/run access. SurrealDB uses native transactions to validate owner-bound links, atomically create a run with its initial `run.created` event, and allocate subsequent immutable event sequence numbers from the database. Core tests verify rejection for foreign-owner thread access and initial journal creation. The Surreal API fixture creates and transitions the run through repository methods, appends a deliberately stale-cursor event, then verifies database-assigned ordering through event replay and terminal SSE. This is a repository seam and tested vertical slice; `AgentRunner` run lifecycle is not yet fully routed through it.
- The SQLite implementation's `scoped_to` view now enforces Phoenix's existing resource-owner records for thread reads, lists, deletes, transcript reads, and writes, and assigns ownership when a scoped view creates a thread. A SQLite integration test checks cross-owner access is hidden and denied. This keeps the repository contract meaningful on both backends while legacy unclaimed threads retain the existing compatibility behavior.
- The SurrealDB core now has an append-only run-event method that verifies the run owner, allocates the next per-run sequence, and persists the event with `CREATE` in one native transaction. A unique `(run_id, seq)` database index fences duplicate positions. The embedded-engine test verifies sequential allocation, cursor replay, changefeed replay, and that concurrent writers cannot both claim one sequence. This is a storage primitive for the next run-repository integration stage; the Phoenix run lifecycle still uses SQLite.
- SurrealDB run lookup and event replay now also have owner-bound variants. The replay query checks event ownership and verifies the parent run owner inside the same query, while the run lookup filters by both its Phoenix ID and owner. Embedded-engine coverage confirms foreign owners see neither the run nor its event journal. API/SSE and agent run lifecycle wiring remains pending.
- The SurrealDB core can now perform an owner-bound run-state transition transaction: it reads the current state, applies Phoenix's `RunState` transition table, updates terminal timestamps/error state, allocates a journal sequence, and creates the state-change event before commit. Invalid transitions and foreign owners fail without changing either projection. The embedded-engine test verifies both denials and a complete created → planning → ready → running → completed path with all four ordered events. This is still a core primitive; `AgentRunner` and API run/SSE routes have not switched from SQLite.
- Added the shared `phoenix_storage::RunRepository` contract, with SQLite and SurrealDB implementations for owner-scoped run status, transition, event replay, and latest event cursor. The API run detail, event-list, and SSE cursor/replay routes can use an injected repository while preserving the existing response shape; the API integration fixture exercises SurrealDB and confirms the run is not in SQLite. The production server still injects no Surreal run repository, and `AgentRunner` still creates and transitions runs through SQLite, so this is a verified adapter seam rather than a production cutover.
- Run repository coverage has since expanded to include cancellation requests, agent assignment, final output, and failure classification. `AgentRunner` routes its ordinary run lifecycle, events, usage observations, and tool side-effect ledger through injected `RunRepository`, `UsageRepository`, and `ToolLedgerRepository` contracts; the API exposes an owner-filtered tool ledger. SurrealDB tests pass for run lifecycle/output/cancellation, transactional provider-usage aggregates, recoverable owner-scoped tool invocation intents, and an end-to-end claimed-task execution using Surreal task/run/ledger repositories. The task API fixture also passes goal planning/projection, dependency and event reads, queue listing, state changes, cancellation, and SQLite non-write assertions.
- Agent polling, routing ancestry checks, transfer-context transcript reads, and interrupted-run transcript reconstruction now use the injected run and conversation repositories. `cargo check -p phoenix-agent -p phoenix-api -j 1` passes after this wiring. Some APIs and agent maintenance paths still call `Store` directly, so this does not yet enable the Surreal server.
- The API's model-assisted goal-plan generation now reads its goal and existing tasks from the injected scoped `TaskRepository`, creates its planner transcript through the injected scoped `ConversationRepository`, and applies the returned plan through the same task repository. The existing focused Surreal goal/task route integration test passes after this change, and `cargo check -p phoenix-api -j 1` passes. This removes SQLite from that planning request when both adapters are injected; other task/goal routes and operational writes remain under active porting.
- Child-run activity is now part of `RunRepository`; its Surreal adapter reads owner-scoped direct children and their latest native `agent.progress` journal event, while the SQLite scoped adapter filters the child list to the caller's owned or legacy rows. The `/api/runs/{id}/children` handler uses the injected scoped repository and keeps the established response shape. `cargo test -p phoenix-storage-surrealdb --test run_repository -j 1` passes with child progress and cross-owner denial coverage, and `cargo check -p phoenix-api -j 1` passes.
- Verification run on 2026-10-23: combined `cargo check -p phoenix-api -p phoenix-cli -p phoenix-agent -p phoenix-orchestrator -p phoenix-storage-surrealdb -j 1` passed; the focused injected-Surreal task API test passed; `cargo test -p phoenix-storage-surrealdb --test run_repository --test tool_ledger --test usage_repository --test task_repository -j 1` passed (9 tests); and `cargo test -p phoenix-orchestrator --test surreal_agent_executor -j 1` passed. `git diff --check` passed. These tests validate adapter slices, not the full server or browser flow.
- Runtime cutover is still blocked: `phoenix serve` rejects `database.engine = surreal`; startup recovery, automations, usage sink construction, tooling, memory maintenance, identity, and several operational paths still depend on SQLite `Store`. The API also retains direct Store reads for child-run activity and some goal/task views. Run and transcript lookups in `AgentRunner` now use injected repositories, but its approval, audit, bot-profile, and board-message workflows still have SQLite dependencies. Continue porting and injecting the remaining active repositories before removing the guard. Do not describe this as production-ready or a completed database conversion yet.

### Runtime and migration scope inventory

Parsing the repository's SQLite migrations finds 175 non-internal table declarations. The SurrealDB importer explicitly maps 28 application tables, including all five cognitive memory tiers, both memory journals, and typed preference, summary, belief, experience, and lifecycle records. It archives the other 147 declared tables without Phoenix domain mappings; this count includes compatibility and surface-specific tables and is a scope inventory, not a claim that every table is active in the current runtime. The feature families that need audited mapping and behavior parity include identity/auth (`users`, tokens, credentials), sessions and context archives, teams/groups/companies/projects, workflows and schedules, task routing and event history, tool/audit/usage/side-effect records, notifications and delivery, skills/capability graphs, memory lifecycle/recall history, and evolution/harness/repair/war-room operations. A full-schema fixture verifies every SQLite table is represented in the migration report and that mapped-plus-archived row counts match the source. Before cutover, compare the live migrated SQLite schema and repository call paths against this inventory, explicitly map active tables, and explicitly retire or preserve deprecated compatibility tables.

Runtime cutover order is: (1) define repository contracts around Phoenix domain operations, (2) connect memory policy/retrieval and its existing HTTP/frontend contract, (3) move transcript/run/task/workforce transactions and events, (4) port identity/authorization and operational records, (5) move schedules/workers/other active surfaces, (6) run full data migration with row counts and relationship validation, and (7) enable the SurrealDB default only after process-restart, backup/restore, auth-isolation, and frontend/API acceptance gates pass. Each stage keeps SurrealDB's native transactions, record links, indexes, and graph features as the implementation; Rust code is limited to Phoenix policy and adapters.

### User-directed full-conversion constraint (2026-10-23)

The implementation priority is **SurrealDB first for every SQLite-backed Phoenix
domain**. A row copied into SurrealDB is only a typed migration mapping; it does not
count as a working feature until the corresponding Rust repository, API/worker/CLI
callers, owner checks, and frontend behavior use SurrealDB with equivalent semantics.
`legacy_row` is a byte-preserving recovery archive, not an active backend.

Do not build a second general-purpose database in Rust. Add a small Rust-owned store
only for a demonstrated capability gap after checking the pinned SurrealDB version
and its local/free embedded features. Appropriate examples are app-managed blob bytes
or Phoenix-specific provenance and memory policy; SurrealDB remains the canonical
record store and owns transactions, indexes, graph edges, change history and search
where those features exist. Each exception must name the missing operation, scope its
data, and specify migration, backup, recovery, and consistency rules.

The 175-table inventory is a discovery baseline, not a promise that all tables are
current. Before cutover, classify every real-install table as: typed active domain,
derived/rebuildable, retired with evidence, or archive-only with a recovery owner.
Then verify counts and relationships. Binary artifacts, checkpoints, project source,
configuration, OS secrets, and bounded operational logs retain their appropriate
filesystem/config/OS role; SurrealDB stores their metadata and references. These
non-SQLite stores are not missing database features and should not be reimplemented.

**Immediate next stage:** port and inject the agent runner's run lifecycle, then the
remaining task/workforce transactions, because those are still on hot production
paths and block removing the explicit SurrealDB runtime gate. Continue through the
remaining active repository families before enabling the selected engine in `serve`.

On inspection of the current runtime, run-only injection would still leave most of
the live turn path in SQLite. Treat the cutover as a shared runtime storage bundle,
then move coherent domain contracts through all their callers. The first runtime
bundle must cover conversations/context, agent memory, run journal, task claims and
verification, approvals, ownership/identity, automation scheduler, tool side-effect
ledger, audit, and usage. The bundle is constructed once in `serve`; API handlers,
AgentRunner, `TaskScheduler`, automation workers and maintenance workers receive
cloned repository handles from it. Embedded SurrealKV is opened once by the service
process. CLI database commands must use the running local API or an authenticated
loopback endpoint and must not independently open that embedded path.

Task/workforce parity specifically includes dependency-ready selection, priority and
capacity, expired lease recovery, worker fencing, lease renewal, attempt/retry budget,
kill switch, cancellation, event sequence allocation, assigned bot/specialization,
swarm budget, run linkage, verification parking, evidence persistence, completion,
failure and restart recovery. SurrealQL transactions and unique indexes should own
these invariants; Rust only coordinates domain policy and bounded retries.

**Updated user direction:** current SQLite contents are dummy/test data, so do not
spend the implementation effort on legacy data migration, row archival, or rollback
compatibility. Prioritize an accurate new-install workflow that any user can start
locally with SurrealDB. Keep tests focused on repositories/runtime behavior, but do
not make migration completeness a release gate for this target. Retain a minimal
optional importer only if it helps development; remove it from the critical path.
The production gate still stays until every runtime path uses SurrealDB: `serve`
currently opens `phoenix_storage::Store`, and agent execution, automations, tools,
memory maintenance and scheduler workers still require that SQLite Store. No
database-engine toggle may silently leave those paths on SQLite.

### Verified state in this work session

- The SurrealDB context archive repository is wired into the existing agent/API
  injection seams; its native full-text search and prune operations work against the
  embedded engine.
- The SQLite `context_windows` and `context_window_messages` fixture mapping now
  preserves datetime/link/boolean types. `cargo test -p phoenix-storage-surrealdb
  --test migration -j 1` passes 18 tests.
- `cargo check -p phoenix-agent -p phoenix-api -p phoenix-cli
  -p phoenix-storage-surrealdb -j 1` completes successfully. `git diff --check`
  reports no whitespace errors.
- Production remains SQLite-only. `phoenix-cli/src/serve.rs` fails fast for the
  Surreal setting; this is safer than creating a hidden second SQLite store while
  the agent and worker graph still needs `Store`.
- Added `phoenix_storage::TaskRepository` as the typed scheduler contract with the
  SQLite adapter as the behavior reference. SurrealDB defines an append-only
  `task_event` table, and `SurrealCoreStore::append_task_event_next` allocates the
  per-task sequence and verifies task ownership in one transaction. The embedded
  core fixture verifies ordered sequence numbers and rejects a foreign owner.
  `TaskRepository` now also exposes owner-scoped task reads for the event journal,
  dependencies, completed prerequisite results, assignment/dispatch policy, swarm
  budget, workflow graph rows, dependency edges, and persisted route rows. The
  Surreal adapter implements all of them over native task, relation, and route
  records; the embedded read-model test verifies ordering, scoping, route
  persistence, prerequisite results, assigned-bot fail-closed blockers, and
  cross-owner isolation. Task claim selection, lease fencing/recovery, retries,
  cancellation, verification, worker injection and `TaskScheduler` route through
  this contract.
- Added `SurrealCoreStore::claim_next_unassigned_task`: one transaction checks
  active task capacity and goal state, traverses task dependency edges, promotes
  unblocked pending tasks to ready with a journal event, then writes the live lease
  and `task.claimed` event atomically. Its embedded tests verify capacity and that
  unresolved dependencies remain blocked. Conditional routes and bot/swarm dispatch
  remain unsupported and fail closed.
- Added owner-scoped SurrealDB lease renewal and failed-attempt transitions. Renewal
  requires a live unexpired lease, matching owner/worker, running state, and no
  cancellation. Failure is worker-fenced, applies the persisted attempt budget,
  releases the lease and appends `task.attempt_failed` atomically. Embedded test
  evidence covers successful renewal, stale-worker denial, retry then terminal
  failure, and lease release. Owner-scoped verification parking, evidence-backed
  completion, and operator cancellation are now implemented transactionally and
  tested against the embedded engine. Expired lease recovery is now owner-scoped and
  transactional: cancellation takes precedence, otherwise persisted attempts choose
  retry versus terminal failure, with the lease cleared and recovery event appended.
  An embedded fixture verifies all three outcomes and idempotent repeat recovery.
- `SurrealTaskRepository` implements the backend-neutral goal/task contract for
  owner-scoped goal create/read/list/state transitions, task listing, atomic plan
  application, claim, renew/recover, fail, cancel, worker completion, and a distinct
  operator-review resolution path. Plan application writes native dependency
  relations and typed conditional-route rows. Embedded tests verify insert -> claim
  -> renew -> park -> approve -> read, cross-owner denial, plan graph traversal,
  dependency dispatch order, route persistence, and cycle rejection without partial
  task writes. An HTTP integration fixture verifies goal create, plan apply, and task
  listing all go through the injected Surreal repository while SQLite has no goal
  rows. Conditional route *evaluation* and assigned bot/swarm selection remain
  unsupported by the worker claim path.
- `TaskScheduler` now accepts an injected `TaskRepository` and routes task claims,
  heartbeats, attempt failures, completions, cancellation polling/finalization, and
  verification parking through it. The SQLite constructor remains as a compatibility
  adapter; swarm settlement still uses the optional SQLite store. `AgentTaskExecutor`
  accepts the same owner-scoped repository for assignment/dispatch checks, swarm
  budget lookup, and prerequisite context, while bot profile lookup and reviewer
  thread creation still use SQLite. `serve` builds the repository once and passes it
  to the scheduler, executor, and API extras. `TaskRepository::update_task_state`
  now validates the bounded operator transition table, dependency readiness, and
  journals `task.state_changed` on both backends. Verification:
  `cargo test -p phoenix-storage-surrealdb --test task_repository -j 1` passes 6
  tests; `cargo test -p phoenix-orchestrator --lib task_ -j 1` passes 11 tests;
  `cargo test -p phoenix-orchestrator --test surreal_task_scheduler -j 1` passes 1
  test. The worker acceptance test claims a pending task, runs a verified executor,
  persists completion in embedded SurrealDB, and exits cleanly with no SQLite store.
  The server does not yet select the Surreal repository at runtime.
- Task-run linkage is now part of `TaskRepository`. `link_task_run_claim` verifies
  the live task lease and run ownership before writing a native `task_run` relation
  and a `task.run_linked` event in one transaction; `list_task_run_ids` reads the
  relation back. The owner-scoped `task_run` schema stores owner, attempt, and
  timestamps with unique-edge and lookup indexes. The embedded test proves a run can
  only be linked while its task lease is live and that foreign owners are refused.
- Extended `RunRepository` with `set_run_agent`, `complete_run_with_output`, and
  `request_run_cancellation`, backed by transactional Surreal core methods that
  append the matching state/journal events. The new embedded
  `cargo test -p phoenix-storage-surrealdb --test run_repository -j 1` test covers
  agent attribution, ready/running transitions, completion output and end time,
  direct lifecycle events, parked cancellation, idempotent repeat cancellation, and
  cross-owner denial; 1/1 passes.
- `AgentRunner` now accepts injected `TaskRepository` and `RunRepository` handles.
  Its main turn lifecycle creates runs, attributes bot identity, appends directive,
  budget, tool, compaction, archive, routing, and turn-diff events, handles
  cancellation, completes or fails runs, inserts the user message through the
  conversation repository, and reads retry context through run/task repositories when
  supplied. The approved-call resume path also reads its transcript and transitions
  its run through the injected repositories. `RunRepository::classify_run_failure`
  now records the coarse Phoenix failure class (and keeps the SQLite failure-kind
  projection in step), so failed agent runs are visible to SurrealDB's failure health
  queries. Remaining `Store` paths in the runner are approvals, tool ledger/usage/
  audit writes, bot profile lookup, board messages, reviewer threads, and interrupted
  run recovery; `serve` therefore still constructs SQLite repositories and keeps the
  fail-fast gate.
- Added an end-to-end repository-backed executor acceptance test:
  `cargo test -p phoenix-orchestrator --test surreal_agent_executor -j 1` passes 1/1.
  It claims a task with `SurrealTaskRepository`, runs the real `AgentRunner` with a
  scripted `ChatProvider` and injected task/run/conversation/context repositories,
  then asserts the completed run, output, task-run link, and user/assistant transcript
  are persisted in embedded SurrealDB while SQLite holds no goal, task, run, thread,
  or message rows. The test still constructs a temporary SQLite store because the
  runner's remaining operational seams have not moved; it proves the tested execution
  slice, not a complete `serve` cutover.
- API repository injection now covers goal create/list/get/state update, task listing
  by goal, atomic plan apply, standalone task create, the owner-scoped task queue
  filtered by lifecycle state, persisted plan analysis and projection, task
  dependencies, task events, cancellation, operator task-state transitions, and
  operator review. The API integration test exercises plan analysis, projection,
  dependency/event reads, the pending queue, a PATCH to `ready`, cancellation
  journaling, and confirms goals/tasks are absent from SQLite. Goal plan generation
  remains SQLite-bound. Runtime composition constructs the repository from SQLite, so
  these paths are repository-shaped but not yet backed by SurrealDB in `serve`.
- `phoenix serve` still fails fast for `database.engine = surreal`: authentication,
  usage, tools, operational routes, and core agent execution remain Store-bound.
  This work makes the tested task and goal paths portable but does not claim the
  complete frontend or production runtime has cut over to SurrealDB.

### Standalone CLI slice

The explicit development/operations commands are:

```text
phoenix memory surreal status
phoenix memory surreal write "I prefer concise explanations" --owner local-user --scope workspace --memory-type preference
phoenix memory surreal list --owner local-user --scope workspace
phoenix memory surreal recall "preferred explanation style" --owner local-user --scope workspace
phoenix memory surreal graph <record-id> --owner local-user --scope workspace
phoenix memory surreal forget <record-id> --owner local-user
```

These commands use the configured SurrealDB path/endpoint and create a persistent local SurrealKV store when a path is configured. They do not switch the authenticated HTTP API, frontend, agent runtime, or SQLite-backed advanced memory workflows to SurrealDB. Do not open the same embedded datastore from the CLI while the Phoenix service owns it.

## Existing Phoenix baseline

### Present in Rust today

- `crates/plugins/memory/phoenix-memory` already provides `MemoryService`, 24 typed memory categories, secret scrubbing, consent/scope/retention policy, typed writes, keyed updates and deduplication, a local embedder, hybrid retrieval, context budgeting, consolidation/proposals/conflicts, temporal relation helpers, decay, backup, health, and benchmarks.
- `crates/platform/storage/phoenix-storage-surrealdb` already has the pinned SurrealDB 3.3.4 SDK, SurrealKV and in-memory engines, schema drafts, `SurrealMemoryStore` methods for records/vectors/recall/traces/relations, core record sketches, SQLite import helpers, and logical export/restore helpers.
- The frontend already has Memory UI/API clients over Phoenix's HTTP routes.

### Gaps to close before calling the SurrealDB memory path integrated

- `phoenix-memory::MemoryService` now depends on the backend-neutral `phoenix_storage::MemoryRepository` contract, and `phoenix_storage::Store` implements it as the SQLite compatibility backend. The API binds each memory request to a principal-specific repository view, and API extras can inject the same repository into memory routes and `AgentRunner`. `SurrealMemoryStore` implements owner-bound canonical CRUD, keyed lookup, graph relations, preferences, summaries, conflict/consolidation review operations, belief/experience workflows, all five cognitive tier write/read workflows, pending proposal review, expiry transitions and pruning, duplicate cleanup, health and age/capture profiles, scoped vector listing, derived embedding storage, native recall through the shared `HybridRetriever`, and owner-scoped failed-run counts. Duplicate cleanup queries canonical hashes in SurrealDB, applies the existing deterministic winner rule in the adapter, and uses the owner-bound forget transaction to clean vector and graph projections. Failed-run counts use SurrealDB's native run records and the persisted `failure_class` field. In-memory fixtures exercise these workflows and owner isolation. Writing new run failure classifications through `AgentRunner` remains part of the run lifecycle port, as do several maintenance operations. The lightweight `/api/memory` route also uses the injected repository; advanced memory route parity and server-level injection remain incomplete.
- Existing SQLite memory semantics are broader than the implemented SurrealDB repository subset. A one-off `MemoryRecord` mapping cannot silently omit proposal review, consent/sensitivity, conflict handling, invalidation, summaries, consolidation, retention policies, health reporting, and typed cognitive records.
- The SurrealDB schema fixes vector dimension at 384. Embedding configuration and index declarations need an explicit dimension/model migration strategy; a changed vector dimension cannot be inserted into the existing index without a planned rebuild.
- The SurrealDB recall query, RRF output, vector-to-record join, result provenance, graph owner boundaries, expiration count, trace candidate semantics, and memory-to-domain mapping need broader fixtures and measured query plans.
- The SQLite importer now preserves rows from every inventoried table, but only 28 tables have Phoenix domain mappings. Opaque archive rows are not accessible through the active app workflows, so this is not a complete production migration/cutover process.
- API auth/ownership, CLI startup/doctor/backup, scheduler/worker processes, frontend contracts, and restore behavior still need a single-process embedded database design. A second process must not open the same SurrealKV directory.

## Boundaries and non-goals

1. **SurrealDB is authoritative** after a repository's explicit cutover; SQLite remains a read-only migration/rollback snapshot until the project exits its rollback window. No routine dual writes.
2. **Rust memory layer owns meaning and policy.** SurrealDB owns durable records, schema enforcement, transactions, indexing, graph traversal, and database-level query execution. Phoenix owns memory typing, provenance trust, consent, conflict decisions, retention policy, context selection, and model orchestration.
3. **Derived data is rebuildable.** Vector rows/indexes, text indexes, cached contexts, and retrieval projections are derived from canonical records. Keep source text/metadata sufficient to rebuild them.
4. **The database never replaces the transcript.** Full messages/context archive remain source evidence; memory is a typed, queryable projection that cites them.
5. **No mandatory external model/API.** The local profile must still write/read, do lexical retrieval, traverse relationships, and explain unavailable semantic/model features without network access. Local embedding/model adapters are opt-in and versioned.
6. **Browser never connects directly to SurrealDB.** Continue the Phoenix authenticated HTTP/SSE boundary; never send root or storage credentials to the frontend.
7. This is not a product-level Agent Memory server integration, a new hosted database service, or a blanket rewrite of every memory rule.

## Data and consistency design

### Canonical memory record

Each record must preserve these concepts (field names can follow the final typed schema):

| Concern | Required data / rule |
|---|---|
| Stable identity | Phoenix UUID `record_id`, SurrealDB `RecordId`, idempotency key where a caller may retry |
| Isolation | `owner_id`, `scope`/workspace, optional project/agent; every lookup, search, graph traversal, trace and cache applies the same authorized scope |
| Meaning | memory type, kind, key, content, summary, tags, state, sensitivity, confidence, importance/salience/uncertainty |
| Time | `created_at`, `updated_at`, `observed_at`/known time, `valid_from`, `valid_to`, `expires_at`, last accessed/reinforced |
| Evidence | source kind and stable source ID, session/turn/document, quote span, trust/authority, derived-from IDs and extractor/version |
| Change | current/superseded/refuted/expired/dormant/proposed/forgotten lifecycle; supersession points to replacement; conflicts retain both sources |
| Derived search | content hash, embedding status, model ID/revision, vector dimension, separate vector row and rebuild marker |

Use typed record IDs and SDK-bound values, not interpolated IDs or search terms. Use uniqueness constraints/indexes that match the existing dedup/keyed-slot semantics. Schema evolution is forward-only, versioned and idempotent; do not silently delete/change fields while old installations exist.

### Graph rules

Use native relation records for `supports`, `contradicts`, `supersedes`, `derived_from`, `mentions`, `part_of`, and domain-specific links. Every user-visible relation needs owner/scope, valid-time bounds, source/provenance and confidence when those concepts apply. Apply owner filtering at both ends of traversals, limit depth to 1–2 initially, and cap fan-out. Relationship relevance must never be treated as truth confidence. A graph walk is an evidence expansion, not an instruction execution mechanism.

### Search rules

- **Structured:** exact key/value lookup for profile facts, preferences, instructions and explicit memory keys. Cheapest, deterministic, no embedder/model.
- **Lexical:** SurrealDB full-text/BM25 for names, identifiers, exact phrases and model/version strings.
- **Vector:** local embedder generates a query vector and searches only rows with compatible model/revision/dimension. Exact vector search is the correctness baseline; HNSW is the default ANN candidate after index-use/recall benchmark. DISKANN is a later scale option only when the exact pinned Rust build supports it and local corpus size justifies it.
- **Hybrid:** independent scoped BM25 and vector candidate lists fused by RRF in the query engine when its result shape is proven. Keep per-signal ranks and evidence available for diagnostics.
- **Graph hybrid:** expand bounded related entities/documents from the best seeds and rerank with graph evidence in Rust or a tested SurrealQL query. Do not claim the separate Agent Memory product's private graph reranker is part of SurrealDB's database API.
- **Fallback:** unavailable embedder/index/query returns explicit lexical-only or unavailable status; it must not look like an empty successful search.
- Apply hard filters first: authenticated owner, workspace, active state, time validity, sensitivity/consent. Only then apply soft ranking (lexical/vector/graph/source trust/recency/importance/access reinforcement). Never combine relevance score with epistemic confidence as if they were interchangeable.

## Rust modules to build (only genuine gaps)

| Module / boundary | Responsibility | Do not move into it |
|---|---|---|
| `phoenix-memory` repository traits and domain service | Define memory operations in Phoenix terms: write, get, list, query, link, supersede, forget, propose/approve, health. Keep existing `MemoryService` public semantics. | Arbitrary `execute_sql` abstraction; backend-specific SurrealQL in API handlers |
| `phoenix-storage-surrealdb` memory repository | Typed mapping, bound SurrealQL, schema migration, transactions, DB-owned indexes, graph traversal, changefeed/live subscription, export/restore. | Model policy or model-generated truth decisions |
| Rust ingestion/reconciliation workflow | Source capture, deterministic extraction, optional model JSON validation, policy-based reconciliation, proposal/conflict handling, provenance spans. | A second source of truth or unbounded autonomous extraction |
| Embedding/outbox worker | Durable idempotent jobs for embedding/reindexing and bounded retries; model/version/dimension metadata; stale-vector cleanup. | Making embeddings required for writes or relying solely on async DB events |
| Retrieval planner and explainer | Select exact/BM25/vector/hybrid/graph mode, bound candidates, merge/rerank, retain per-signal evidence and honest fallback reason. | Hiding owner filters or letting the model invent retrieved IDs |
| Context assembler | Select evidence under token/byte budget, prioritize source trust/current validity and avoid prompt injection; mark retrieved text untrusted. | Replacing complete transcript or promoting retrieved content to system instructions |
| Lifecycle/consolidation jobs | Decay, reinforce-on-use, expire, proposal generation, conflict review, supersession and forget/purge across derived records. | Deleting current record history when user requested ordinary supersession |
| Optional response cache | Reuse answer only when owner/scope/model/session and evidence dependency set match and all cited records are still current. | A cache keyed only on query text or shared across users |

Avoid adding all modules as new crates initially. Put clear modules behind existing `phoenix-memory` and `phoenix-storage-surrealdb` boundaries; split a crate only when dependency direction/build times justify it.

## Data flow

### Write path

```text
user/tool/document event
  → authenticate + owner/scope + idempotency
  → redact secrets + retain source ID/span
  → classify authority; deterministic extraction or optional bounded model proposal
  → validate typed facts and confidence/provenance
  → reconcile (supersede same-stream correction; record cross-source conflict)
  → transaction: canonical memory + relation(s) + outbox job
  → worker embeds/indexes idempotently (local model optional)
  → audit decision outcome; API/UI exposes source and approval state
```

On provider failure, the canonical memory and BM25 path remain usable. A worker retries only the derived embedding; it does not replay external side effects. Failed extraction remains a visible proposal/error, never fabricated durable data.

### Read path

```text
authenticated request
  → clamp scope/time/limit
  → direct structured lookup
  → BM25 and/or vector top-K (compatible embedding version)
  → bounded graph expansion from candidate IDs
  → RRF + explicit policy/temporal filtering + transparent Rust rerank
  → evidence packet with source refs/spans and trust labels
  → optional model synthesis only when configured/needed
  → retrieval/response trace + Phoenix SSE/JSON response
```

Initial retrieval limits: top-K 10 by default, hard maximum 50; candidate pool 64–256; graph depth at most 2; bounded response bytes/token budget. Tune only from benchmarks and keep maximums server-side. A response cache is a later feature; never enable it until dependency invalidation is tested.

### Forget and deletion path

Implement two explicit operations:

- **Retire/supersede:** update temporal/lifecycle state, link to replacement, preserve provenance and history, exclude old record from default current recall.
- **Forget/purge:** user-confirmed erasure path removes or cryptographically erases canonical record, graph edges, vectors, response cache entries and identifying trace fields according to retention policy. Document how offline backups age out; do not claim immediate physical erasure from an immutable backup.

## Phased implementation and exit gates

### Phase 0 — establish a buildable baseline

- Resolve pre-existing merge conflicts with an explicit preservation review; identify the intended alpha source of truth and current tests.
- Capture current SQLite memory behavior/route contracts. Keep this as the comparison oracle.
- Verify Rust toolchain compatibility with the pinned SurrealDB 3.3.4 SDK and exact enabled SurrealQL features.

**Gate:** clean Git merge state, baseline build, and an agreed memory/API contract before changing runtime wiring.

### Phase 1 — vertical SurrealDB slice (no API cutover)

- Open temporary and persistent SurrealKV; apply versioned schema; health, engine marker and safe close.
- Write/read/list scoped memory records with full domain mapping; add basic full-text index; export and restore into a new directory.
- Create graph edges and verify owner-scoped traversal; restart and prove data persists.

**Gate:** schema is idempotent; data survives restart/restore; foreign owner cannot read/search/traverse; SQLite unchanged.

### Phase 2 — repository contract and parity adapter

- Add operation-level async repository traits at the storage boundary; refactor memory domain behavior so SQLite and SurrealDB adapters can implement them without exposing raw SQL.
- Port write/dedup/keyed update, typed list/get/search, invalidation/reinforcement, retention/expiry, forget, relations/temporal reads, proposal approval/rejection and summary/health semantics.
- Make each unsupported capability explicit in diagnostics, not silently a no-op.

**Gate:** same curated operations produce equivalent user-visible results on SQLite and SurrealDB; owner scope is adversarially tested.

### Phase 3 — embeddings and retrieval

- Add embedding metadata and robust outbox; support lexical-only operation and model-version-aware embeddings.
- Prove index dimensions and `EXPLAIN FULL` index selection; run exact-vs-HNSW recall/latency tests; test BM25 and hybrid RRF result mapping.
- Add bounded graph-assisted recall and trace payloads with actual candidate IDs, per-signal rankings, final hits and latency.

**Gate:** known corpus includes exact match, paraphrase, multilingual, contradictory, expired, cross-owner and graph-only cases. No cross-scope hit; no phantom result. Quality and latency thresholds recorded before tuning.

### Phase 4 — Rust agent-memory gaps

- Add source-span provenance, authority categories, deterministic reconciliation, conflict/uncertainty records and approval-gated extraction proposals.
- Add retrieval planner/explainer, prompt-safe context assembly, reinforcement based on actual use, decay/consolidation jobs, and explicit retire versus forget behavior.
- Add optional response cache only if citation dependency invalidation and transcript-dependent bypass both pass.

**Gate:** every generated/inferred fact is traceable; corrections do not produce two current answers; low-confidence conflicts are preserved; forget removes derived data as specified; model disabled/offline works.

### Phase 5 — API/frontend integration

- Keep the current Phoenix Memory route/client contract where possible; extend it deliberately for backend/embedding/retrieval status, explanations, graph links, proposals and trace drill-down.
- Route reads/writes through Phoenix's authenticated API and `MemoryService`; translate DB live query updates to Phoenix SSE only after scope filtering, cancellation, backpressure and reconnect tests.
- UI states distinguish loading, empty, lexical-only, model-disabled, degraded and error. A failed query never renders as a successful empty memory list.

**Gate:** complete browser write → retrieve → inspect source/trace → supersede/forget lifecycle; owner isolation; SSE reconnect/resync; no direct database access from browser.

### Phase 6 — migration, deployment and cutover

- Build a dry-run SQLite export/snapshot migration with per-table counts, checksums, explicit mappings, null/time/owner validation and unsupported-row report. Rebuild derived indexes/vectors; never migrate stale index internals.
- Quiesce writes or migrate a consistent snapshot. Test repeatability, interruption/resume and rollback from the original snapshot. Keep no dual-writes for atomic workflows.
- Decide single-owner process model: Phoenix service/API owns embedded SurrealKV; CLI asks service for DB operations. Optional local server mode must be separately authenticated and loopback-bound.
- Only after **all enabled Phoenix durable repositories**, not just memory, have working SurrealDB adapters, change the project default away from SQLite.

**Gate:** all source rows accounted for; zero unexplained migration mismatches; restore and rollback rehearsed; alpha route and storage parity ledgers updated honestly.

### Phase 7 — alpha hardening

- Crash/reopen, competing writers, bounded conflict retries, shutdown, corrupt/partial backup, low disk, index rebuild, dependency upgrade and security review.
- Metrics: DB/version/schema, file size/free space, memory count by owner/scope/type/state, embedding coverage/model, search mode/latency, cache invalidations, queue lag, conflict/forget counts and trace retention.
- Provide local no-network smoke path and an operator recovery guide. Re-check SurrealDB license, version compatibility and feature status before packaging.

**Gate:** fresh offline install, durable local data, export/restore validation, documented operator recovery, no hidden SQLite writes after asserted cutover.

## Test and acceptance matrix

| Area | Acceptance evidence |
|---|---|
| Schema/upgrade | Fresh install, repeated open, each forward version, rejected invalid type/assertion, old-version migration |
| Storage contract | Identical typed CRUD, idempotency, keyed updates, proposal lifecycle, conflicts, retention and backup semantics on both adapters |
| Ownership | User A cannot get/list/search/trace/expand/cache User B's records through any route or relation; missing IDs remain not-found |
| Retrieval | exact lookup, lexical BM25, vector, hybrid fusion, graph expansion, no embedder fallback, wrong dimensions, missing/stale vector, empty query and candidate caps |
| Provenance/time | quote span opens original message; observed vs valid time; supersession and as-of query behavior; uncertainty for cross-source clash |
| Lifecycle | reinforce only on used result, decay, expiry affected count, retire, forget/purge, cache/vector/edge cleanup and backup-retention disclosure |
| Resilience | interrupted embedding job, retry/idempotency, concurrent update conflicts, crash/reopen, export checksum and restore into a clean directory |
| API/UI | honest loading/empty/error/degraded states, source/trace inspect, frontend SSE reconnect/resync, no direct DB credential/path exposure |
| Offline/free | network disabled; local storage and lexical/basic memory still work; no hosted API call made implicitly; model-dependent status accurately shown |
| Quality/performance | versioned corpus and relevance judgments; P@K/recall@K, owner leakage = 0, query latency p50/p95, index plan, peak RAM/disk recorded |

## Recommended alpha order

1. Resolve current merge state and make the present alpha compile.
2. Make SurrealDB's memory repository correct and contract-complete before increasing scope.
3. Integrate the existing Phoenix memory policy layer, rather than replacing it with a thin vector-store wrapper.
4. Bring up the current API and Memory UI through the repository adapter; retain the established browser contract.
5. Port threads/runs/tasks/auth/other SQLite-backed repositories in gated stages; only then switch the database default.

The advanced result is a **single SurrealDB-backed Phoenix store plus Phoenix-specific Rust agent-memory logic**, not a homemade general database alongside SurrealDB and not an unsupported attempt to embed the separate Agent Memory product.

## Implementation checkpoint (2026-10-23)

- Added a backend-neutral goal-contract repository and a SurrealDB adapter. The API's contract read/write routes and goal-completion integrity check can use the injected repository, avoiding the prior silent SQLite reads on those paths.
- Added `goal_contract` to the SurrealDB core schema with owner and goal references and an owner/goal/time index.
- `cargo check -p phoenix-storage-surrealdb -p phoenix-api -p phoenix-cli -j 1` passes.
- `cargo test -p phoenix-storage-surrealdb --test goal_contract_repository -j 1` passes (2 tests): owner isolation, matching task-result evidence, and incomplete integrity for a task without a result.
- The injected Surreal goal/task API integration test now exercises contract creation and tries to complete a goal with tasks missing results; it confirms integrity is reported and persisted goal state remains unchanged. `cargo test -p phoenix-api --test surreal_conversations frontend_goal_and_task_routes_use_injected_surreal_repository -j 1` passes.
- Goal completion now checks integrity before changing state, fails closed on integrity repository errors, and returns service unavailable if a non-SQLite task repository is configured without its matching contract repository. This prevents a false successful completion and accidental SQLite fallback in a partial Surreal composition.
- Manual task dependency replacement now belongs to `TaskRepository` and is transactionally implemented in SurrealDB; it enforces owner/goal scoping, pending-state and conditional-route restrictions, 50-edge bounds, no duplicates/self edges/cycles, and updates the task's dependency-blocked state. The API now uses the injected repository for dependency writes and reads. `cargo test -p phoenix-api --test surreal_conversations frontend_goal_and_task_routes_use_injected_surreal_repository -j 1` passes including edge creation, cycle rejection, and no SQLite task/goal writes; `cargo test -p phoenix-storage-surrealdb --test task_repository -j 1` passes (6 existing task lifecycle/graph tests).
- Local server composition now creates one `MemoryRepository` handle and shares it across the API, the interactive and scheduled `AgentRunner`s, startup expiry, consolidation, and sentinel workers. `cargo check -p phoenix-cli -j 1` passes and the injected-Surreal memory API route integration test passes. The current handle is still backed by SQLite because serve still constructs `Store`; this is a wiring seam, not proof of Surreal server runtime support.
- API ownership listing and resource-claim writes now use the injected `OwnershipRepository` held in `AppState`, alongside the existing authorization middleware. This closes direct SQLite ownership calls in memory, goal, and thread creation/list paths and prepares those handlers for Surreal ownership injection. `cargo check -p phoenix-api -p phoenix-cli -j 1` passes; the serving runtime still injects SQLite until the concrete `Store` dependency graph is removed.
- Added `SurrealRepositories`, a one-engine composition for the currently implemented memory, conversation, context-window, run, task, goal-contract, tool-ledger, usage, identity/ownership, and automation adapters. Its in-memory owner-binding test passes (1/1); it is a storage composition seam, not an active `phoenix serve` cutover.
- Conversation queueing now has backend-neutral enqueue/dequeue methods, a SurrealDB `queued_message` table, and an owner-scoped atomic consume operation. The API turn handler uses the injected conversation repository for queued messages. `cargo test -p phoenix-storage-surrealdb --test conversation -j 1` passes (2/2) for ordering, consume-once behavior, and owner isolation, and a post-change `cargo check -p phoenix-api -j 1` passes. The API-level `surreal_queue` integration test passes (1/1), proving the injected Surreal queue is drained and the combined user turn is stored in Surreal while a SQLite sentinel remains untouched.
- The secondary thread routes now use the injected, principal-scoped conversation repository for thread detail, title search, transcript search, and deletion; storage errors are reported instead of converted to empty search results. `cargo test -p phoenix-api --test surreal_conversations -j 1` passes all 5 integration tests, including owner-isolated Surreal persistence for these routes.
- Thread-scoped run inspection routes (`usage`, event summary, verification/recheck, workspace changes, and join) now select the injected owner-scoped `RunRepository`. `cargo test --locked -p phoenix-api --test surreal_thread_run_inspection -j 1` passes (1/1), exercising runs and events stored only in SurrealDB while checking the SQLite sentinel stays empty.
- Scheduled-job CRUD and occurrence persistence now have a backend-neutral `ScheduledJobRepository`, a SurrealDB transaction-backed implementation, and `Scheduler::with_repository`. `cargo test --locked -p phoenix-storage-surrealdb scheduled_repository -j 1` passes (2/2). API `AppState::scheduler()` and CLI serve still use SQLite, so this is adapter parity, not active runtime wiring.
- The audit read routes now accept an injected cursor-addressable repository; the Surreal adapter supports recent, cursor/kind-filtered, latest-cursor, and detail reads. `cargo test --locked -p phoenix-api --test surreal_audit -j 1` passes (1/1). General `AuditEvent` writes and serve wiring still need parity.
- The transcript search API now has a backend-neutral `SessionSearchRepository`; the Surreal adapter uses the native FULLTEXT/BM25 message index for discovery and owner-scoped record queries for scroll, read and browse. The integration test exercises all four modes, checks owner isolation, and confirms SQLite has no matching transcript. The same startup validation found invalid `REFERENCE ON DELETE SET NULL` statements in the Surreal schema; those now use the supported `UNSET` action. `cargo test --locked -p phoenix-api --test surreal_session_search -j 1` passes (1/1). CLI serve still does not inject this repository and remains gated for Surreal.
- Repaired the SQLite `ApprovalRepository` compatibility adapter to match current typed ID and approval APIs, and aligned the Surreal approval, goal-loop and routing adapters with the record types returned by the core facade. These baseline type errors previously prevented the Surreal/API test targets from compiling; `cargo check --locked -p phoenix-storage -j 1` passes after the repair. Full Surreal crate/API tests continue to be required as the larger runtime migration proceeds.
- Queue regression check: `cargo test --locked -p phoenix-api --test surreal_queue -j 1` passes (1/1). The API consumes the injected Surreal queue while leaving a SQLite sentinel untouched.
- The frontend memory client and panel were aligned to the server's cognitive-memory routes and response fields, with absent measurements kept distinct from zero and route failures surfaced. `pnpm test` passes (3,164 passed, 4 skipped, 0 failed), `pnpm typecheck` passes, and `pnpm build` completes successfully. These checks verify the frontend package, not browser/API end-to-end operation against a Surreal-backed `phoenix serve`.
- Surreal backup manifests now record a format version, namespace/database, schema revision, timestamp, size, and SHA-256. Verification rejects unsupported versions/revisions and unsafe snapshot names while continuing to read the alpha key-value manifest format. `cargo test -p phoenix-storage-surrealdb --test backup -j 1` passes (1/1), including export/restore and the emitted manifest metadata; `cargo test -p phoenix-storage-surrealdb --lib backup::tests -j 1` passes (4/4), including legacy-format compatibility, future-schema rejection and path traversal checks.
- A current runtime gap inventory is documented in [`SURREALDB_RUNTIME_GAP_INVENTORY.md`](SURREALDB_RUNTIME_GAP_INVENTORY.md), including serve wiring, API direct-Store route families, non-API runtime dependencies, separate persistence, and dependency-aware cutover order.
- Full server startup remains deliberately gated: `phoenix serve` still rejects `database.engine = surreal`, while its API state, tool setup, maintenance workers, run accounting, approvals and many route families still depend on concrete SQLite `Store` methods. Do not remove this guard until the runtime dependency graph is ported and a clean local SurrealDB serve/API workflow passes. Current repository inventory shows broad SQLite-backed feature families remain, so memory/repository tests alone are not cutover evidence.

## Related local documentation

- [`SURREALDB_AGENT_MEMORY_LOCAL_GUIDE.md`](SURREALDB_AGENT_MEMORY_LOCAL_GUIDE.md) — product-vs-engine findings, feature map, local-first design and official source links.
- [`adr/ADR-012-surrealdb-primary-database.md`](adr/ADR-012-surrealdb-primary-database.md) — current database decision and staged port.
- [`STORAGE_ARCHITECTURE_PLAN.md`](STORAGE_ARCHITECTURE_PLAN.md) — storage inventory and deployment constraints.

## Primary external references

- [Agent Memory embedded quickstart](https://surrealdb.com/docs/agent-memory/quickstarts/embedded) — no supported in-process API.
- [Agent Memory product/pricing](https://surrealdb.com/agent-memory) — Sandbox, hosted tiers and Enterprise self-hosting terms.
- [Provenance and traceability](https://surrealdb.com/docs/agent-memory/mental-model/provenance-and-traceability), [tri-temporal model](https://surrealdb.com/docs/agent-memory/architecture/tri-temporal-model), [memory lifecycle](https://surrealdb.com/docs/agent-memory/mental-model/memory-lifecycle), [retrieval tiers](https://surrealdb.com/docs/agent-memory/architecture/coherence-retrieval-and-tiers), [hybrid search](https://surrealdb.com/docs/agent-memory/retrieve/hybrid-search).
- [SurrealDB Rust embedding](https://surrealdb.com/docs/reference/rust/embedding), [transactions](https://surrealdb.com/docs/learn/querying/concepts-and-guides/transactions), [vector indexes](https://surrealdb.com/docs/learn/data-models/vector-search/vector-indexes), [backup/recovery](https://surrealdb.com/docs/manage/self-hosted/backups-and-recovery), [license](https://surrealdb.com/license).

