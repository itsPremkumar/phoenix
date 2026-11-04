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

- `crates/hosts/phoenix-cli` owns process startup and composition.
- `crates/hosts/phoenix-api` owns Axum route contracts and request authorization.
- Domain crates own execution and business logic (`phoenix-agent`,
  `phoenix-memory`, `phoenix-subagents`, `phoenix-swarm`,
  `phoenix-orchestrator` and related crates).
- `crates/platform/storage/phoenix-storage-surrealdb` owns Phoenix's primary SurrealDB
  repositories and schema; `crates/phoenix-storage` contains compatibility
  interfaces and legacy SQLite facilities. A newly ported durable feature must
  use the selected SurrealDB repository in Surreal mode. It must not silently
  persist into SQLite just because a legacy route already does.
- `crates/kernel/phoenix-plugins` owns plugin activation, lifecycle, permissions,
  contribution registration, and health. Optional Alpha-inspired capability
  families should follow those boundaries instead of adding another global
  singleton.
- `apps/frontend/src/lib/phoenix/` owns frontend/runtime contract translation.

## Feature-family map and status

| Alpha capability family | Phoenix implementation to reuse/extend | Parity status |
| --- | --- | --- |
| Agent runs, tools, provider/model routing | `phoenix-agent`, `phoenix-tools`, `phoenix-models`, `phoenix-runtime`, `phoenix-api` | Core run path exists; Alpha-specific run contracts need route-by-route verification |
| Conversations, transcripts, checkpoints | Phoenix thread/run routes, `phoenix-storage-surrealdb`, `phoenix-checkpoint` | Main chat relay is connected; page/stream bridges exist; remaining inspector paths need audit |
| Cognitive and agent memory | `phoenix-memory`, `phoenix-brain`, `phoenix-cognition`, SurrealDB memory repositories | Typed writes now redact credential-shaped text before deriving hashes or retrieval artifacts; the Alpha-facing direct cognitive-tier writes use the same memory-service redactor, while ownership/key identifiers are rejected if they look like credentials. Cognitive reads and export/recall/reconcile routes now surface repository errors instead of returning false empty success responses. Reconciliation detects same-subject/same-predicate contradictory objects, atomically applies the recency/confidence state policy, persists supersession pointers and idempotent decision evidence in the dedicated `semantic_memory_conflict` table, and deletes only expired working-memory rows while preserving active task state. Existing persisted rows are preserved and are not retroactively scanned. Other direct `MemoryRepository` consumers remain an audit item; see `ALPHA_FEATURE_PARITY.md` §9. |
| Knowledge graph and retrieval | `phoenix-graphrag`, `phoenix-codegraph`, SurrealDB graph repositories | Existing capability; Alpha endpoint parity is partial |
| Tools, sandbox, terminal and browser | `phoenix-tools`, `phoenix-sandbox`, `phoenix-environments`, `phoenix-unified-exec`, `phoenix-browser` | Existing capability; test each UI action and policy boundary |
| MCP and extensions | `phoenix-mcp`, `phoenix-plugins`, `phoenix-extensions` | MCP runtime and task workers exist. `GET /api/mcp/config` now returns the frontend's keyed `mcp_servers` projection plus the existing `config.servers` envelope. Server add accepts the frontend's `{mcp_servers:{name:{command,args}}}` and legacy flat request; toggle accepts `{server_name,enabled}` and legacy `{name,enabled}`; records preserve args, description and enabled state. Bulk PATCH merges only supplied fields, while PUT keeps its upsert/replacement behavior. `POST /api/mcp/cache/reset` stops process-wide clients, clears cached tool catalogs, and records an owner-scoped SurrealDB receipt; it is owner/admin-only. MCP server CRUD still writes owner-scoped capability-ledger configuration without applying it to the live shared registry or hydrating it on restart, so the UI contract is wired but configuration management is not runtime parity. |
| Subagents and swarms | `phoenix-subagents`, `phoenix-swarm`, `phoenix-orchestrator`; durable task/run repositories and the SurrealDB capability ledger | Durable thread batch routes and the source-registered `batch_task` tool use the owner-scoped SurrealDB ledger. A source-only evaluator checks supported exact-text and non-empty artifact criteria using owner-scoped, correlated successful `fs_write`/`fs_read` transcript messages and run events; the exact Alpha test-suite criterion also accepts a unique, latest correlated Phoenix `auto_test_and_repair` receipt with exit code zero, zero failures, and complete output. `POST /api/swarms/evaluate` accepts Alpha's bounded `{goal, items}` request and returns the deterministic feasibility estimate; Phoenix's `{swarm_id}` projection remains supported. Alpha-shaped `POST /api/swarms` supports `auto`, `parallel`, `map_reduce`, `scatter_gather` and `hierarchical`, writes a SurrealDB-backed goal/task graph, binds it to an owner-scoped active bot (or, when `members` are supplied, validates each named bot against the caller's roster — 422 for an unknown bot, 400 for duplicates or more than 16 — and binds exactly those members, with the single dispatchable bot still required so the swarm can execute), accepts Alpha's `plan_summary` (trimmed, capped at 2 000 characters, stored on the swarm row and echoed in the create response with the bound `members`), and returns the Alpha create projection. With no supplied items it creates one executable goal task; it does not call a planning model to decompose the goal. `scatter_gather` builds item roots plus one gather node; `hierarchical` builds Alpha's leader-sequenced pipeline structurally — one leader coordination task, every item after it, one integration task — executed by the existing task worker, with no separate leader process, and the plan says so. With `auto` and supplied items, Alpha's structural topology router (ported deterministically into `phoenix-orchestrator::topology`: Kahn width/depth, coupling, weak components, chain ratio, with the same ordered rules and refusal for sub-minimal and cyclic graphs) measures the candidate graph and the route travels in the plan and the response; a `should_swarm = false` route still persists, because structural routing never deletes tasks. `auto_replan` is now accepted and persisted in the goal's plan document together with Alpha's `max_replans` (0-50, default 3) and `max_consecutive_failures` (0-200) limits; Alpha's `idempotency_key` and `requires_consensus` are now implemented too — the key binds an admission record (`swarm_admission`) carrying a SHA-256 request fingerprint, written only after the whole goal/plan/swarm registration succeeded, so a replayed key returns the original swarm (200, `replayed: true`) and a key reused with a different request is a 409, exactly Alpha's contract; `requires_consensus` persists in the plan document and gates execution until `POST /api/swarms/{id}/consensus` evaluates explicit votes — a deterministic port of Alpha's `swarm/consensus.py::evaluate_consensus` (`phoenix-orchestrator::consensus`: alias coercion, duplicate-voter neutralization, weighted quorum/threshold/min-voters/evidence policy with Alpha's defaults 2/0.5/0.75/false) persisted as the newest `swarm_consensus` ledger record, and both run-async and the supervisor tick refuse dispatch while it is not approved. `debate`, `ensemble` and `coding_worktree` now build Alpha's exact semantic decompositions: debate is the pro/con/evidence trio feeding one judge; ensemble is three independently-angled solution drafts feeding one evaluator; coding_worktree is spec → two isolated implementation worktrees → tests over both → one integration pass, with the declared worktree paths (`.worktrees/backend-impl`, `frontend-impl`, `testing-suite`) travelling in the plan document — the worker's own cwd policy remains the enforcement boundary. `read_fanout` and `critical_path_split` still fail visibly because they change how the decomposer sizes work, not just the graph shape. The cost response is a labelled static heuristic, with token/tool usage unmeasured. Phoenix limits this route to 64 tasks, 512-byte item titles and 16 KiB goals; it rejects missing active bots. Goal, task plan, and swarm are persisted through separate repository operations; a partial failure can leave a planning goal/task graph, and the response/log identifies the recovery goal — `GET /api/swarms/recovery` now inventories those partial creates (planning goals with a task graph and no bound swarm) and `POST /api/swarms/recovery/{goal_id}` finishes the binding from the persisted graph (`register`) or cancels the goal (`discard`, refused while a swarm is bound), journaled either way. Swarm list/detail projections resolve the owner-scoped goal and task graph through the injected repository. `GET /api/swarms/{id}` now returns Alpha's plan document at the top level — `swarm_id`, `status`, `goal`/`objective`, `mode`, the `tasks` map in `SwarmTaskNode` shape (`task_id`, `objective`, `state`, `assigned_worker`, `dependencies`, `attempts`, `max_attempts`, `priority`, `parent_task_id`, `model_override`, `duration_seconds`, `token_usage`, `result_summary`, `error_message`, `started_at`/`completed_at`, and the declared `acceptance_criteria` with an `acceptance_status` that stays `unverified` until a gate records a verdict) — plus `progress` and `metrics` (team assignment counts, declared-acceptance counts and the measured telemetry). Phoenix's previous projection is nested under `data`, and the aggregate that used to occupy the top-level `tasks` key moves to `task_summary` with its shape unchanged. Keys Phoenix has no measurement for (`tool_calls`, `evidence`, `capability_tags`, worktree and lease fields) are omitted rather than defaulted, and `worker_type` is reported only once a bot has claimed the task, because Alpha's `ephemeral` default would tell the UI that no bot name is expected for work a bot is supposed to claim. The task set is the swarm's own assignment relation once execution has started (so a task added to the goal later cannot appear in a swarm that never claimed it) and the planning goal's graph before that. `GET /api/swarms/{id}/metrics` returns Alpha's document over owner-scoped records — `progress`, `acceptance`, `telemetry` (serial-collapse detection from recorded `started_at`/`completed_at` intervals and the result-completion ratio, with `unknown` when nothing is measurable), message count/topics, event count — and reports the configured budget with `usage_measured: false` rather than a used-versus-limit ratio, naming the Alpha signals that stay unported (`budget_pressure`, `loop_indicator`, `tool_instability`, `information_gain`, `coordination_overhead`, `deliberation`). `GET /api/swarms/{id}/events` returns Alpha's ordered bare array carrying both Alpha's `sequence`/`event_type`/`timestamp` and Phoenix's `seq`/`kind`/`created_at`; `/events/stream` is real SSE (named frames, a terminal `event: end`, a 60 s default and 300 s maximum window, a 500 ms poll) instead of the JSON body it previously returned. Repository errors propagate rather than becoming empty values. `POST /api/swarms/{id}/run-async` accepts Alpha's bodyless request, owner-scopes the lookup, activates its planning goal, records a durable launch receipt (carrying the operator policy verdict), and starts it through the existing task worker; it returns unavailable when that worker is disabled, refuses when the operator policy engine denies `swarm.run` for the goal (runtime policy enforcement at the dispatch site), and concurrent launch acknowledgements require confirmation that the persisted swarm is running. Continuous supervision is now implemented as the real supervisor tick: `POST /api/swarms/{id}/step` runs Alpha's `coordinator.step` precedence against the durable goal/task graph — lease recovery through the storage layer's expired-claim requeue, the `max_consecutive_failures` budget gate that cancels live tasks and moves the swarm to `budget_exhausted`, the watchdog straggler report (threshold 2.5× the larger of the measured completed mean and Alpha's declared 15 s default) with bounded speculative racing: a straggler past 2× the threshold, with attempts remaining and `auto_replan` enabled, is requeued so the worker pool can claim a second attempt while the first worker is still live — the first terminal result wins because the loser's completion is fenced by its stale lease (Alpha's backup keeps the original lease alive and runs a second worker under the same task id; Phoenix's lease fence makes that a requeue, and the difference is disclosed in the tick response and the checkpoint journal), Alpha's deterministic auto-replan (a failed task stays failed as an audit record; a durable `Repair: …` task carries the objective with the failure attached, dependents are redirected, the replan budget is the count of live repair rows, and each decision is journalled to the swarm checkpoint stream), blocked-dependency detection, terminal aggregation (goal and swarm move to completed/failed/partial_success with a bounded per-task result roll-up), and the ready queue the agent task worker claims through lease-fenced operations — the tick never dispatches model work itself, and says so. `POST /api/swarms/supervise` sweeps every running swarm once with the same tick; there is no internal background loop, and wiring that endpoint to a scheduled job is how supervision becomes continuous. `/api/swarms/{id}/expand` and `/replan` now perform Alpha's validated mid-flight expansion: whole-candidate in-memory validation (duplicate ids, unknown parent, objective bounds, max_tasks budget, the 64-task ceiling, cycle detection) before any write, Alpha's revision fence mapped to the task count the caller read, incremental task inserts plus dependency redirects, aggregator coupling into the plan's synthesis/gather node, and a swarm checkpoint event per expansion; Alpha's atomic plan-document rewrite is not available mid-flight (Phoenix's plan application refuses once tasks exist), so the executable truth is the task table and the audit trail is the checkpoint stream. Restart recovery is now ported: `GET /api/swarms/restart-recovery` is the bounded scan of restart-stalled swarms (running swarms whose every running task's lease has expired and whose row has not moved within a 120 s horizon — evidence-based from durable records, no process-start clock consulted) plus fenced launch receipts (a run-async receipt left `launching` past 60 s whose swarm never started is journalled as an unknown outcome and never auto-retried, matching the APEX fence); `POST /api/swarms/{id}/restart-recovery/resume` requeues running tasks lease-free and flips the swarm back to running (nothing a dead process held can fence the next attempt — Alpha's resume invariant), and `.../abandon` cancels it with a named reason, both admin-gated and journaled. Remaining incomplete: continuous in-process supervision without a scheduler (the restart-recovery scan, the supervisor sweep and the executive sweep are all scheduler-driven endpoints). |
| Groups, teams, workforce and company operations | SurrealDB workforce/group repositories, `phoenix-swarm`, Phoenix groups/workforce/teams API | Partial; `phoenix-tools::group_chat` now exposes owner-scoped rooms, durable transcripts, append-only voting events, policy-backed speaker modes, and canonical claim records to agents. `phoenix-tools::bot_work_journal` stores owner-scoped journal projections and immutable append events in the capability ledger, with secret/reasoning rejection and a paginated blocker roll-up. Runtime verification and broader group ownership migration, notification delivery, automatic agent scheduling, claim lease/recovery, task transitions, and telemetry parity remain open. Alpha's five-route coordination contract (snapshot, claim take/renew, release, reclaim, reconcile) is now served by `routes/group_coordination.rs` on the owner-scoped SurrealDB capability ledger; see the implementation status below for its evidence gaps. |
| Schedules and automations | `phoenix-scheduler`, `phoenix-cron`, `phoenix-automations` | Existing Phoenix automation routes are bridged for scheduled-task basics; blueprint operations need parity review |
| Workflows | `phoenix-durable-*`, `phoenix-recipes`, Phoenix workflow API | Durable Phoenix workflow API exists; Alpha dynamic workflow and lifecycle contracts need comparison |
| APEX/autonomy sessions | `phoenix-orchestrator`, `phoenix-proactive`, `phoenix-supervisor`, `phoenix-api::routes::apex`, shared SurrealDB capability ledger | Session, goal, approval, steering, acceptance, cycle, and run-dispatch routes are implemented with owner-scoped durable records. A stale `starting` dispatch with no durable run is fenced as an unknown outcome after 60 seconds and journalled atomically; it is never automatically retried. Admins may explicitly replan after acknowledging possible side effects, and that acknowledgement is retained in history. The APEX executive loop is now a durable port of Alpha's `apex/executive.py`: `POST /api/apex/sessions/{id}/cycle` runs the model-free decision pass — load (with the run reconciliation that fences stale dispatches and lands linked-run state), the policy gate (the session's frozen contract snapshot must still hash to its recorded digest, or the cycle refuses with `policy_drift` rather than silently adopting new policy), the deterministic `select_decision` in Alpha's precedence (profile off → terminal → paused → parked → estop → `max_tool_calls` budget → acceptance verdict with Alpha's exact coverage rule → mission presence → dispatch state), and the apply step that parks blocked sessions behind real `apex_approval` records (pause, an already-parked session, the replan limit and policy drift write nothing or no approval, matching Alpha's measured-cycle rule), completes only through the acceptance gate, recovers an acceptance failure or a failed run by clearing the dead linkage and bumping `usage.replans` (bounded by the frozen `max_replans`; the limit reached parks with `replan_limit_exhausted`), emits `cycle.awaiting_verification` for healthy evidence-waiting (which deliberately does not park, because Phoenix's acceptance route requires an active session), and records every other decision via `cycle.decision_recorded`. The one execution the cycle performs is dispatch admission for `autonomous`/`apex_max` profiles: the exact durable claim, run start, and running/failed transitions the operator route performs, including the steered mission constraints in the run input; `assist` and `off` profiles record the dispatch decision for an operator instead. The checkpoint increments `cycle_count` only for cycles that decided something. `POST /api/apex/executive/sweep` runs one bounded pass (50 sessions) over every non-terminal, non-paused session; there is no internal background loop, and scheduling that endpoint is how the executive becomes continuous. Runtime policy enforcement is now live at the dispatch site: `dispatch_session` consults the operator's policy engine (`apex.session.dispatch`) before the run is admitted — a `deny` refuses with the policy's reason, and the verdict (`allow`/`approval`) is carried on the claimed session body and the response, so an operator policy is enforced at the exact side-effect site rather than only at the HTTP evaluate route. Fleet admission is enforced at the same site: the durable APEX mode must be enabled and the emergency stop clear (`admits_work` in the status projection now reports this enforced check rather than a hardcoded false), and the fleet gate names which condition refused. `/api/apex/policy` reports the wired policy sites (executive cycle, dispatch admission, acceptance gate, fleet admission) and names what is still missing (workflow-wide enforcement beyond dispatch, and Alpha's invariant probes are partial). Two recorded reason-word differences from Alpha: `acceptance_refusal` separates a malformed acceptance report (parked) from healthy evidence-waiting (not parked, because parking would dead-end the acceptance gate), and `run_failed` names a failed linked run as a recovery source. Remaining incomplete: a continuously running in-process executive (the sweep is scheduler-driven), policy enforcement at every runtime side effect beyond swarm run and APEX dispatch, and Alpha's invariant probes are partial. Source is unverified |
| Completion contracts and gates | `phoenix-api::routes::parity::completion`, shared SurrealDB capability ledger | A durable scope/contract/task/gate/dispatch/finalization API is implemented. Finalization is gated by task verification and gate approval; Alpha check integrations, host dispatch execution, and some recovery/reconciliation behavior remain partial. Source is unverified |
| Harness Lab / self-improvement | `phoenix-harness`, `phoenix-learning`, `phoenix-evolution`, `phoenix-skill-evolution` | Related capabilities exist, but Alpha's run/candidate/promotion lifecycle is not the same API |
| Commands | `phoenix-brain::CommandCatalog` and CLI command registry | Phoenix catalog list/category/search and prompt-backed execution are exposed. List/search report handler availability and executability; listing includes Alpha-compatible `total`/`executable` counts. Successful execution returns canonical command name, category, arguments, executed/handler flags, and thread/message/run identifiers; execution rejects a disabled catalog. Review-gated commands return `approval_required` with `executed:false` and explicitly report that approve-and-resume is unavailable. Auto-trigger rules, lifecycle-rule discovery, and phase-default dispatch share one Rust registry. Registered Alpha rules still dispatch through Phoenix's authenticated catalog path; native intent handlers, trusted approval/resume dispatch, full Alpha lifecycle semantics, and system handlers remain incomplete |
| Policy engine and approval requests | `phoenix-api::routes::policy`, primary-datastore `kv` | Route behavior implemented and exercised against the configured datastore in the API test harness. It is not yet wired into the shared runtime policy enforcement for every side effect |
| Unified execution mode and cognitive plan mode | `phoenix-api::routes::plan_mode` | Ported: durable `work|code.normal|plan` mode with read-back verification, the eight-dimension evaluation, gated dispatch, and the plan gap interview. Verification commands and non-direct dispatch subsystems remain unported (see below) |
| War room operator surface | `phoenix-api::routes::war_rooms`, `phoenix-storage::war_rooms`, `phoenix-storage-surrealdb::war_room_repository` | Routes now use the injected repository; SurrealDB is the primary runtime repository when selected, with an idempotent legacy SQLite copy that preserves the source. Quorum and storage errors are handled. Ownership remains installation-local and full Alpha strategy/dispatch behavior remains unported. Source is not build-verified; not parity complete |
| Run feedback | `phoenix-api::routes::threads`, conversation repository | Ported: one-rating-per-run upsert, run-scoped delete, and the run-scoped read `GET /api/runs/{run_id}/feedback` |
| Provider catalog, credentials and model discovery | `phoenix-config` provider catalog/profiles, `phoenix-models`, `phoenix-secrets`, `/api/models`, `routes/models.rs`, `routes/parity/surfaces.rs`, `routes/operations.rs` | `GET /api/models/providers` returns the shared frontend's catalog-array shape from configurable metadata or the bundled Alpha catalog, merged with owner-scoped SurrealDB provider state; credential values are only masked. `GET /api/models` exposes Alpha's `models` and reasoning-vocabulary fields alongside Phoenix's previous `data` envelope, and includes owner-scoped saved model metadata; `GET /api/models/{model_id}` reads those same saved records. Saved entries report `runtime_applied: false` (they are not globally installed) and disclose whether request-scoped execution is available. Thread runs can build a caller-local router from the caller's decrypted SurrealDB credential using an enabled operator provider, a Phoenix provider profile, a catalog-declared OpenAI-compatible adapter, or a custom OpenAI-compatible endpoint. The configure contract accepts Alpha's `api_key_env` indirection (the environment name is stored; its value is never stored) and arbitrary validated endpoint headers (encrypted in the owner-scoped credential vault; only normalized header names are returned). Missing environment values are reflected as unconfigured and fail request-scoped execution. Dynamic endpoints are revalidated through the egress policy immediately before use, DNS answers are pinned, and redirects are disabled. The local router retains usage, metrics, capture redaction, and breaker state. OAuth-only provider auth, arbitrary provider protocols, Alpha's free-gateway selection/cooldown router, and end-to-end provider execution verification remain open. This source is uncompiled and untested. |
| Multimodal speech, OCR and image generation | `phoenix-tools::audio`, `phoenix-tools::vision`, `phoenix-tools::ocr`, `phoenix-models::ImageRequest`, `/api/multimodal/*` | Configured OpenAI-compatible TTS/STT use bounded audio clients; OCR accepts bounded frontend multipart images and walks Alpha's tier chain: T1 the configured vision model → T2 keyless (an honest `skipped_no_provider` row — no keyless OCR provider ships) → T3 the local engines (`phoenix_tools::ocr`): RapidOCR recorded as the in-process Python skip it is, then the system `tesseract` binary (`tools.ocr_tesseract_binary` overrides the path; an empty value disables the engine) as a bounded subprocess — 60 s timeout budget, 1 MiB output cap, staged temp file removed afterwards. The first engine producing non-empty text wins and carries the failed engines' rows; both retryable and deterministic failures advance the walk; when no engine ran the tier is skipped with one honest `not_installed` row, and when engines ran and all failed it is exhausted with the full attempt list. An unconfigured vision model no longer blocks extraction: the local tier serves it, and every response carries the `attempts` walk. Image generation calls the configured Phoenix image model and returns Alpha's URL/base64 response shape. Owner-scoped execution state and journal events use the SurrealDB capability ledger; history list/detail/event routes are available. Only metadata, text/prompt lengths and result sizes are persisted, not uploaded media or generated payloads. The realtime socket now provides authenticated PCM push-to-talk plus configurable energy endpointing through the configured STT client, and the wake-word session and local fallback chain are ported. Wake-word: `phoenix_tools::wake_word::WakeWordSession` is a frame-exact port of Alpha's `multimodal/wakeword.py` — scored PCM16 frames with Alpha's threshold/latch/window semantics (a wake fires at score ≥ threshold and latches until the score drops, so the STT handoff runs exactly once per wake), Alpha's honest arm statuses (`not_configured` without a scorer, `ready` once configured but never `armed` until frames flow), corrupt-frame rejection that the session survives, and an awake-handoff error that does not kill it. The scorer itself is the operator's HTTP endpoint (`tools.realtime_voice.wake_word_endpoint`, accepting base64 PCM16 and returning `{score}`) — Phoenix cannot embed Alpha's in-process openWakeWord Python model, so this is the injected-scorer seam with a real engine behind it; the socket wires `arm`/`disarm`/per-frame scoring and emits `wake`/`wake_transcript`/`wake_error` events with Alpha's fields. The speech fallback chain is Alpha's tier walk: T1 the configured endpoint → T2 keyless (an honest `skipped_no_provider` row — no keyless STT ships) → T3 a locally hosted gateway (`tools.realtime_voice.stt_local_endpoint`, the Phoenix counterpart of Alpha's in-process faster-whisper tier); both retryable and deterministic failures advance, every hop is an `{tier, engine, error, detail, retryable}` attempt row carried on the transcript event, and the capability rows name the chain. Source-only and unverified |
| Channels, notifications and peer connectivity | `phoenix-channels`, `phoenix-a2a`, Phoenix peer routes | Partial. `GET /api/channels/providers` matches the frontend catalog envelope; Telegram/Discord/Slack `{values}` writes and generic `/api/credentials/submit` encrypt secrets with AES-256-GCM in the caller's owner-scoped SurrealDB ledger. Credential requests are now owner-scoped there as well; old ownerless requests remain available only to the local operator. Alpha's full IM provider table now lives in the catalog — Telegram, Slack, Discord, Feishu, DingTalk, WeChat, WeCom and Buzz, each with Alpha's credential fields, auth mode, connectable/unavailable-reason reporting, and a connection status that follows the newest redeemed binding. `POST /api/channels/{provider}/connect` mints a binding code with Alpha's 600-second TTL, per-provider five-pending cap, Telegram deep-link URL, and instruction wording; `POST /api/channels/{provider}/redeem` is the adapter-side seam that redeems a code into a durable owner-scoped `channel_connection` record (consumed exactly once, owner-fenced, expiry-checked); `GET /api/channels/connections` lists them in Alpha's shape, and DELETE revokes a real binding before falling back to disabling runtime configuration. `POST /api/channels/{provider}/activate` builds and registers the live adapter from the stored credentials without a restart — the credential-decryption primitive finally has its runtime consumer. Delivery: Feishu (tenant token + IM v1 send), DingTalk (custom-robot webhook with optional HMAC-SHA256 signing) and WeCom (webhook key) have real bounded outbound transports in `phoenix_channels::relay`; WeChat and Buzz register, report health, and refuse delivery with the named missing transport (personal WeChat has no official bot API; Alpha's Buzz relay protocol is unspecified here). MCP/Lark/model-provider configuration validates vault references, but runtime consumers do not yet resolve them. Webhook/email remain catalogued without credential forms. A signed webhook inbound now flushes the outbox after queueing its reply: nothing else in the process called `flush_outbox`, so a queued reply was never delivered. Channel bindings and the delivery outbox are still the SQLite `Store` surface and there is no long-poll inbound worker for Telegram/Discord/Slack, which is why the next step for this family is a channel repository on the primary engine before an inbound loop is layered on it. Runtime verification of the new transports is still required. Peer APIs and the authenticated WebSocket are registered, with runtime verification still required. Source-written and unverified. |
| Durable MCP tasks | `phoenix-mcp::tasks` defines normalized states, request validation, ordinary submit/status/cancel tool drivers, a leased retrying worker, and service settings. `phoenix-tools` intercepts only explicitly configured submit tools after normal tool authorization, stamps authenticated owner/thread/run/call identity, and routes remote calls through MCP trust and spend controls. Phoenix startup composes the worker only with SurrealDB and enabled server task contracts; authenticated owner-scoped list/detail/cancel-request routes use the same SurrealDB repository. Terminal task changes and already-terminal submissions write a stable owner-scoped inbox notice atomically; an Agent adapter dispatches and observes a deterministic thread-bound notification run with retry/dead-letter handling. `[server].max_in_flight_runs` now bounds accepted run starts; capacity refusals are recognized and deferred without consuming the delivery retry budget. | Partial and unverified. Source implementation now includes the Alpha-style Agent notification lifecycle, bounded retry, durable exponential capacity backoff, and stable run identity across observation cycles. SurrealDB integration coverage was added but neither compiled nor run; deployment behavior and restart recovery remain unverified. The SQLite compatibility repository fails closed; enabling the worker with SQLite is rejected at startup. |
| Arena, capability mesh and enterprise panels | `phoenix-harness`, `phoenix-evals`, `phoenix-orchestrator`, `phoenix-api::routes::arena`, `capability_mesh`, and parity arena routes | Capability-mesh composition, routing, and team paths are registered against Phoenix's capability repository; repository failures now return API errors instead of fabricated empty results. Arena has durable run/config/profile paths but remains only a partial behavioral port. |

### Route inventory evidence

The source-only route inventory currently parses 962 Alpha routes and finds all
962 represented by registered Phoenix Axum routes, including the authenticated
peer WebSocket. This is a route-registration result only; it does not prove
matching request methods, authorization, response envelopes, durable side
effects, runtime workers, or provider integrations. The frontend path inventory
currently finds 333 distinct request paths: 320 pass through unchanged and 13
use a declared relay translation. It finds no unserved paths after normalizing
query-string templates and the finite prospective-memory and swarm action
unions. Run `node scripts/alpha_frontend_gap.mjs --json` and
`node apps/frontend/scripts/phoenix-coverage.mjs --json` from the repository
root to refresh those read-only source inventories. Behavioral parity remains
tracked in this document and `ALPHA_FEATURE_PARITY.md`.

### Custom-agent profiles

The Alpha `/api/agents` management surface now uses the owner-scoped workforce
`BotRepository` for new custom profiles, so these agents can be selected by the
existing AgentRunner and persist through the selected primary repository (SurrealDB
in Surreal mode). The existing built-in role list remains in the `data` response;
the custom profile list is exposed additively as `agents` for the shared Alpha UI.
Create accepts Alpha's `soul` field and Phoenix's existing `prompt` alias. Model
selection is checked against configured IDs/aliases. Tool groups/tools, skills,
named subagent allowlists, temperature, max output tokens and reasoning effort are
stored in the durable profile and the supported restrictions/settings are applied
by AgentRunner. Empty tool/skill/subagent allowlists are preserved as deny-all.
Per-model thinking behavior is explicit: configure `supports_thinking = true` and
`when_thinking_enabled = { extra_body = { ... } }` on the selected model; optional
`when_thinking_disabled` uses the same shape. The runner fails visibly if a profile
requests enabled thinking on a model that does not declare support or lacks a
configured behavior (unless a reasoning-effort request already supplies that mode).
Delete archives the profile, retaining its history and stable name reservation.

```toml
[[models]]
id = "deepseek-reasoning"
provider = "openai-compatible"
model = "deepseek/deepseek-v3.2"
supports_thinking = true
when_thinking_enabled = { extra_body = { thinking = { type = "enabled" } } }
```

Legacy `agent_definition` capability-ledger records are still readable and editable
through their compatibility path; they are intentionally not silently migrated or
made runtime-active. Profile and model configuration changes are source-only and
unverified because the active instruction is to write code without compiling or
running tests. These routes must remain marked partial until the old-profile
migration story and API/runtime tests are complete.

## Frontend route audit baseline

Every backend family written in this session now has a named frontend surface and
client; the per-family wiring map (component, client module, routes called, and
what stays outside the browser by design) is in
[`FRONTEND_SURFACE_WIRING.md`](FRONTEND_SURFACE_WIRING.md). All of it is
source-only: no frontend build was run.

The source-only route inventory was refreshed on 2026-10-29 with
`node scripts/alpha_frontend_gap.mjs --write-ledger`: 962 Alpha method/path pairs,
1,452 Phoenix route registrations and 962 direct or explicitly mapped Alpha route
matches, with zero syntax-level pending routes in the 2026-10-29 static source scan.
The scanner now sees `WS /api/peer-network/ws`; its handler checks a peer bearer before
upgrade and acknowledges only after the shared persistence handler succeeds. This
source has not been compiled or exercised. Route registration coverage is not behavioral
parity; the transport gaps and their limits are in
[`PENDING_ENDPOINTS.md`](PENDING_ENDPOINTS.md).

Follow-up source review confirmed additional peer-network behavior gaps even on
paths counted as registered. Current source now has Alpha-shaped card/status
responses, remote pairing ingress/egress, SurrealDB-backed invite lifecycle,
installation identity, HTTP delivery with WebSocket fallback, UDP discovery,
GitHub rendezvous, and durable pairing throttling. A source-only automatic peer-turn
path now checks active pairing, separate blocked-peer state, and explicit auto-reply
consent before an actionable message can create a bounded run. New SurrealDB peer
bearers use AES-256-GCM bound to owner and peer identity; legacy plaintext rows upgrade
conditionally on read when `PHOENIX_CREDENTIAL_KEY` is configured. Optional mDNS
publishing and browsing now share the UDP/GitHub card sanitization and SurrealDB
discovery persistence path; it is disabled unless both `peer_network.enabled` and
`peer_network.mdns_enabled` are true. Durable claim/recovery, runtime verification,
Alpha interoperability, race/recovery behavior, and complete legacy bearer conversion
remain open. Invite URI creation/redemption and the SurrealDB monotonic replay
watermark are now implemented in source but unverified. New two-server coverage is authored but uncompiled and
unrun. The detailed current-state matrix is in
[`PENDING_ENDPOINTS.md`](PENDING_ENDPOINTS.md). These are behavioral gaps and do
not change the route-shape metric above.

On 2026-10-29, `node apps/frontend/scripts/phoenix-coverage.mjs --json` found
333 distinct frontend request paths: 320 classified as wired, 13 as translated,
and none as unavailable. `node scripts/alpha_frontend_gap.mjs --json` found 962
Alpha method/path route signatures and no syntax-level pending signatures in
Phoenix. Both are static source inventories. They do not prove method behavior,
response-shape equivalence, authorization, persistence, provider availability,
background worker lifecycle, or runtime integration. Keep that distinction in
reports; the older 2026-10-28 336-path count is superseded.

Examples of confirmed contract gaps or non-equivalent APIs:

- Alpha's APEX lifecycle has a durable Phoenix counterpart under
  `/api/apex/sessions/*`, `/api/apex/goals/*`, and `/api/apex/approvals`; it is
  not equivalent to Alpha's continuously supervised executive and policy
  enforcement. Phoenix dispatches through its normal AgentRunner, but automatic
  recovery of a process crash between claiming a dispatch and recording its run
  remains a gap.
- Alpha's `/api/completion/*` scope lifecycle has a dedicated Phoenix state
  machine in `routes/parity/completion.rs`, rather than only the project
  completion check. Check execution integrations, confirmed host dispatch, and
  restart reconciliation need parity work and verification before calling it
  fully equivalent.
- Alpha's thread-scoped `/api/threads/{thread_id}/subagent-batches/*` lifecycle
  differs from Phoenix's older `/api/subagents/batches/*` SQLite compatibility
  surface. Phoenix now has owner-scoped thread routes backed by the SurrealDB
  capability ledger, with run dispatch, control, retry, export, and a process-local
  worker. This remains a partial port. Phoenix now also registers a first-party
  `batch_task` plugin tool on the normal agent ToolRegistry. It requires runtime-stamped
  owner, thread, and provider call identity, validates the owner-scoped bot profile and
  parent thread, persists through the same SurrealDB capability-ledger transaction as
  the HTTP API, derives a stable idempotency key from run and call IDs, and wakes the
  batch recovery loop after submission. New request fingerprints include specialist
  identity while legacy fingerprints match only when the stored profile also matches.
  These changes are source implemented but still require compilation and runtime
  verification. The capability ledger persists record updates and
  journal events transactionally with optimistic version checks, so those storage
  guarantees are present. Batch concurrency now inherits the validated
  `delegation.max_concurrent_children` ceiling, accepts a lower per-batch limit,
  and persists that choice; cancelling runs continue to occupy a slot until terminal.
  The API also accepts an optional owner/thread-scoped idempotency key, rejects key reuse with a
  different request fingerprint, and returns the original batch after a duplicate or insert race.
  Batch submissions now also preserve optional stable item keys and acceptance criteria,
  accept Alpha's `max_running_items` alias, and admit unfinished work through a configurable
  `max_live_items` scheduling window. Alpha-style items may omit `label`; Phoenix uses their
  stable key as the display label. Existing clients remain compatible because these fields
  are optional; omitted item keys
  resolve to Phoenix-generated stable item IDs. Acceptance criteria are validation-checked
  and stored separately from execution status, with an aggregate 256 KiB batch bound.
  Batch list/detail responses retain Alpha-compatible `total_items` and per-status counts
  while omitting every item prompt/result; the paginated item route omits result bodies
  by default and accepts `include_result=true`.
  Completed output is stored up to `delegation.batch_max_result_chars` (default 100,000
  characters), with a `result_preview` bounded by `delegation.batch_result_preview_chars`
  (default 2,000) and explicit `result_truncated` metadata. The bounded result is also
  available in the JSONL export.
  Phoenix currently returns `unverified`
  after a successful run because it has no batch evidence evaluator; it never reports
  acceptance success without evaluation.
  `PhoenixToolContext` exposes authenticated owner/thread/run/call identity to context-aware
  plugins, and the first-party tool now submits through the shared durable batch path.
  A supplied `subagent_type` now resolves against the caller's owner-scoped SurrealDB bot
  roster, rejects missing or unavailable profiles, wakes sleeping profiles through the
  lifecycle repository, and specializes each child run with the profile's identity, model,
  prompt focus, toolset restrictions, preset step ceiling, and restrictive budget. Host
  tools and permissions remain authoritative. The selected profile name is persisted on
  the batch for subsequent worker dispatch. Alpha's richer hierarchical executor remains
  unported; crash recovery across the claim-to-run-creation window also needs additional
  reconciliation.
  Phoenix starts a process-local worker when a batch is created or observed, with a
  128-worker host cap, and a periodic startup recovery service scans SurrealDB's active
  batch states across owners through a dedicated internal, paginated ledger operation.
  Each recovered worker immediately re-scopes reads and writes to the record owner. The
  additive `0077_capability_recovery_index` migration accelerates that scan and can be reversed
  without touching records. Transient HTTP/storage failures retry with capped backoff;
  permanent missing/authorization errors terminate the worker. Operator retry
  resets the attempt counter while retaining prior result, acceptance, timing, and
  execution identifiers in the item attempt history. Cancelling a pending item now
  marks its acceptance state `not_evaluated` instead of leaving a stale `pending` verdict.
  Stale `leased` items whose deterministic run ID has no durable run record now return
  to `pending` up to `delegation.batch_max_attempts` (default 3, validated 1–10). Each
  expired attempt is retained in the batch record and the `batch_runs_reconciled`
  journal event; exhausted leases become `failed`. Existing durable run records are
  reconciled instead of relaunched, avoiding duplicate execution of a live child. Old
  batch records without `max_attempts` use the current configured default; the addition
  is backward-compatible and needs no data migration. Source tests were added but
  have not been compiled or run. Remaining batch gaps include Alpha's richer
  hierarchical executor, first-party tool integration, and file/test evidence evaluation.
  List and item routes reject limits outside Alpha's 1–100 and 1–500 ranges, and JSONL
  exports use a batch-specific filename after validating header-safe ID characters.
  Thread lists query an owner-scoped SurrealDB `thread_id` projection before applying
  the requested limit, so batches in unrelated threads cannot crowd the page out.
  Migration `0076` backfills that projection from the canonical JSON payload and its
  down migration removes only the projection and index.
  These contract and storage improvements do not establish execution parity. Do not
  treat route registration as behavior parity.
- Phoenix command search/categories use its actual merged `CommandCatalog`.
  Prompt-backed entries execute via the persisted AgentRunner turn after
  authentication, `Threads:Execute`, and owner-scoped thread validation.
  Review-gated entries return conflict. `/api/commands/auto-trigger` now accepts
  Alpha's request/response contract and applies its nine default lifecycle intent
  rules. `/api/commands/lifecycle-rules` now lists those trigger rules and keeps
  Phoenix's legacy state transitions under a separate `state_transitions` field.
  Explicit slash commands use Phoenix's normal command executor;
  natural-language matches with `auto_execute=true` now dispatch their selected
  command plus the original prompt through that same executor. The result is
  explicit when a catalog entry has no Rust handler, and thread authorization is
  still enforced by the regular execution path. `/api/commands/phase-transition`
  accepts Alpha's `phase`/`details`/`context` contract and dispatches the
  selected default command through Phoenix's permission-checked command path;
  absent handlers and dispatch failures are reported explicitly. The previous
  Phoenix `from`/`to` state-transition request remains supported as a
  compatibility path.
- Alpha's system command handlers are now native Phoenix handlers in
  `crates/hosts/phoenix-api/src/routes/command_handlers.rs`, merged into the catalog
  the `/api/commands/*` routes serve and dispatched from `POST
  /api/commands/execute` with Alpha's two-token spellings (`/skill create`)
  normalised to the colon forms. Each keeps Alpha's
  `status`/`command`/`output`/`data`/`autonomous_directives` body contract over
  HTTP 200, and each runs against Phoenix's own subsystems: `/skill:create`,
  `/skill:list` and `/skill:test` through the `phoenix_skills` library (create
  honours an `overwrite` context flag through the library's optimistic sha256
  update; test checks file presence, frontmatter name agreement, container path
  and a credential-redaction sweep); `/loop:start|pause|resume` refuse by name
  like Alpha's retirement with Phoenix's real loop surfaces named;
  `/loop:status` and `/goal:status` read the durable goal-loop repository (one
  goal by id, or a thread's loops with a `thread_id` context; with neither the
  refusal says so rather than reporting owner-wide emptiness); `/goal create`
  records a real durable goal loop (a recorded difference: Alpha creates no
  record, Phoenix's goal store is dispatched work, so `created_goal_record` is
  true); `/goal:decompose` and `/boost` run the plan-mode deterministic
  eight-dimension planner; `/subagent:spawn` writes a durable spawn contract to
  the SurrealDB capability ledger plus a managed-subagent row, and
  `/subagent:list` merges both sources; `/doctor` probes configuration, models,
  skills, datastore health, the capability ledger and running workers, derived
  to `ready`/`degraded`/`not_ready` with `unknown` never counting as a pass;
  `/compact` performs the same durable compaction as the thread compact route
  when a `thread_id` context is supplied and refuses like Alpha without one;
  `/security-review` runs in-process probes (credential redaction, shell/sandbox
  posture, write containment, authentication) with a fail-closed `secure`
  verdict and its unrun probes disclosed; `/security audit` renders the live
  posture including the estop state; `/mode` shares the plan-mode routes' durable
  mode store, read-back verification and administrator gate; `/learn` and `/moa`
  port Alpha's authoring and aggregator prompts; `/usage` reads the owner-scoped
  usage ledger; `/schedule` validates a 5-field cron or `every Nm|Nh|Nd` interval
  exactly and creates a durable scheduled job with an immediate first run (a
  `dry_run` context previews without persisting); `/grill-me` runs one bounded
  auxiliary model turn and returns its text verbatim; `/teamwork-preview`
  composes the roster, group rooms and swarm records read-only with disclosures;
  `/self-heal` diagnoses estop and repair-handoff state and names the real
  repair endpoints. Source-only and unverified: not compiled or exercised.
  Remaining gaps: Alpha's SkillScan secret/override rules are replaced by
  Phoenix's central redactor (disclosed per check), `/skill:test` cannot run
  Alpha's container-path resolution semantics, the retired `/loop:*` store is
  not readable here (Alpha still projects its retired records), and the
  autonomous-engine intent handlers behind Alpha's natural-language triggers
  remain partial.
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
  `POST /api/threads/{thread_id}/runs`, `/runs/wait`, and `/runs/stream`. The
  stream relay preserves the selected `assistant_id` and
  `config.configurable.model_name`; Rust resolves named bot profiles from the
  caller's owner-scoped roster and uses the normal `specialize_for_bot` path.
  `lead_agent` and `default` select the base agent. A per-run model must resolve
  to a configured model with an enabled provider and is applied to a runner clone,
  so concurrent turns retain the server default. The synchronous and streaming
  handlers accept `model` or `context.model_name`; unsupported context keys and
  unknown or blank assistant names fail explicitly. All run paths share the same
  bounded input normalization. The frontend relay preserves explicitly supplied
  assistant/model values for backend validation rather than silently dropping
  malformed or blank selections. Per-run options now ride the run itself: the
  handlers accept Alpha's `config.configurable` envelope and the flat spellings
  the relay forwards, and apply the reasoning-effort override and the
  `autonomous` delegation switch to a runner clone, so concurrent turns keep the
  server defaults. `autonomous` can only narrow: it enables delegation for the
  run only when the operator already set `orchestrator.enable_subagents`, so a
  request can never widen host capability. The effort ladder Phoenix advertises
  is now the four levels its model layer can express plus `none` (which clears a
  configured effort for the run); `xhigh` and `max` are no longer offered
  because nothing in this build can send them, and an unknown level is refused
  by name instead of being ignored. Options this build cannot honour are refused
  explicitly — per-run `is_plan_mode`, Alpha's replay `checkpoint`/`metadata`
  fork, the preferred-subagent selectors and the subagent concurrency ceilings —
  while the frontend relay still drops the ones the composer sends today so a
  normal chat is not turned into a refusal; that boundary is documented in
  `lib/phoenix/rules.ts`. Focused source tests are authored but not compiled or
  run.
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
- Group coordination: **implemented in source, not verified** in
  `crates/hosts/phoenix-api/src/routes/group_coordination.rs`, which serves Alpha's
  five-route contract: `GET /api/groups/{name}/coordination` (activity, claims
  and conflicts in one read), `POST /api/groups/{name}/coordination/claims`
  (take or renew), `.../coordination/claims/{claim_id}/release`,
  `.../coordination/claims/{claim_id}/reclaim` and
  `POST /api/groups/{name}/reconcile`. Claims are durable records in the
  owner-scoped SurrealDB capability ledger (`group_coordination_claim`) with a
  per-claim append-only journal, so this adds no second SQLite surface; roster,
  presence and the room event journal still come from the group repository. The
  ledger being absent answers 503 instead of reporting a quiet room. Reads require
  `Threads:Read` and claim decisions require `Threads:Write`; records are
  partitioned by the authenticated owner.
  Activity and health are reported as two separate axes, and `crashed` is only
  reported when a bot (or an operator) recorded that presence status: Phoenix has
  no crash detector and no per-bot heartbeat threshold, so a silent bot reads
  `unknown` with evidence source `absent`, never `offline`. `reconcile` moves a
  crashed holder's live claims to `orphaned`, journals the decision in both the
  claim ledger and the room event journal, and posts one system announcement;
  the receipt carries Alpha's `process_gone` key (always empty — Phoenix has no
  process-liveness evidence) and reports `announced` as the orphan count when the
  announcement lands, `0` plus a reason when it fails. `reclaim` requires *both*
  an orphaned claim and a holder whose presence still reads `crashed`, and
  answers 409 otherwise; it allows handing a claim back to its own holder (Alpha's
  store permits a restarted agent to reclaim its own work), clears the orphan
  bookkeeping it reactivates (the hand-off stays in the claim's `reclaims`
  history and the journal), keeps the recorded run id when the request does not
  supply a new one, and resets the lease to the 120 s default as Alpha does.
  Release accepts the holder, `supervisor`, or `operator` — the shared frontend
  defaults `holder` to `supervisor` — works from any recorded state (an operator
  may decline an orphaned claim), and a forced release is reported as the
  operator's rather than the holder's. Claim subjects are normalised before they
  are stored: path kinds (`file`, `dir`, `artifact`) collapse `./a.py`, Windows
  separators and trailing slashes into one spelling, so two agents claiming one
  file meet in the conflict board instead of slipping past each other; a subject
  that normalises to nothing is refused. Alpha's flood ceilings are enforced on
  the create path (400 live claims per room, 25 per holder, Alpha's wording),
  counted over the newest 500 ledger records, so a truncated page makes that gate
  best-effort. A renewal targets only a *live* claim with the same holder, kind
  and subject — never an expired or orphaned one, which is what keeps an orphaned
  claim from being reactivated around the reclaim gate — and keeps the recorded
  detail and run id the renewal does not resupply. Conflicts are computed
  pairwise like Alpha's `detect_soft_conflicts`: two live claims from different
  holders whose subjects overlap, where a `dir` claim covers the subjects beneath
  it in both directions, different kinds render as `mixed`, and a conflict is
  `reclaimable` only when a holder recorded a crash. Claim TTLs (1-3600 s,
  default 120) are projected as `expired` on read and reconciled on the next
  write.
  Two recorded differences from Alpha remain in this family: holder names keep
  Phoenix's case-preserving bot identity rather than Alpha's lower-casing, and
  claim-sourced activity evidence reports `evidence.source = "claim"`, which is
  outside Alpha's five-source vocabulary because Phoenix has no run-store read
  wired into this board (the frontend renders the word verbatim).
  Remaining gaps: inherited and rule-matched effective membership is not resolved,
  so `direct_count` equals `effective_count` unless a claim holder is no longer a
  member; the room read pages the newest 500 ledger records for the owner before
  filtering to the room, and `claims_truncated` reports when that page was full;
  no TTL sweeper or released-claim compactor runs, so lapsed records persist in
  the ledger; and Alpha's run-store evidence, per-agent heartbeat thresholds and
  crash detector are not ported. This family supersedes the earlier
  `GET /coordination` handler, which returned only the legacy group claim rows.
  The legacy `/claims` routes are unchanged and still use the group repository;
  `DELETE /claims/{claim_id}` now performs a real release, having previously
  called the repository's opposite transition while answering `released: true`.
  The extraction also removed the duplicate route registrations the interim state
  carried: the old `groups.rs` handlers answered the same five paths with the
  legacy claim rows, which would have failed at Axum router build once the new
  module was mounted.
- Run-message inspection: **implemented, not yet verified** at
  `GET /api/threads/{thread_id}/runs/{run_id}/messages`, with run/thread and
  owner checks and sequence fields.
- Existing-run streaming: **implemented, not yet verified** for GET and POST
  at `/api/threads/{thread_id}/runs/{run_id}/stream`, using the durable run
  event journal after owner/thread validation. POST supports interrupt and
  bounded wait; Alpha rollback remains unavailable without checkpoint restore.
- Swarm read surface: **contract implemented, not yet verified** at
  `GET /api/swarms/{swarm_id}`, `.../metrics`, `.../events` and
  `.../events/stream`. The shared UI's swarm board reads the plan and its task
  map from the detail route, the measured telemetry from `/metrics`, and the
  audit log from `/events`; all four previously answered a different shape
  (`{data, members, tasks}` with an aggregate under `tasks`, a flat metrics blob
  with no `telemetry`, and — for the `events/stream` path — a plain JSON body
  that an SSE reader can only interpret as an empty stream). They now emit
  Alpha's shapes over the owner-scoped repositories. Two deliberate,
  documented contract changes: the top-level `tasks` key is the task map and the
  old aggregate moved to `task_summary`, and `/events` returns a bare array
  instead of `{data: [...]}`. The measured telemetry is a subset of Alpha's
  (serial collapse and result completion); budget, loop, tool-instability,
  information-gain, coordination-overhead and deliberation signals are listed as
  unported rather than reported as clean, and the message count names its
  source — the configured agent-message repository is bound to one owner at
  process start, so a multi-owner installation reports only that binding's
  rows. The SSE handler polls the durable
  journal every 500 ms (Alpha polls an in-process bus at 250 ms), closes on a
  terminal verdict with `event: end`, and closes silently when its observation
  window expires so the client re-reads instead of assuming completion. The
  remaining non-owner-scoped SQLite reads in this module (`/leader`,
  `/incidents`, `/memory`, `/governor/status`) were not changed and stay an
  audit item. Source-authored tests cover the pure projections
  (interval overlap, completion ratio, task shape, event naming) and the
  existing API test was updated to the moved aggregate; none of it has been
  compiled or run.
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
  `crates/hosts/phoenix-api/src/routes/policy.rs` (7 routes).
  `POST /api/policy/evaluate` evaluates operator policies before the built-in
  fail-closed table and reports the rule that decided. Policies and approval
  requests are durable JSON documents in the primary datastore's `kv` area,
  scoped to the account that owns them, so one account's policy cannot
  auto-approve another account's action. These route tests do not establish
  integration with every runtime side effect or policy enforcement point.
- Unified execution mode and cognitive plan mode: **route implementation present** in
  `crates/hosts/phoenix-api/src/routes/plan_mode.rs` (6 routes). The mode is stored in
  the primary datastore and is only reported as `persisted` after it has been
  read back. The planner is a deterministic port of Alpha's eight-dimension
  evaluator, including the swarm-benefit estimator and its refusal wording. Two
  deliberate differences from Alpha are recorded here: `verification_command`
  is `null` rather than an inferred command (Phoenix cannot know the target
  project's test runner), and a paradigm whose Phoenix execution subsystem is
  not wired runs as one labelled single-agent fallback with
  `details.degraded = true` instead of claiming the subsystem ran.
- War room operator surface: **partially ported** in
  `crates/hosts/phoenix-api/src/routes/war_rooms.rs`. Runtime reads and writes use the
  SurrealDB repository when SurrealDB is configured. Existing SQLite rooms and
  contributions are copied idempotently on startup and left in place. The new
  SurrealDB records are installation-local (`owner_id = "local"`), so per-user
  access control and Alpha's complete strategy/dispatch orchestration are not
  implemented. Reverting to SQLite will not include records created after the
  copy; back up both stores before changing engines. No automatic reverse export
  exists. This code has not been compiled or integration-tested.
- Run feedback: **route implementation present** in `crates/hosts/phoenix-api/src/routes/threads.rs` (3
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
- Supervision fleet: **partially ported** in
  `crates/hosts/phoenix-api/src/routes/supervision.rs`. Owner-scoped SurrealDB heartbeat records,
  lease evaluation, three-beat frozen-progress detection, anomaly reads, and recovery-request
  audit records are present. Recent beats are bounded in each worker snapshot; registration,
  anomaly changes and recovery requests are journalled. Phoenix does not ship an out-of-band worker process, restart
  runner, checkpoint replacement mechanism, or parent-child worker registry; recovery and
  adoption routes therefore report requests/no-op outcomes honestly. Source-only, unverified.
- Historical route syntax inventory: an earlier source snapshot found 962 Alpha
  method/path rows, 1,448 Phoenix registrations and 36 pending routes. The current
  2026-10-29 scan reports 1,452 Phoenix registrations and zero pending Alpha routes;
  see the current baseline above. The frontend has help text but no dedicated
  browser-stream WebSocket client. These are syntax counts only. The ledger uses `registered`
  to distinguish route presence from verified behavior, auth, response
  contract, SurrealDB persistence, and lifecycle integration.
- Historical verification from an earlier source snapshot (not the current worktree):
  `cargo check -p phoenix-api` was clean; the then-current tests passed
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
| Alpha backend (method, path) pairs | Historical generated matrix: **927 / 958 direct matches**, plus 31 gateway aliases; the current source scanner reports 962 / 962 route shapes covered | [`ALPHA_FULL_SURFACE_MATRIX.md`](ALPHA_FULL_SURFACE_MATRIX.md), [`PENDING_ENDPOINTS.md`](PENDING_ENDPOINTS.md) |

The older full-surface matrix records **927 direct + 31 aliases = 958 / 958**. The current
route scanner's input inventory has 962 method/path pairs; do not combine the two snapshots
as if they were generated from the same inputs. The 31 aliases in the older matrix are
served by nesting the real command router (7) and a wildcard 307 redirect to canonical
enterprise routes (24). See [`PENDING_ENDPOINTS.md`](PENDING_ENDPOINTS.md) and
[`ALPHA_FULL_SURFACE_MATRIX.md`](ALPHA_FULL_SURFACE_MATRIX.md). Alpha's 31
`/api/gateway/*` double-mounts are aliases of existing handlers, not extra capability. The per-path evidence is
generated from code in [`ALPHA_FRONTEND_PARITY_MATRIX.md`](ALPHA_FRONTEND_PARITY_MATRIX.md);
the execution record, including what was *not* run, is
[`ALPHA_PARITY_VERIFICATION.md`](ALPHA_PARITY_VERIFICATION.md).

All capabilities added for this pass persist through one durable, owner-scoped contract
(`phoenix-storage::capability_ledger`, SurrealDB tables `capability_doc` /
`capability_doc_event`) rather than a second store. Architecture, schema, reversible
migrations, recovery procedure and the Windows build/run/debug recipe are in
[`CAPABILITY_LEDGER.md`](CAPABILITY_LEDGER.md).

### Fully wired

| Capability | Route module | Notes |
|---|---|---|
| Completion scopes: contract, tasks, gates, dispatches, finalization | `routes/parity/completion.rs` | guarded state machine; finalization refuses while a gate or task is open |
| Project autonomy: perpetual loop, meta-compiler, self-config, RSI, AVO | `routes/parity/projects.rs` | durable state + history; perpetual goal creation now matches Alpha's goal object, enforces title/description/priority bounds, verifies the owner-scoped project, and atomically writes the goal plus event to the SurrealDB capability ledger. Status returns the frontend telemetry, active/all goals, discovered task projection and latest consolidation; heartbeat returns Alpha's fields and explicitly reports no task execution or continuous supervision. Heartbeat state and audit event now commit atomically under a `running` state guard. Empty-body discovery projects open project goals into distinct durable candidate task objects with `source_goal_id`, idempotently, and adds candidate IDs to the active perpetual goal's subtasks; it does not mutate the source project goal or invent Alpha's hardcoded synthetic engineering tasks. Project goals have no priority field, so candidates use neutral priority 5. Perpetual consolidation, meta-compiler revisions/benchmarks/promotions/rollback, self-config infer/tune, RSI cycles and AVO iterations use atomic record-plus-event writes; an empty discovery scan appends its scan event without mutating the record. Compile/infer/RSI generation remain state-only, and the perpetual lifecycle is not a continuously supervised loop. API tests are authored but not run |
| Project shared memory | `routes/projects.rs`, `routes/agent_memory.rs`, `phoenix-memory::ConsolidationService` | `GET /api/projects/{id}/memory` now projects owner-scoped project state, recent decisions, held locks, constitution hash, actor briefs, and project-scope memory count from Phoenix's durable project records. `POST .../memory/compact` plans and applies the mounted consolidation plugin within the owner+project memory scope; it no longer prunes workspace-wide records or hides persistence errors. Phoenix has no project transcript store or mention queue: transcript digest and transcript compaction remain unavailable and the response marks transcript compaction false. Written, not compiled or tested |
| Harness: bundles, candidates, promotions, active pointer, run controls, experience library | `routes/parity/harness.rs` | Experience list/detail follow the frontend wire shapes, support Alpha's filters and report staleness with redaction. Maintenance is administrator-only and analysis-only by default; applying uses optimistic versions and SurrealDB record-plus-event writes, marks entries stale/superseded without deleting them, and refuses stale plans or a scan at the 500-record cap. Supersede links update both records; each record/event pair is atomic, but the two-record sequence is not one transaction. A second-write failure is reported as `partial` and leaves the superseded record's forward pointer available for reconciliation against the keeper's reverse `supersedes` list. Fields are additive JSON in the existing capability ledger, so this slice requires no schema migration or data copy. The list includes `total_complete` because the ledger has no continuation cursor. Source-only; tests are authored but not run. |
| `/api/scheduled-tasks` | `routes/parity/scheduled.rs` | compatibility over the existing durable `ScheduledJobRepository`; trigger claims the occurrence instead of duplicating it |
| Company board/attendance/KPIs, arena | `routes/parity/office.rs` | board moves journalled; arena snapshots profiles at run start |
| Operator surfaces: jobs, missions, MCP config, mods, group runs, provider config, peers, scenarios, anomalies, run artifact archive | `routes/parity/surfaces.rs` | Provider configure accepts the existing frontend's `api_key`, encrypts it in the owner-scoped SurrealDB credential vault, and stores only the reference; explicit `api_key: null` clears the saved reference and mask while leaving the encrypted vault record available for audit/history. It also accepts an owner-validated `credential_ref`, a validated `api_key_env` name (its value stays in the process environment), and extra endpoint headers encrypted in the same vault (only normalized, sorted header names are exposed). Request fields are validated before secret writes, model metadata is bounded, and Phoenix's egress policy screens HTTPS remote endpoints including DNS answers or permits explicit loopback `kind=local`. Dynamic provider calls repeat endpoint validation, pin current DNS answers, and reject redirects. Model removal preserves the provider; provider removal writes an inactive tombstone. Provider settings do not globally hot-reload `ModelRouter`; request-scoped model construction uses the saved owner credential without mutating shared runtime configuration. Retained encrypted vault records are not purged by provider removal. Credential submission's pending-request transition is best-effort after vault storage. Source-only; tests authored, not run. |
| Group claim reclaim | `routes/groups.rs` | repaired: release + re-claim instead of release-only |
| Peer network: pairing, trust, conversations, messages, transcripts, agent card | `routes/parity/peer_network.rs`, `routes/parity/peer_delivery.rs`, `routes/parity/peer_discovery.rs`, `routes/parity/peer_invite.rs`, `routes/parity/peer_pairing_throttle.rs`, `routes/parity/peer_github.rs` | SurrealDB peer identities and pairing credentials; authenticated HTTP/WebSocket ingress; bounded HTTP delivery with WebSocket fallback; on-demand Alpha-compatible UDP and a lifecycle-managed UDP responder; optional opt-in DNS-SD publication/browsing; Alpha connection-string invite mint/redeem and durable SurrealDB replay watermark; bounded GitHub card discovery; card validation, paired-endpoint protection, and durable roster/cache writes; live adapter counters/status; durable two-tier pairing throttle; GitHub card publishing; and a drafted opt-in auto-reply path that checks active pairing and operator policy before dispatch. Outbound delivery honours `peer_network.enabled` like the ingress routes already do: with the switch off, a send writes a `not_attempted` delivery outcome and a conversation journal entry saying nothing was transmitted, and the persisted message stays in the local transcript — no peer receipt is fabricated. Source-only, uncompiled and unverified; mDNS interoperability, replay race/recovery behavior, claim-expiry/recovery, card signing, complete legacy-bearer conversion, and end-to-end agent-turn behavior remain incomplete. |
| Intelligence cockpit: state, mode, capabilities, inventory, experts, journal, replay, regressions, snapshots, investigations, paging, health, difficulty | `routes/parity/intelligence.rs` | projections over ledger state and the existing expert catalog |
| Autonomy sentinel: derived signals, reports, escalations | `routes/parity/autonomy.rs` | each run derives signals from overdue jobs, failed/blocked records and undrained queues |
| Mission lifecycle: detail, guarded transitions, threads, artifacts, observations, acceptance of record | `routes/parity/missions_ext.rs` | completion requires every acceptance criterion to be met |
| Evolution: candidates, benchmark-gated promotion, rollback, update intent | `routes/parity/evolution_ext.rs` | gate requires a recorded benchmark; update lifecycle is recorded, not executed |
| Company operations: org pause/resume, digest, work discovery, production line, kanban sync, channels, attendance pulse/heal/roll-call | `routes/parity/company_ops.rs` | extends the same board/attendance records `office.rs` serves; `check-and-heal` really drops stale presence |
| Alpha goal contracts: owner-wide listing, objective creation/detail, versioned plan creation/approval, attempt creation/transitions | `routes/parity/goals_ext.rs`, `routes/parity/surfaces.rs` | Alpha response shapes and strict request fields; owner-scoped SurrealDB ledger; `runs` RBAC enforced and PATs rejected; native per-goal acceptance contracts remain available via `?goal_id=`. API test authored, not run |
| `/api/jobs` background command jobs | `routes/parity/surfaces.rs`, `background_jobs.rs`, `phoenix-tools::ToolRegistry` | writes owner-scoped SurrealDB state and events, requires a human admin session for submission, enforces `security.allow_shell=true`, a supported `security.process_sandbox` mode, and `tools.shell_allowlist`, bounds both queued and concurrent work, invokes the existing managed process tools, and supports owner-scoped cancellation; process start returns a managed session ID immediately so cancellation can terminate an active child. Supports literal argv arrays and restricted quoted strings. Explicit env overrides stay in memory and are redacted from captured output. The dispatcher orders queued jobs `critical`, `high`, `normal`, then `low`, preserving FIFO within each priority. **Written, uncompiled, unverified; restart recovery and separate stdout/stderr remain incomplete** |
| Automatic test verification | `phoenix-tools::test_runner`, `routes/subagent_batches.rs` | `auto_test_and_repair` is exposed only when operator shell execution is enabled and a workspace is configured. It accepts only cwd and a bounded timeout, detects fixed Python pytest, Node npm/pnpm, Cargo, or Go argv commands whose executable is already allowlisted, and runs them under the same workspace jail, write-intent audit, configured sandbox, output cap, and timeout process termination as shell execution. Remote environments are refused because their adapter does not provide a trusted exit code. The durable subagent acceptance evaluator accepts only the exact test-suite criterion and a unique, correlated, completed Phoenix receipt with argv execution, exit code 0, zero failures, and untruncated output; measured failures become not-met, while skips, timeouts, malformed or ambiguous receipts stay unverified. Source-only; not compiled or exercised. |
| Model discovery, free-provider probe, local health | `routes/models.rs`, `routes/parity/surfaces.rs`, `routes/parity/free_router.rs`, `phoenix-models::ModelRouter` | Existing `/api/models/discovery` uses live adapters. The shared frontend's bodyless `POST /api/models/free/probe` now probes only enabled keyless providers, persists per-owner results in the SurrealDB capability ledger, and returns probe/model counts and errors; its discovery outcomes also feed the durable free-router state as inconclusive marks (a failed probe never proves the chat path is dead). `/api/models/local/health` performs a bounded, no-proxy, no-redirect GET to `{base_url}/models`, accepts loopback hosts only, caps the response at 1 MiB and returns actual model IDs. The Alpha free-router core is now ported in `routes/parity/free_router.rs`: `GET /api/models/free/router` reports tri-state chat health, exponential cooldowns (15 s base, 600 s ceiling, deterministic ±20% jitter — Alpha draws uniform random jitter; Phoenix hashes provider/failure/clock over the same interval so the curve stays testable), the ranked eligible candidates (targeted provider, then health, then configured order, skipping cooldowns), and sync staleness; `POST /api/models/free/chat` is the routed chat with honest per-attempt marks — success resets health and cooldown, failure grows the cooldown, and the three Alpha unavailability reasons are preserved (all cooling down with the earliest retry, model offered nowhere, no discovery yet). `POST /api/models/free/sync` is the daily sync worker entry: forced discovery for every configured keyless provider with inconclusive probe marks and a durable `last_sync_at` stamp; no internal scheduler runs it, so a durable scheduled job makes it daily. Router state persists in the owner-scoped `free_router_state` ledger record, so cooldowns survive restarts; Alpha's provider list comes from `config.yaml -> free_gateways`, Phoenix's from its enabled keyless providers, in configuration order. `GET /api/models/free/catalog` now overlays the router's measured health onto the probe history and reports the real `eligible_candidates`. Recorded differences: the routed chat is a direct OpenAI-compatible POST per gateway (Alpha routes through its provider layer with per-attempt cancellation; Phoenix has no cancel event), the jitter is deterministic rather than random, and the router state is owner-scoped rather than installation-wide. Source-authored router unit tests; no runtime verification. The complete provider credential lifecycle remains partial. |

`GET /api/models/free/catalog` returns merged owner-scoped probe history, with configured but unmeasured keyless providers represented as unknown. Its `refresh=true` and `probe=true` query flags reuse the live probe path. Probe results are bounded to 32 configured providers, eight concurrent requests with a 10-second per-provider timeout, and 100 model IDs per provider. The durable free-router state (`routes/parity/free_router.rs`) overlays measured chat health, cooldowns and the ranked `eligible_candidates` onto that history: `GET /api/models/free/router` is the router's own view, `POST /api/models/free/chat` is the routed chat with honest failover marks, and `POST /api/models/free/sync` is the daily-sync worker entry that a durable scheduled job drives.

### Partial — route serves, behaviour does not

| Capability | Gap |
|---|---|
| Multimodal realtime voice | Authenticated WebSocket is wired at the existing `/api/multimodal/voice` path, preserving the HTTP status response. Push-to-talk STT and bounded energy endpointing use the configured OpenAI-compatible endpoint and `[tools.realtime_voice]` controls. Wake-word recognition is ported as a scored-frame session (`phoenix_tools::wake_word`) against an operator-hosted scorer endpoint — `arm`/`disarm`/per-frame scoring/wake latch with Alpha's honesty rules; the T3 speech tier is a locally hosted gateway (`stt_local_endpoint`) rather than Alpha's in-process faster-whisper. OCR's local tier is ported as the system tesseract binary (`phoenix_tools::ocr`) with RapidOCR recorded as the in-process Python skip it is; Alpha's engine set differs only in that RapidOCR never runs here. Source-only; not compiled or exercised yet |
| Alpha live browser stream | Phoenix now registers authenticated `WS /api/threads/{thread_id}/browser/stream`, reuses the owner/thread-scoped CDP browser used by `browser_navigate`, and supports JSON/base64 or binary JPEG frames plus bounded click/move/down/up/wheel/key/text/navigate/history controls. Thread ownership and WebSocket Origin are checked; arbitrary CDP and script execution are not exposed. This closes the backend route gap. Phoenix frontend still has no route-specific socket client/frame UI in `apps/frontend/src`, so frontend-to-backend live-view integration remains open. Source-only and unverified. |
| Model discovery / free probe / local health | The provider discovery APIs use live adapters. `POST /api/models/free/probe` now actively checks enabled keyless providers and durably records owner-scoped results. Local health performs a bounded loopback-only OpenAI-compatible `/models` probe with redirects and proxies disabled. The separate Alpha keyless catalog, eligibility/cooldown router, daily sync worker and complete provider credential lifecycle remain unported; source-only and unverified. |
| Mission, evolution-ledger, peer-event, scenario and anomaly lists | durable read surfaces; the producers that would append to them (engines, peers, supervisor) are not wired to these collections |
| `/api/apex/{id}` | alias of `/api/apex/sessions/{id}` (same handler, same ledger record) |
| Background jobs | execution is in-process and queued work is bounded to 32 jobs per configured concurrent run slot; the queue is not recovered after server restart. The priority dispatcher orders jobs waiting for active slots by `critical`, `high`, `normal`, then `low`, with FIFO ties. A job already admitted to an active slot is not preempted. The UI's single command string is tokenized to literal argv and shell operators/substitution are rejected; Alpha's literal argv-array form is supported. Explicit env overrides are passed outside tool JSON/transcripts, are not stored in SurrealDB, and are redacted from captured output. Captured stdout/stderr share an 800 KiB budget because the managed tool contract does not expose separate streams. Windows process polling has a minimum tool yield, so short timeout precision needs runtime verification |

### Not verified

The modules added after the last successful `cargo check` were not compiled, and no test
or runtime probe was executed. Treat them as **written, unverified code** until the
commands in `ALPHA_PARITY_VERIFICATION.md` §5 are run.
