# Alpha backend parity in Phoenix

## Scope and rule of record

This document tracks the work to make the existing Alpha Next.js frontend operate
against Phoenix's Rust backend while bringing over useful Alpha backend
capabilities. Alpha is a reference implementation; its Python runtime and its
database are not production dependencies of Phoenix. Phoenix remains the sole
backend, and SurrealDB remains the primary durable database. Existing Phoenix
behavior and data must remain available throughout the port.

The frontend's server-side relay in
`apps/frontend/src/app/api/[...path]/route.ts` is the only browser-to-backend
boundary. It targets `PHOENIX_API_URL` (default
`http://127.0.0.1:8181`), preserves request identity headers, and contains
contract bridges in `apps/frontend/src/lib/phoenix/rules.ts`. New behavioral
differences belong in those bridges, not in individual components. A bridge is
only valid when Phoenix provides the same capability and its authorization,
side effects, persistence, and response meaning are preserved.

## Current architecture

### Alpha reference

- `backend/app/gateway/` is a FastAPI HTTP composition root. Its router modules
  expose the UI contract and call the runtime/harness packages.
- `backend/packages/harness/alpha/` contains the agent harness: execution,
  middleware, memory, tools, sandbox, MCP, skills, subagents, groups, swarm,
  workflows, autonomy, and supporting services.
- Alpha's feature set is spread across Gateway routers and harness packages.
  It includes runtime behavior as well as capability previews and operator
  surfaces; route presence alone does not mean a feature dispatches work.
- Alpha's persistence/configuration choices are not assumed to match Phoenix.
  Alpha-owned databases and file layouts must not be opened by Phoenix.

### Phoenix implementation target

- `crates/phoenix-cli` owns process startup and composition.
- `crates/phoenix-api` owns Axum route contracts and request authorization.
- Domain crates own execution and business logic (`phoenix-agent`,
  `phoenix-memory`, `phoenix-subagents`, `phoenix-swarm`,
  `phoenix-orchestrator` and related crates).
- `crates/phoenix-storage-surrealdb` owns Phoenix's primary SurrealDB
  repositories and schema; `crates/phoenix-storage` contains compatibility
  interfaces and legacy SQLite facilities. A newly ported durable feature must
  use the selected SurrealDB repository in Surreal mode. It must not silently
  persist into SQLite just because a legacy route already does.
- `crates/phoenix-plugins` owns plugin activation, lifecycle, permissions,
  contribution registration, and health. Optional Alpha-inspired capability
  families should follow those boundaries instead of adding another global
  singleton.
- `apps/frontend/src/lib/phoenix/` owns frontend/runtime contract translation.

## Feature-family map and status

