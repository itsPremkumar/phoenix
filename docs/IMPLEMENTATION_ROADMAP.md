# Phoenix implementation roadmap

This roadmap follows the root prompt `PHOENIX — alpha from pyton to rust.txt`. A phase advances only when implementation and evidence satisfy its acceptance criteria. Current work is still early; the planned system is much broader than the runnable slice.

## Phase 0 — source audit and architecture (initial pass complete)

- [x] Inventory Alpha source groups and document current behavior conservatively.
- [x] Create the feature inventory, parity matrix, architecture audit, Phoenix architecture, language decisions, roadmap, and known issues.
- [ ] Audit every Alpha feature and frontend flow against source and classify retired, partial, and unverified behavior.

## Phase 1 — Rust foundation and durable state (in progress)

- [x] Wire a Rust executable, validated configuration, SQLite, and Axum.
- [x] Serve a browser workspace with health, configured model descriptors, persistent threads, and messages.
- [x] Keep the agent execution loop in `phoenix-agent`; HTTP is transport.
- [x] Add bounded model/tool iterations and workspace-scoped read-only filesystem tools.
- [x] Append run lifecycle changes and events atomically; allocate unique event sequences under SQLite write transactions.
- [x] Add persisted goal/task create, list, detail, and state-update API paths; validate transitions and repair the task-to-goal schema relation.
- [x] Add same-goal task dependency APIs with transactional cycle checks and a readiness gate.
- [x] Add a bounded scheduler claim primitive with task leases, heartbeat renewal, worker fencing, retry budgets, expired-lease recovery, and per-task event history.
- [x] Dispatch a caller-claimed task through the existing `AgentRunner` run lifecycle and persist each attempt's task-to-run link in SQLite.
- [x] Add provider-native agent streaming over thread-scoped SSE with persistence, bounded event buffering, cancellation, and assembled tool-call deltas.
- [x] Add the reusable Rust plugin kernel with validated manifests, dependency ordering, scoped typed services, permission grants, rollback and reverse teardown.
- [x] Wire linked plugin configuration and lifecycle into CLI startup, expose plugin status locally, and mount filesystem tools as a policy-governed plugin contribution.
- [ ] Migrate providers, memory and other capabilities to independently selectable contributions; add API/UI configuration and operator lifecycle management.
- [ ] Add an enforced sandboxed plugin ABI for third-party code; do not load native libraries from plugin directories.
- [ ] Add comprehensive contract and failure-path coverage for the runtime, providers, tools, and persistence.
- [ ] Verify supported restart behavior and add backup/recovery workflows.

### Identity, tenancy, and ownership (Phase 1 slice — implemented)

- [x] Add `crates/compat/security/phoenix-identity/` with principals, roles, resources, actions, and a compiled fail-closed RBAC policy.
- [x] Hash passwords with Argon2id (19 MiB, t=2, p=1) and store them only as PHC strings; enforce a bounded strength policy.
- [x] Sign session and personal access tokens with HMAC-SHA256 and constant-time comparison; store only keyed hashes.
- [x] Persist `users`, `sessions`, and `personal_access_tokens` (migration `0013_identity.sql`); generate the session signing key on first use.
- [x] Resolve a principal from a personal access token, a browser session cookie, or the configured static service token; a presented-but-invalid credential never falls back to a weaker identity.
- [x] Compile the role policy from configuration; reject an unknown role, resource, or action as a configuration error, and let a scoped token only narrow its owner's permissions.
- [x] Attach `owner_id` to threads, goals, tasks, bots, swarms, and memories (migration `0014_owner_scope.sql`), and claim pre-identity rows for the first owner account.
- [x] Enforce ownership centrally from the request path: a foreign resource answers `403` and a missing one answers `404`.
- [x] Expose `GET/POST /api/v1/auth/*` and `GET/PUT /api/user-profile`, and add `phoenix auth {status,init,login,token,tokens,revoke,whoami}`.
- [ ] Add an OIDC or other external identity provider.
- [ ] Extend owner scoping to the `runs`, `approvals`, `artifacts`, `usage`, and workforce-event families.
- [ ] Add role administration endpoints and a per-route authorization test suite.
- [ ] Add backup/restore and a migration runner with checksums before any non-loopback deployment.

