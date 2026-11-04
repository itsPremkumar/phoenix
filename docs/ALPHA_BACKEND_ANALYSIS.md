# Alpha backend analysis for Phoenix

**Assessment date:** 2026-10-18  
**Reference:** local Alpha checkout at `C:\Users\PREM KUMAR\Videos\alpha`.  
**Purpose:** map backend responsibilities and identify the order and proof needed to build a Phoenix backend with meaningful functional parity.

## Summary

Alpha is not one agent library behind a chat route. Its FastAPI Gateway owns the exposed backend surface and embeds the agent runtime. The Gateway's `RunManager` is the sole owner of run lifecycle. Browser, desktop and messaging entry points converge on backend services. Persistence, model/provider abstraction, tools, memory, teams/subagents, protocols, extensions, scheduler and operations form a broad set of subsystems.

Alpha's production-readiness inventory is deliberately conservative. Durable chat runs, lease/orphan recovery, scheduler dispatch, durable MCP tasks, authentication/thread ownership, run history and health/readiness are marked implemented with explicit remaining release gates. Swarm execution, acceptance/verification, goal control, and several learning/workflow features are partial or unverified. Phoenix should port measured contracts and user-visible behavior, not copy every experimental module or treat directory presence as proof.

Phoenix currently has a useful Rust foundation and a real model/tool turn path, but is not yet a complete backend. Its schema contains significantly more entities than the exposed and implemented application workflows. The critical gaps are authentication and owner scoping, transactional lifecycle/event writes, resumable recovery, task/goal orchestration, complete provider behavior and usage accounting, SSE reconnect/replay and browser integration, safety policy coverage, and production operations.

## Alpha backend shape

### Process and lifecycle ownership

Alpha's repo guidance describes a four-service deployment: Nginx ingress, FastAPI Gateway, Next.js frontend, and optional provisioner. Gateway owns the embedded runtime. IM channel adapters and A2A converge on backend services. Desktop starts/uses the Gateway rather than becoming another run owner. The scheduler decides when work starts but dispatches through the same run lifecycle.

Core implementation evidence includes:

- `backend/app/gateway/` for FastAPI composition, auth/authz, configuration, lifespan and routers.
- `backend/packages/harness/alpha/runtime/runs/` for run lifecycle, worker, event stream and recovery.
- `backend/app/channels/` for external messaging adapters.
- `backend/packages/harness/alpha/persistence/` and subsystem-specific stores for durable state.
- `backend/packages/harness/alpha/models/`, `tools/`, `sandbox/`, `memory/`, `mcp/`, `skills/`, `subagents/`, and `orchestrator/` for backend capabilities.
- `docs/PRODUCTION_READINESS_INVENTORY.md` for the current conservative status of major production claims.

### API surface and trust boundary

The Gateway router tree contains routes for runs, threads, auth, models, tools, memory, goals/tasks, teams/swarm, A2A, MCP, skills, settings, notifications, and operations. This is a capability map, not evidence that every operation is fully implemented. Alpha's `@require_permission` patterns and thread ownership checks enforce server-side access. The backend guidance says authenticated principal ownership must be stamped into the run and carried through background execution; body-supplied context is not authority.

Important contract principles from Alpha's source guidance and inventory:

- One `RunManager` owns run transitions and event history.
- Event stream frames have bounded replay and reconnect semantics; dropped live events must be disclosed rather than silently omitted.
- Completion is not verification. Acceptance criteria need measured, run-correlated evidence.
- Missing, unavailable, disabled, denied and empty are separate states.
- A local JSON journal or in-process lock is not cross-process exactly-once behavior.
- Tool and extension execution are consequential; declarations are not permission grants.

### Subsystem assessment