| Alpha capability family | Phoenix implementation to reuse/extend | Parity status |
| --- | --- | --- |
| Agent runs, tools, provider/model routing | `phoenix-agent`, `phoenix-tools`, `phoenix-models`, `phoenix-runtime`, `phoenix-api` | Core run path exists; Alpha-specific run contracts need route-by-route verification |
| Conversations, transcripts, checkpoints | Phoenix thread/run routes, `phoenix-storage-surrealdb`, `phoenix-checkpoint` | Main chat relay is connected; page/stream bridges exist; remaining inspector paths need audit |
| Cognitive and agent memory | `phoenix-memory`, `phoenix-brain`, `phoenix-cognition`, SurrealDB memory repositories | Rich memory behavior exists; validate each Alpha UI contract and migrate no data by replacement |
| Knowledge graph and retrieval | `phoenix-graphrag`, `phoenix-codegraph`, SurrealDB graph repositories | Existing capability; Alpha endpoint parity is partial |
| Tools, sandbox, terminal and browser | `phoenix-tools`, `phoenix-sandbox`, `phoenix-environments`, `phoenix-unified-exec`, `phoenix-browser` | Existing capability; test each UI action and policy boundary |
| MCP and extensions | `phoenix-mcp`, `phoenix-plugins`, `phoenix-extensions` | Core runtimes exist; Alpha configuration-management API parity is incomplete |
| Subagents and swarms | `phoenix-subagents`, `phoenix-swarm`, `phoenix-orchestrator`; durable task/run repositories | Execution capabilities exist; Alpha batch/thread contract differs and current batch routes use the compatibility store |
| Groups, teams, workforce and company operations | SurrealDB workforce/group repositories, `phoenix-swarm`, Phoenix groups/workforce/teams API | Partial; compare ownership, claim/reclaim, task transitions, and telemetry semantics before bridging |
| Schedules and automations | `phoenix-scheduler`, `phoenix-cron`, `phoenix-automations` | Existing Phoenix automation routes are bridged for scheduled-task basics; blueprint operations need parity review |
| Workflows | `phoenix-durable-*`, `phoenix-recipes`, Phoenix workflow API | Durable Phoenix workflow API exists; Alpha dynamic workflow and lifecycle contracts need comparison |
| APEX/autonomy sessions | `phoenix-orchestrator`, `phoenix-proactive`, `phoenix-supervisor`, Phoenix autopilot/APEX routes | Not equivalent yet: Phoenix has a separate APEX evaluator and goal autopilot; Alpha's session, policy, acceptance, dispatch, and steering lifecycle is not a path alias |
| Completion contracts and gates | Existing task/goal contracts, approvals, verification, checkpoints | No equivalent complete Completion Engine surface; implement as a Rust capability with SurrealDB state before enabling its UI |
| Harness Lab / self-improvement | `phoenix-harness`, `phoenix-learning`, `phoenix-evolution`, `phoenix-skill-evolution` | Related capabilities exist, but Alpha's run/candidate/promotion lifecycle is not the same API |
| Commands | `phoenix-brain::CommandCatalog` and CLI command registry | Phoenix catalog list/category/search and prompt-backed execution are exposed. Alpha's approval-aware command dispatcher, auto-trigger, phase transitions, system handlers, and handler inventory are not ported |
| Policy engine and approval requests | `phoenix-api::routes::policy`, primary-datastore `kv` | Route behavior implemented and exercised against the configured datastore in the API test harness. It is not yet wired into the shared runtime policy enforcement for every side effect |
| Unified execution mode and cognitive plan mode | `phoenix-api::routes::plan_mode` | Ported: durable `work|code.normal|plan` mode with read-back verification, the eight-dimension evaluation, gated dispatch, and the plan gap interview. Verification commands and non-direct dispatch subsystems remain unported (see below) |
| War room operator surface | `phoenix-api::routes::war_rooms`, `phoenix-storage::war_rooms` | Endpoints exist, but persistence currently uses SQLite `Store` instead of the required primary SurrealDB repository. Contribution/quorum behavior also needs comparison with Alpha. Not parity complete |
| Run feedback | `phoenix-api::routes::threads`, conversation repository | Ported: one-rating-per-run upsert, run-scoped delete, and the run-scoped read `GET /api/runs/{run_id}/feedback` |
| Provider credentials and model discovery | `phoenix-models`, `phoenix-secrets`, configuration loader | Configured model listing and live per-provider discovery are implemented; Alpha's provider catalog and credential-management UI are not equivalent |
| Channels, notifications and peer connectivity | `phoenix-channels`, `phoenix-a2a`, Phoenix peer routes | Partial; each external provider needs capability and secret handling verified |
| Durable MCP tasks | `phoenix-mcp::tasks` defines normalized task states, validated snapshots, driver contracts/registry, and an adapter for configured submit/status/cancel MCP tools. `phoenix-storage::McpTaskRepository` has a fail-closed SQLite compatibility implementation and a SurrealDB adapter/schema; `phoenix-api::routes::mcp_tasks` exposes authenticated owner-scoped list/detail/cancel-request routes. | Partial only. Submission is not yet connected to the agent tool dispatch; no polling/cancellation worker invokes the remote status/cancel tools, and no notification delivery or frontend contract test verifies parity. SurrealDB route persistence requires injecting `SurrealRepositories::mcp_tasks`. Do not count as functional parity yet. |
| Arena, capability mesh and enterprise panels | `phoenix-harness`, `phoenix-evals`, `phoenix-orchestrator`, Phoenix APEX/enterprise routes | Related evaluators exist; Alpha routes with different lifecycle or persistence remain gaps |