### Backend priority order

Backend completeness takes priority over the broader frontend port. Work through these gates before claiming a production-ready backend:

1. **Identity and ownership:** add an explicit local operator identity and owner-scoped persistence/API access; keep non-loopback listeners refused until authorization tests pass.
2. **Journal and migration integrity:** retain atomic run/event transactions, exercise upgrades from prior databases, and define retention/redaction.
3. **Durable run execution:** run cancellation is persisted and delivered to active provider/tool execution; remaining gates are ownership/heartbeat, checkpoint schema, resume and orphan recovery with failure-injection tests.
4. **Goal/task engine:** claim/lease/retry primitives, caller-driven dispatch through the single Rust run lifecycle, and an operator review/resolve path for parked tasks now exist; add authenticated local ownership, planner-driven decomposition, approvals, independently verifiable completion, and restart proof. Run-level resource budgets are enforced.
5. **Provider/tool contracts:** streaming, usage, deadlines, rate limits, explicit fallback, tool approvals and per-capability conformance. Durable run-event replay now exists at `GET /api/runs/{run_id}/events/stream`. ToolRegistry validates plugin and built-in arguments before dispatch against a bounded JSON Schema subset. Chat tool approvals now park and resume exact calls through `/api/approvals`; scheduler-owned task approvals remain fail-closed until their worker lease can be safely parked and resumed.
6. **Memory/protocol operations:** ownership-aware memory and then MCP/A2A/skills/integrations, each with contract/security tests.
7. **Production operations:** readiness, graceful shutdown, telemetry, stale-run recovery and Windows packaging.
8. **Frontend parity:** adapt Alpha's TypeScript UI to the stable authenticated Phoenix API and event stream.

See [`ALPHA_BACKEND_ANALYSIS.md`](ALPHA_BACKEND_ANALYSIS.md) for entry/exit evidence for each stage, and [`LANGUAGE_BOUNDARIES_REPORT.md`](LANGUAGE_BOUNDARIES_REPORT.md) for language ownership.

## Phase 2 — provider and core agent acceptance

- [ ] Demonstrate real tasks with supported providers, tool dispatch, progress records, result verification, and evidence.
- [ ] Add deadlines, usage budgets, retries/fallback, and explicit incomplete/failure states. Provider usage is now persisted per request and folded into run aggregates (tokens, cost, steps) behind a usage sink; `[agent] budget` limits are checked before every model and tool call. The Rust agent streams provider text deltas over thread-scoped SSE for OpenAI-compatible, Anthropic, and Ollama providers; Gemini streaming, reconnect/replay, hard provider deadlines, and browser UI adoption remain.
- [ ] Add checkpoint and general run resume for consequential actions. Call-bound approval parking/resume is implemented for single-call chat turns; scheduler task approvals and multi-call batches fail closed pending lease/continuation design.

## Phase 3 — tools and interoperability

- [ ] Implement governed shell/process tools, write tools, search, artifacts, MCP client/server, skills, and A2A contracts. A jailed `fs_write` tool and a config-gated `shell_exec` tool (explicit argv, executable allowlist, bounded output, kill-on-timeout) now ship behind `[security]`/`[tools]` opt-ins; shell further requires `security.process_sandbox = "trusted_local"`, which is not OS isolation. A Phoenix-owned sandbox backend contract exists, but no OS backend is available; filesystem TOCTOU hardening, search, artifacts, and protocol surfaces remain.
- [x] Validate tool arguments centrally before dispatch (bounded JSON Schema subset, 2 MiB encoded argument cap, recursion bound); existing policy authorization and per-handler checks remain independent.
- [ ] Validate every tool schema and verify authorization decisions, timeout behavior, output bounds, and audit events across all built-ins and plugins. The central validator is not full JSON Schema.

## Phase 4 — goals, tasks, and multi-agent orchestration