| Subsystem | Alpha evidence and behavior | Status in Alpha inventory | Phoenix target / key gate |
|---|---|---|---|
| Gateway and API | `backend/app/gateway/`, many routers, authentication, authorization, config, health and readiness | Broad real surface; every route still needs contract/security audit | Axum API with versioned schemas, consistent error mapping, request limits, auth and ownership before non-loopback exposure |
| Runs and events | `runtime/runs/RunManager`, worker, run store, event journal and Gateway run routes | Durable lifecycle implemented; multi-worker/release recovery gates remain | Single Rust lifecycle owner; transactional transitions plus append-only ordered events, replay/live stream, cancellation and restart recovery |
| Threads and messages | thread routes, owner checks, persisted conversation history and context assembly | Implemented as part of Gateway behavior; API-wide matrix still requested | Owner-scoped CRUD, bounded pagination, atomic turn admission and context windowing |
| Providers/models | `alpha.models`, Gateway models router, catalogs, capability and routing logic | Broad capability; live catalogs are point-in-time and provider gaps are explicit | Adapter contract, exact provider error/usage/stream handling, explicit fallback, tested capabilities and secrets handling |
| Tools and sandbox | `alpha.tools`, `alpha.sandbox`, Gateway tools, shell/filesystem/Git and other integration code | Each tool's side-effect contract varies | Typed args/results, capability policy, workspace containment, approvals for consequential actions, timeout/output limits, audit and per-tool verification |
| Goals/tasks/scheduling | goal/task contracts, workflow/mission systems and scheduler | Scheduled dispatch implemented; APEX/continuation partial; legacy loop retired | Durable goal/task tree, valid transitions, dependency DAG, bounded queue, leases, idempotency, cancellation, explicit acceptance evidence |
| Subagents/swarm | subagents, teams, swarm execution, per-thread tools/identity | Partial; measured live activity does not by itself establish accepted correct work | Persisted specialist config, budget/concurrency caps, identity separation, result provenance, synthesis and failure propagation |
| Memory and knowledge | memory, knowledge, reasoning bank, retrieval, persistence | Mixed; some components partial/process-local | Scoped memory with provenance, retention and privacy; retrieval quality tests; no global leakage |
| MCP/A2A/extensions/skills | protocol and plugin modules, Gateway routers, durable MCP task service | Durable MCP task contract; extensions are trusted operator code; other integration status varies | Protocol conformance, remote task leases, cancellation/idempotency, extension trust boundary and explicit capabilities |
| Auth/config/secrets | Gateway auth/authz, owner admission, configuration and secret handling | Authentication and thread ownership implemented; full auth matrix remains a gap | Phoenix must add identities/owners before multi-user or network use; configuration validation, secret redaction and rotation |
| Observability/recovery | ops routes, health/readiness, tracing, diagnostic and Windows recovery code | Health/readiness implemented; runbooks/alerts and some supervision remain gaps | Structured logs/traces/metrics, correlation IDs, readiness probes, graceful shutdown and restart drills |
| Frontends/channels | Next.js browser; Electron desktop; Feishu/Slack/Telegram/Discord/DingTalk channel adapters | Multiple entry points exist; connector-specific reliability differs | Keep one Rust lifecycle owner; channel adapters authenticate/normalize then submit through common API/service interfaces |

## Phoenix backend current state

### Implemented foundations

- Cargo workspace with crates for core types, runtime, agent, orchestration, models, tools, memory, skills, MCP, A2A, storage, security, observability, API and CLI.
- SQLite schema for threads, messages, runs, events, tasks, goals, memory, usage, tool audit, approvals, artifacts, checkpoints, skills and key/value storage.
- Persisted goal/task routes for goal create/list/detail/state, task create/list/state, dependency list/replace, and task event history. Storage validates goal scope, dependency cycles and task/goal transitions, and gates readiness on dependency success. Bounded scheduler claims use expiring worker-owned leases, heartbeat renewal, worker fencing, retry budgets, expired-lease recovery, and atomic evidence-recording completion. Evidence is caller-supplied and not independently verified. The task table's incorrect `goal_id -> runs.id` relation was migrated and legacy task/dependency data is tested for preservation.
- Axum endpoints for health, models, tools, threads, messages, run lookup, per-thread run history, bounded run-event history, provider usage, task queues, and goal/task lifecycle.
- Rust `AgentRunner` owns the persisted user/model/tool/assistant turn and calls a configured model router.
- Workspace-scoped filesystem tools with path containment checks: read tools always, `fs_write` when writes are enabled, and an explicitly allowlisted, argv-only `shell_exec` behind two config opt-ins.
- Run lifecycle/event persistence, provider usage journaling with atomic run aggregates, message history limits and focused execution tests.
- Loopback-oriented server defaults, a local HTML run inspector with per-run usage, a task review queue with operator accept/reject decisions, and running-task stop controls.

Latest verification: `cargo test --workspace --quiet` passed (180 tests, 0 failures, including doc tests) and `cargo check --workspace` passed; formatting checks passed for changed crates, and the served inline UI script passed Node syntax validation. Run cancellation, orphaned-run recovery, SQLite health, usage folding, budget exhaustion, and task review/resolve have regression tests, and local HTTP smoke checks passed. Live providers, an application-specific task evidence collector, worker restart proof, multi-user authorization and Alpha parity remain unverified.

### Material gaps (do not claim as complete)

1. **Authentication and ownership:** current tables/routes do not establish user principals or owner-scoped reads/writes. Loopback default reduces exposure but is not a substitute for auth when network access is enabled.
2. **Atomic run journal:** lifecycle state changes and event insertion need transaction boundaries, unique per-run event sequence enforcement and crash-safe semantics.
3. **Recovery:** startup reconciles runs interrupted by a prior process (non-terminal runs become failed/cancelled with a `run.recovered` event, covered by a regression test). Checkpoint resume, idempotent side-effect proof and cross-process failure injection remain.
4. **Goal/task execution:** persisted goals, tasks and validated dependency DAGs exist. A bounded claim/lease/retry scheduler, fenced success/failure, task event history, task-run links, and goal-scoped task cancellation exist. `TaskScheduler::run_worker` supplies polling, bounded execution, lease renewal, shutdown, retry and verifier-gated completion; it polls cancellation requests, stops the executor, and records cancellation without retrying. Phoenix now ports Alpha's acceptance report semantics and bounded test-report/artifact-digest collectors; unmeasured/unsupported tasks park in `verifying`. Run-level cancellation, review/resolve APIs, the browser review queue and running-task stop controls exist. An application evidence collector, per-task budget propagation, approval waits, process-restart lease proof and full source parity remain.
5. **Model behavior:** provider support, real streaming, usage/cost persistence with run aggregates and enforced run budgets exist. Hard deadlines, retry/rate-limit policy, capability truth, a conformance suite and complete adapters remain.
6. **Tool safety:** path-jailed read/write tools and an explicitly allowlisted argv-only shell exist behind config opt-ins, and discovery hides unapproved tools. Interactive approvals, a process sandbox, and browser/network/artifact tools remain.
7. **API contract:** pagination, request limits, versioning, idempotency keys, structured errors, SSE reconnect/replay and OpenAPI/client generation need definition.
8. **Memory:** basic keyword retrieval exists; semantic/hybrid retrieval, privacy scopes, provenance, retention and quality evaluation need work.
9. **Operations:** health is minimal. Add readiness by dependency, graceful shutdown, telemetry, diagnostics, backups/migration drills, Windows install and recovery.
10. **UI integration:** existing static inspector is not the Alpha Next.js frontend. Port its interface after stable backend contracts exist and make it consume live Phoenix state.