## Frontend route audit baseline

On 2026-10-28, `node scripts/phoenix-coverage.mjs --json` found 336 distinct
client path patterns: 176 classified as wired, 13 as translated, and 147 as
unavailable. This is a static heuristic, not proof that all methods, response
shapes, authorization, or persistence work. Template/query combinations can be
reported as malformed patterns (for example an interpolated query suffix), and
the checker does not prove runtime behavior. Keep that distinction in reports.

Examples of confirmed contract gaps or non-equivalent APIs:

- Alpha's `/api/apex/sessions`, goals, approvals, mode, policy, and per-session
  cycle/dispatch/replan/steer/acceptance operations have no equivalent lifecycle
  in Phoenix's `/api/apex/status`, `/cycle`, `/estop`, `/contract`, and
  `/locks`.
- Alpha's `/api/completion/*` scope, dispatch, verification, approval, recovery,
  and finalization API is not covered by Phoenix's project completion check.
- Alpha's thread-scoped `/api/threads/{thread_id}/subagent-batches/*` lifecycle
  differs from Phoenix's older `/api/subagents/batches/*` SQLite compatibility
  surface. Phoenix now has owner-scoped thread routes backed by the SurrealDB
  capability ledger, with run dispatch, control, retry, export, and a process-local
  worker. This is only a partial port: Alpha creates native subagent batches through
  its agent tool runtime, while Phoenix currently adds an HTTP creation route that
  starts ordinary child runs. Its fixed concurrency, lease recovery, event/record
  atomicity, response details, and cross-process worker coordination still need
  implementation or verification. Do not treat route registration as behavior parity.
- Phoenix command search/categories use its actual merged `CommandCatalog`.
  Prompt-backed entries execute via the persisted AgentRunner turn after
  authentication, `Threads:Execute`, and owner-scoped thread validation.
  Review-gated entries return conflict; system entries without a registered
  Rust handler return not implemented. Alpha command handlers, autotrigger,
  phase transitions, and autonomous lifecycle dispatch remain unavailable;
  Phoenix does not report a native command entry as if it had Alpha's handler.
- Alpha's harness-lab bundles/candidates/promotions and Phoenix's harness
  run/lesson records have overlapping vocabulary but different behavior.

The live local frontend/backend connection was verified separately: the
frontend page and its `/api/health` relay both returned HTTP 200 while the Rust
backend used the configured embedded SurrealDB datastore.

## Implementation stages

1. **Freeze a parity inventory.** Extract Alpha router paths/contracts and
   capability ownership; compare them with Axum routes, Phoenix plugin
   contributions, Surreal repositories, and actual frontend clients. Classify
   each as equivalent, bridgeable, partial, absent, or deliberately excluded.
2. **Protect the shared frontend contract.** Keep the Next.js stack and relay.
   Add rules only for verified equivalents; make the bridge preserve errors,
   auth, stream events, pagination, and measured-state semantics.
3. **Port durable capability families in Rust.** For every accepted capability,
   define a crate/API interface, config and plugin identity, lifecycle hooks,
   authorization, observability, and SurrealDB repository/schema before
   exposing mutating routes. No production mocks and no quiet SQLite fallback.
4. **Migrate storage reversibly.** Add versioned, idempotent SurrealDB schema
   migrations. Where legacy SQLite data exists, implement an explicit
   copy/verify/backup/cutover procedure with counts/checksums and a rollback
   path. Do not drop or replace existing records.
5. **Wire UI contracts.** Add endpoint-specific relay transformations only
   after the Rust behavior is implemented. Keep unavailable states explicit
   until then.
6. **Verify in slices.** For each family run focused Rust unit/API tests,
   SurrealDB repository and migration tests, frontend client tests, route
   coverage, and frontend-to-Rust HTTP checks. For streamed or mutating
   workflows also verify cancellation, restart recovery, permissions, and
   duplicate/retry behavior. Record each result and unresolved gap.