- [x] Persist manual goal/task lifecycle, dependency DAG validation, bounded task claims, leases, retries, worker fencing, and task event history.
- [x] Execute a claimed task through the shared `AgentRunner` lifecycle and link the task attempt to its persisted run.
- [x] Implement bounded SQLite worker polling with lease heartbeats, cooperative shutdown, retry handling and verifier-gated completion behind `TaskExecutor`/`TaskVerifier` interfaces.
- [x] Add opt-in CLI worker startup controlled by `orchestrator.enable_subagents`, a bounded allowlisted specialist focus catalog, and task role assignment; roles do not grant permissions, and absent trusted evidence leaves results in `verifying`.
- [x] Add an atomic bounded task-plan application API for keyed role-assigned task DAGs; reject malformed/cyclic graphs and require explicit goal activation after plan review.
- [x] Add optional persisted conditional task routes (`always`, `contains`, `not_contains`, `equals`) with bounded result matching, transactional decisions, join gating, branch skips and downstream skip propagation; selected work remains behind normal goal activation, task leases, permissions and verification.
- [x] Adapt Swarms-RS sequential/concurrent/rearrange orchestration into bounded flow-to-DAG planning, concurrent leased execution, and bounded direct-prerequisite result context.
- [x] Adapt Swarms-RS delegate and transfer tool semantics to active Phoenix bot profiles as bounded, parent-linked child runs; preserve host tool policy, inherit cancellation, apply restrictive child budgets, cap recursion, and expose child runs via `/api/runs/{id}/children`. Prime Agent source review made the recursion cap configurable (`orchestrator.max_delegation_depth`, 0–4, default 2), added child-only redacted progress events with per-run rate/count/size limits, propagated descendant token/cost/step/tool usage through live ancestor budget trackers and persisted ancestor run totals, and verified recursive execution and budget enforcement.
- [x] Add asynchronous subagent spawning, direct-child roster/progress lookup, bounded wait/collect by child run id, and atomically persisted final run output. Preserve the existing semaphore, ancestry budget propagation, cancellation lineage, and parent-child ownership checks; verify the full spawn → list → collect path against the real runner and SQLite store.
- [x] Add model-assisted task decomposition through the configured Rust model router; parse model output as untrusted JSON and only apply it through the same bounded DAG validation and atomic store path.
- [x] Gate scheduler claims on the parent goal being `active`, so draft or planning tasks cannot start before explicit activation.
- [x] Port Alpha's fail-closed acceptance report, evidence provenance/duplicate rules, versioned criteria parsing, and bounded rooted test-report/artifact-digest collectors; park unknown criteria without retrying or claiming success.
- [ ] Implement an app-specific evidence collector and expand parked-task handling; the operator review/resolve API (`POST /api/goals/{goal_id}/tasks/{task_id}/resolve`), the verification gate, and the cross-goal review queue (`GET /api/tasks?state=verifying`, browser UI included) now exist. Run-correlated exact-text/test evidence, planner-driven decomposition, specialist model/tool/skill configuration, agent communication and approval waits remain. Budget propagation to task rows remains; per-run budgets are enforced.
- [ ] Verify lease recovery and global concurrency across process restarts and concurrent workers.
- [x] Add Ctrl+C/Windows Ctrl+Break/Unix SIGTERM handling with graceful HTTP drain and a bounded shutdown timeout.
- [x] Reconcile persisted in-flight runs after process crashes; startup finalizes non-terminal runs as failed (or cancelled when a stop was requested) with a `run.recovered` audit event. Pending/approved call-bound requests are expired and retained arguments erased during recovery.
- [x] Persist bot profiles and lifecycle behind `/api/bots`: create/list/detail/patch, `active|sleeping|suspended|archived` transitions, pause/resume with reasons, heartbeat, usage rollups, and a per-bot event journal; a durable fleet kill switch (`GET/POST /api/bots/kill-switch`) fails closed for every claim before release.
- [x] Specialize task execution per assigned bot: the bot's model overrides the default, its budget merges most-restrictively with the host budget, and dispatch re-checks bot/swarm blockers at claim and execution time; `tasks.assigned_bot` selects the model/budget and never widens tools or permissions.
- [x] Port the swarm lifecycle surface: create in `planning` with members, `max_concurrency` and an optional `SwarmBudget {max_tasks, flatten [agent] budget fields}`; `start` assigns eligible unassigned goal tasks (role match first, then least loaded); `pause`/`resume`/`cancel` transitions are journaled; settlement classifies attempts as `completed|failed|partial_success|cancelled|budget_exhausted` when no work is in flight.
- [x] Attribute tasks to one exact swarm and enforce all configured shared budget dimensions in the agent loop. Durable usage seeds a shared per-swarm live tracker; further provider/tool calls stop when observed use reaches a limit, and claim/settlement accounting no longer infers swarm ownership from bot membership. Already admitted provider requests can still finish after the cap is crossed; separate-process live meter coordination remains unverified.
- [x] Add the bounded agent message plane: the `message_agent` tool and swarm/inbox HTTP surfaces deliver DMs and swarm topic posts with `unread|read|acked` status, a 16000-byte bound, membership checks, and a sender identity injected from the run rather than model input.
- [x] Expose bot inbox reads and explicit message acknowledgement in the agent tool loop; inject the active bot identity and enforce recipient membership in storage, so model arguments cannot select another bot's inbox.
- [ ] Extend the workforce slice: model-directed routing heuristics, graph diagnostics for arbitrary persisted plans, declared capability/toolset enforcement, synthesis/consensus, org chart/cloning/self-modification, memory scopes, reputation telemetry, and multi-process acceptance evidence. Swarm strategy modes (`goal_dag`, sequential, concurrent, rearrange) validate task-graph shape at start; flow-plan preview returns bounded paths and DOT export. Delegated child budgets are bounded individually but are not aggregated with parent consumption. Swarm usage is shared across tasks within one `AgentTaskExecutor` and persisted assignments seed the tracker after restart; already in-flight requests can report usage after the cap, and separate-process live meter synchronization still needs verification.
- [ ] Port Prime Agent's persistent RLM kernel only after a Phoenix protocol and process boundary design: session namespace persistence, kernel restart/recovery, bounded framed IO, timeout/cancel/process-tree teardown, and permission controls. Programmatic child spawn/list/collect/progress now uses Phoenix runs and SQLite. Prime's worker/kernel process is not a security sandbox; do not expose arbitrary code until policy and isolation behavior are explicit. Research: [`research/prime-agent-rust-analysis.md`](research/prime-agent-rust-analysis.md) and [`research/prime-agent-integration-matrix.md`](research/prime-agent-integration-matrix.md).