## Recommended backend build order

### Stage A — secure resource and transaction foundations

Add user/local-operator identity and owner columns/relations; scope thread, run, event, goal, task, memory, approval and artifact queries. Keep local-only operation explicit. Add transactional repository methods for run create + event, state transition + event, and message/run linkage. Enforce event sequence uniqueness and clear retention/redaction rules.

**Exit evidence:** API tests prove cross-owner access is rejected; migrations upgrade a populated old database; concurrent writers produce ordered unique events; malformed/oversized inputs fail safely.

### Stage B — durable run lifecycle and streaming

Define persisted states/transitions, lease owner/expiry, heartbeat, checkpoint schema/version, cancellation and resume semantics. Use one authoritative run service in Rust. Build SSE with event IDs, bounded replay, keepalive, client reconnect and disclosed gaps. Define idempotency behavior for duplicate user submissions and tool operations.

**Exit evidence:** kill/restart and database/provider failure-injection tests show no false completion, duplicate side effect, or silent event loss.

### Stage C — task and goal orchestration

Continue from the implemented goal/task CRUD, DAG validation, bounded claims, leases, worker fencing, retry budget, expired-lease recovery, task event history, explicit task dispatch, lease-loss cancellation, run/task cancellation, review/resolve queue, and run budgets. Add owner-scoped authorization, autonomous polling, planner/decomposer, deadlines, per-task budget propagation, approvals and independent evidence verification linked to the exact run/task.

**Exit evidence:** deterministic scheduler tests, bounded parallelism tests, restart recovery tests, dependency/cycle tests and a real model-driven task with verified artifact/test evidence.

### Stage D — provider and tool completeness

Document each supported provider/tool and establish contract fixtures for request serialization, tool calls, streaming chunks, usage, errors, rate limits, cancellation and timeouts. Add approval/policy gates to consequential tools before enabling them. Build capability metadata from verified provider evidence, never model-name assumptions.

**Exit evidence:** provider conformance suite and per-tool sandbox/security tests; no hidden fallback or fabricated usage.

### Stage E — memory, protocol and integration parity

Add scoped memory operations, provenance, expiry and retrieval evaluation; then durable MCP task handling, skills, A2A, extensions and messaging connectors in priority order from Alpha's measured inventory. Keep remote operation behind auth, policy and resource caps.

**Exit evidence:** contract tests per protocol/integration, authorization matrix, data retention tests, and failure/retry/idempotency checks.

### Stage F — production operations and frontend

Add readiness, metrics, tracing, diagnostics, backups/migration docs, graceful shutdown, Windows lifecycle scripts and deployment profiles. Port Alpha's Next.js/React/TypeScript UI against stable Phoenix contracts, including event replay, run inspector, models, tools, settings, goals and history.

**Exit evidence:** real UI workflows against Phoenix, Windows setup/recovery check, dependency outages and measured resource limits.

## Immediate priority

Before adding more tools, close the service ownership boundary: owner-scoped persistence and an atomic run/event transaction. Today loopback-only behavior is a useful local-development boundary, but enabling LAN, desktop multi-user, channels or remote integrations without backend identity and authorization would create an unsafe resource surface. After that, prioritize durable run recovery and event streaming, then the goal/task scheduler.

## Evidence sources

- Alpha root `AGENTS.md` and `backend/AGENTS.md` for topology and lifecycle ownership.
- Alpha `backend/app/gateway/routers/` and `backend/packages/harness/alpha/` for source layout and route families.
- Alpha `docs/PRODUCTION_READINESS_INVENTORY.md` for implemented/partial/unverified distinctions.
- Phoenix `crates/hosts/phoenix-api/src/lib.rs`, `crates/plugins/agents/phoenix-agent/src/lib.rs`, `crates/phoenix-storage/src/store.rs`, `crates/platform/security/phoenix-security/`, and `migrations/0001_init.sql` for present functionality.
- Phoenix workspace verification cited above; it does not establish Alpha parity or cover the remaining operational gaps.