7. **Finish the inventory.** Publish the final route/feature matrix, plugin and
   module inventory, dependency map, migration/recovery instructions, build/run
   steps for Windows, and known limitations. A route is complete only after
   its integration and storage path have been exercised.

## Current implementation status

- Thread run admission: **implemented, not yet verified** at
  `POST /api/threads/{thread_id}/runs`. It admits a durable run through the
  configured owner-scoped run and conversation repositories, executes in the
  background, and returns the run/event identifiers. `POST .../runs/wait` runs
  one turn synchronously and returns its terminal run record. Per-run assistant
  selection and per-run model overrides remain explicitly unsupported.
- Thread suggestions: **implemented, not yet verified** as
  `POST /api/threads/{thread_id}/suggestions`, using a bounded auxiliary model
  completion that does not create a conversation turn. The existing GET route
  remains the persisted Phoenix suggestion listing.
- Thread agent status: **PATCH compatibility added, not yet verified**; it
  shares the existing roster update implementation with PUT.
- Model inspection, discovery and MoA: **implemented, not yet verified**.
  Configured model details are available at `GET /api/models/{model_id}`;
  provider catalog discovery is available at `GET /api/models/discovery`, and
  administrators can refresh it with `POST /api/models/discovery/refresh`.
  Refresh performs live provider queries and does not mutate model configuration;
  responses preserve per-provider failures. `GET /api/models/moa`
  reports Phoenix's engine and its bounded limits; `POST /api/models/moa/run`
  calls the configured models independently in parallel, keeps failed
  perspectives visible, redacts their content before synthesis, and returns an
  explicit evidence status. Alpha's provider catalog and MoA slash-command
  integration are still unimplemented.
- Group coordination read: **implemented, not yet verified** at
  `GET /api/groups/{name}/coordination`, returning persisted claim records.
- Run-message inspection: **implemented, not yet verified** at
  `GET /api/threads/{thread_id}/runs/{run_id}/messages`, with run/thread and
  owner checks and sequence fields.
- Existing-run streaming: **implemented, not yet verified** for GET and POST
  at `/api/threads/{thread_id}/runs/{run_id}/stream`, using the durable run
  event journal after owner/thread validation. POST supports interrupt and
  bounded wait; Alpha rollback remains unavailable without checkpoint restore.
- Verification is pending because the current instruction is to write code
  without compiling or testing. These latest changes are not build- or
  integration-verified.

- Frontend relay to Phoenix: **verified connected** at `localhost:3000` to
  `127.0.0.1:8181`; both page and health relay returned 200.
- Phoenix command catalog: **implemented** `GET /api/commands/categories` and
  `GET /api/commands/search?q=...` using the merged Phoenix catalog. Category
  labels intentionally mean Phoenix built-in vs operator custom commands; they
  do not claim Alpha's command families.
- Phoenix prompt-backed command execution: **implemented** at
  `POST /api/commands/execute`; authentication and thread permissions are
  enforced, and execution follows the normal persisted agent-turn path. The
  frontend relay was verified to forward the route (unauthenticated request
  correctly returned 403).
- Phoenix proactive agenda SurrealDB persistence: **schema wired** for candidates,
  signal inbox/receipts/events, source cursors, notification policy/outbox,
  approvals, goal audit events, and outcomes. An integration test verifies
  candidate create/read isolation, audit events, and decisions against an
  in-memory SurrealDB datastore. The worker integration also verifies an empty
  processing pass. The rebuilt backend now starts against the existing embedded
  datastore without the prior missing-table or unsupported `FOR UPDATE` worker
  errors.
- Alpha command handlers/autotrigger/phase transitions and full command
  registry: **not implemented**.
- Policy routes: **implemented, runtime-wide integration incomplete** in
  `crates/phoenix-api/src/routes/policy.rs` (7 routes).
  `POST /api/policy/evaluate` evaluates operator policies before the built-in
  fail-closed table and reports the rule that decided. Policies and approval
  requests are durable JSON documents in the primary datastore's `kv` area,
  scoped to the account that owns them, so one account's policy cannot
  auto-approve another account's action. These route tests do not establish
  integration with every runtime side effect or policy enforcement point.