## Phase 5 — memory and controlled improvement

- [x] Add scoped SQLite memory create/list/search/delete APIs, bounded multi-term retrieval, source attribution, configured expiry/pruning, agent context injection, and local browser memory management.
- [ ] Add authenticated owner/project/agent memory separation, semantic embedder wiring, richer provenance/consolidation, import/export, and retrieval quality benchmarks.
- [ ] Implement recovery and controlled improvement workflows with failure-injection evidence.
- [x] Add the first versioned continual-harness slice for bot soul prompts: append-only snapshots, bot-authored proposal, operator review, stale-version rejection, provenance and rollback. Proposal data cannot mutate policy/tool grants. Follow-up work remains for skills, memory, UI review, and authenticated reviewer identities.

## Phase 6 — full product and production hardening

- [ ] Rebuild audited frontend capabilities against real APIs: run inspector, tools, settings, projects, memory, skills, agents, approvals, and diagnostics. Use TypeScript for the browser frontend, following Alpha's Next.js/React/TypeScript stack; Rust remains the backend authority.
- [x] Add optional secret-backed bearer authentication for API routes, constant-time token comparison, redacted config serialization, and a session-only browser token prompt. The service remains loopback-only.
- [ ] Add authenticated principals, resource ownership, authorization tests, and a threat-reviewed non-loopback deployment profile before enabling network exposure.
- [ ] Add optional supervised persistent RLM Python kernel only after the Phase 4 protocol/permission design; keep the Rust runtime and startup independent. The current `phoenix-python` crate remains a placeholder and no arbitrary REPL tool is exposed.
- [ ] Add Windows setup/recovery scripts, reproducible builds, packaging, observability, threat model, benchmarks, and release checklist.

## Acceptance tracking

See [`ROOT_PROMPT_ACCEPTANCE.md`](ROOT_PROMPT_ACCEPTANCE.md) for all 20 release criteria and evidence status. No parity claim is implied by compilation or a stub. Update [`FEATURE_PARITY_MATRIX.md`](FEATURE_PARITY_MATRIX.md) and [`KNOWN_ISSUES.md`](KNOWN_ISSUES.md) with each verified slice.