- Unified execution mode and cognitive plan mode: **route implementation present** in
  `crates/phoenix-api/src/routes/plan_mode.rs` (6 routes). The mode is stored in
  the primary datastore and is only reported as `persisted` after it has been
  read back. The planner is a deterministic port of Alpha's eight-dimension
  evaluator, including the swarm-benefit estimator and its refusal wording. Two
  deliberate differences from Alpha are recorded here: `verification_command`
  is `null` rather than an inferred command (Phoenix cannot know the target
  project's test runner), and a paradigm whose Phoenix execution subsystem is
  not wired runs as one labelled single-agent fallback with
  `details.degraded = true` instead of claiming the subsystem ran.
- War room operator surface: **partial and currently SQLite-backed** in
  `crates/phoenix-api/src/routes/war_rooms.rs`. Although mounted, room CRUD and
  contribution paths call legacy SQLite `Store` methods. No SurrealDB repository
  exists in `SurrealRepositories` for this family. The simplified quorum
  behavior also remains to be verified against Alpha.
- Run feedback: **route implementation present** in `crates/phoenix-api/src/routes/threads.rs` (3
  routes: `PUT`/`DELETE` on a run's feedback and `GET /api/runs/{run_id}/feedback`).
- Additional frontend API coverage: thread-scoped run-message pages now validate
  run ownership and thread membership before returning bounded cursor-compatible
  messages. Group typing indicators are process-local with a 60-second expiry,
  matching Alpha's intentionally volatile behavior. Group message editing writes
  through the configured group repository (including SurrealDB), and group thread
  listing derives roots and reply counts from the stored group transcript. These
  endpoints have focused route tests; typing state is per backend process and is
  intentionally not durable. Group-link reordering validates the complete link
  set and writes the new positions in a transaction for both SQLite compatibility
  and SurrealDB primary storage.
- Supervision fleet: **not implemented**. The route in
  `crates/phoenix-api/src/routes/supervision.rs` reports an unobserved fleet,
  but Phoenix has no heartbeat intake, lease tracking, or watchdog worker.
- Route syntax inventory (2026-10-28): `node scripts/alpha_frontend_gap.mjs`
  finds 962 Alpha method/path rows and 1,138 Phoenix registrations; 330 Alpha
  rows lack an exact method/path registration, and 68 pending rows share a
  path prefix referenced by the frontend. These are syntax counts only. The ledger uses `registered`
  to distinguish route presence from verified behavior, auth, response
  contract, SurrealDB persistence, and lifecycle integration.
- Verification for this pass: `cargo check -p phoenix-api` is clean; the new
  tests pass (`routes::policy`, `routes::plan_mode`, `routes::supervision`, the
  router-collision test, and an end-to-end test that exercises the policy,
  approval and execution-mode HTTP round trip against a real store);
  `cargo test -p phoenix-api --lib` reports 65 passed, 4 failed. The same four
  tests fail on `HEAD` with this work removed (64 passed, 4 failed), so they are
  pre-existing: `routes::sessions::tests::an_unknown_decision_is_refused`
  asserts that the literal `"maybe"` matches `accept|approve|deliver`,
  `tests::bot_routes_lifecycle_state_and_kill_switch`,
  `tests::sse_endpoint_emits_provider_deltas_and_persists_final_turn`, and
  `tests::streaming_run_route_validates_thread_and_message_before_starting_work`.
- `scripts/alpha_frontend_gap.mjs` is the frontend-facing route inventory: it
  joins Alpha's route table, Phoenix's registered routes and the shared
  frontend's `/api` call sites, and `--write-ledger` restates the syntax-only
  registration inventory in `contracts/alpha-parity.md`. `registered` is not
  a parity claim.
- Full Alpha-to-Phoenix feature parity: **in progress; not complete**. The
  largest remaining frontend-referenced families include thread run/subagent-batch
  operations (28), `projects` self-improvement operations (19), `groups`
  coordination (17), and the `apex`/`completion` lifecycles. A partial Company
  OS route contribution is mounted for archetypes, preview, charter, lifecycle,
  metrics, org, objectives, and employee clone/retire/promote/review operations.
  The Alpha-facing company portfolio routes (`GET/POST /api/companies` and
  `GET /api/companies/{id}`) now create/read owner-scoped Company OS documents
  through SurrealDB. The existing `data` response projection remains for older
  Phoenix clients, and list reads import only owner-matching legacy company rows
  on demand. The shared employee list/hire routes dispatch to Company OS for
  SurrealDB, and employee detail is mounted; these use owner-scoped Surreal bot
  repositories. Work list/create/move use the owner-scoped Surreal task
  repository and persist the company index in SurrealDB; loop policy/history/
  ritual reads and approval queue/detail/reject use the owner-scoped Company OS
  document and append-only tick repository. A bounded, fail-closed manual loop
  tick now records gate decisions and action outcomes into SurrealDB, and the
  rituals read preserves Alpha's `due`/`ran`/cadence response contract. An HTTP
  integration test verifies create/list/detail, employee hire/list/detail,
  work create/move/list, loop policy/history/ritual reads, a safely gated tick,
  project attach/index, and legacy figure import against in-memory SurrealDB.
  Phoenix-created company and figure records stay out of SQLite, and imported
  source rows remain intact. Company list/create/detail and employee list/hire now
  require the owner-scoped SurrealDB repositories; they do not fall back to
  SQLite when SurrealDB is unavailable. Existing SQLite company rows are read
  only by the compatibility importer, which copies owner-matching records into
  SurrealDB before serving them. Company figures now use an owner-scoped,
  append-only SurrealDB ledger; the first figure read imports legacy SQLite
  figures idempotently and records a migration stamp on the company document.
  Company room creation writes a real owner-tagged group and member rows to the
  group repository, then links it from the SurrealDB company document;
  announcements validate company membership and group ownership before
  appending a real group message. Schedule attachment records an index link in
  the company document (it does not create or change the scheduler job, matching
  Alpha's attach-only behavior). Pending hire approvals create or reuse the
  actual bot profile and employment before recording approval; other approval
  kinds are recorded with Alpha's no-automatic-action result. These new flows,
  the remaining employee lifecycle methods, and approval rejection still need
  dedicated end-to-end contract tests. The frontend's bot detail page also has
  owner-scoped `/api/bots/{name}/companies` and `/api/bots/{name}/projects`
  lookups. They query Company OS and project crew records through SurrealDB,
  preserve terminated employment, and report unreadable crew rows separately
  rather than treating them as empty memberships.
- SurrealDB is Phoenix's configured primary engine. Existing legacy SQLite
  compatibility surfaces still require per-feature review before calling the
  backend fully SurrealDB-only.


---

## Capability ledger status (frontend route parity + measured backend surface)

Two measurements are tracked separately:

| Measurement | Result | Evidence |
|---|---|---|
| Frontend-required path shapes (any method) | **312**, all resolve (304 direct, 8 aliased, **0 missing**) | [`ALPHA_FRONTEND_PARITY_MATRIX.md`](ALPHA_FRONTEND_PARITY_MATRIX.md) |
| Alpha backend (method, path) pairs | **927 / 958 covered (96.8%)** — the remaining 31 are `/api/gateway` double-mount aliases, answered by a router nest (7) and a wildcard 307 redirect (24) | [`ALPHA_FULL_SURFACE_MATRIX.md`](ALPHA_FULL_SURFACE_MATRIX.md) |

Every path Alpha mounts now has an answer in Phoenix: **927 direct + 31 aliases = 958 /
958**. Direct coverage is measured; the 31 aliases are served by nesting the real command
router (7) and a wildcard 307 redirect to the canonical enterprise routes (24), which the
diff tool cannot see. See [`PENDING_ENDPOINTS.md`](PENDING_ENDPOINTS.md) and
[`ALPHA_FULL_SURFACE_MATRIX.md`](ALPHA_FULL_SURFACE_MATRIX.md). Alpha's 31
`/api/gateway/*` double-mounts are aliases of existing handlers, not extra capability. The per-path evidence is
generated from code in [`ALPHA_FRONTEND_PARITY_MATRIX.md`](ALPHA_FRONTEND_PARITY_MATRIX.md);
the execution record, including what was *not* run, is
[`ALPHA_PARITY_VERIFICATION.md`](ALPHA_PARITY_VERIFICATION.md).

All capabilities added for this pass persist through one durable, owner-scoped contract
(`phoenix-storage::capability_ledger`, SurrealDB tables `capability_record` /
`capability_event`) rather than a second store. Architecture, schema, reversible
migrations, recovery procedure and the Windows build/run/debug recipe are in
[`CAPABILITY_LEDGER.md`](CAPABILITY_LEDGER.md).

### Fully wired

| Capability | Route module | Notes |
|---|---|---|
| Completion scopes: contract, tasks, gates, dispatches, finalization | `routes/parity/completion.rs` | guarded state machine; finalization refuses while a gate or task is open |
| Project autonomy: perpetual loop, meta-compiler, self-config, RSI, AVO | `routes/parity/projects.rs` | durable state + history; **state-only** for compile/infer/RSI generation |
| Harness: bundles, candidates, promotions, active pointer, run controls | `routes/parity/harness.rs` | promotion moves the active pointer and keeps rollback history |
| `/api/scheduled-tasks` | `routes/parity/scheduled.rs` | compatibility over the existing durable `ScheduledJobRepository`; trigger claims the occurrence instead of duplicating it |
| Company board/attendance/KPIs, arena | `routes/parity/office.rs` | board moves journalled; arena snapshots profiles at run start |
| Operator surfaces: jobs, missions, MCP config, mods, group runs, provider config, peers, scenarios, anomalies, run artifact archive | `routes/parity/surfaces.rs` | secrets are refused at the boundary; only `credential_ref` is accepted |
| Group claim reclaim | `routes/groups.rs` | repaired: release + re-claim instead of release-only |
| Peer network: pairing, trust, conversations, messages, transcripts, agent card | `routes/parity/peer_network.rs` | identity/pairing delegate to `PeerRepository`; inbound messages require an existing pairing |
| Intelligence cockpit: state, mode, capabilities, inventory, experts, journal, replay, regressions, snapshots, investigations, paging, health, difficulty | `routes/parity/intelligence.rs` | projections over ledger state and the existing expert catalog |
| Autonomy sentinel: derived signals, reports, escalations | `routes/parity/autonomy.rs` | each run derives signals from overdue jobs, failed/blocked records and undrained queues |
| Mission lifecycle: detail, guarded transitions, threads, artifacts, observations, acceptance of record | `routes/parity/missions_ext.rs` | completion requires every acceptance criterion to be met |
| Evolution: candidates, benchmark-gated promotion, rollback, update intent | `routes/parity/evolution_ext.rs` | gate requires a recorded benchmark; update lifecycle is recorded, not executed |
| Company operations: org pause/resume, digest, work discovery, production line, kanban sync, channels, attendance pulse/heal/roll-call | `routes/parity/company_ops.rs` | extends the same board/attendance records `office.rs` serves; `check-and-heal` really drops stale presence |

### Partial — route serves, behaviour does not

| Capability | Gap |
|---|---|
| Multimodal OCR/STT/TTS/image/voice | requests persist as `queued` with `executor: "unconfigured"`; no provider is wired and no worker claims them |
| Model discovery / free probe / local health | records the request; no outbound probing |
| Mission, evolution-ledger, peer-event, scenario and anomaly lists | durable read surfaces; the producers that would append to them (engines, peers, supervisor) are not wired to these collections |
| `/api/goals/contracts` | requires `goal_id`; no global contract list exists on this backend |
| `/api/apex/{id}` | alias of `/api/apex/sessions/{id}` (same handler, same ledger record) |

### Not verified

The modules added after the last successful `cargo check` were not compiled, and no test
or runtime probe was executed. Treat them as **written, unverified code** until the
commands in `ALPHA_PARITY_VERIFICATION.md` §5 are run.