# Swarms-RS to Phoenix Integration Plan

**Status:** Core workflow composition, branch routing, prerequisite-result handoff, model-invoked delegation/transfer, capability-aware profile routing with model arbitration, selectable workflow strategies, bounded swarm-result reporting, exact task-to-swarm ownership, shared live swarm budget checks, route-aware workflow/swarm graph inspection, and a write-ahead tool invocation ledger are integrated with Phoenix persistence. LLM-based consensus synthesis, a persistent RLM kernel, and cross-process live budget coordination remain open. A provider request already admitted may finish after a limit is crossed.

**Reference repository:** <https://github.com/The-Swarm-Corporation/swarms-rs>

**Reviewed commit:** `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3` (2026-10-18, merge commit #128)

**Reference checkout:** `%TEMP%\swarms-rs-phoenix-20261019` (separate from the Phoenix workspace)

**Phoenix constraints:** Rust-first, Rust 1.82 / edition 2021 as currently declared, local SQLite only, existing browser frontend/API and durable Phoenix run/task lifecycle.

The concurrent-workflow result-collection pattern from `swarms-rs/src/structs/concurrent_workflow.rs` is reflected in `phoenix-storage`: terminal settlement stores a deterministic synthesis for exactly assigned tasks, including state/result/error counts and bounded per-task excerpts with an explicit truncation flag. It is a factual reducer over persisted task records; Phoenix does not claim LLM-generated synthesis or multi-agent consensus.

Swarm detail and task-list endpoints now use the same explicit `task_swarm_assignments` relation as settlement. Tasks added to a goal after a swarm starts are excluded from that swarm's counts and task list; the API regression test covers this case.

## 1. Executive decision

The requested integration scope is Swarms-RS's core multi-agent orchestration: sequential/concurrent workflows, graph/rearrange flows, batch execution, swarm routing/collection, and delegation/handoff. These capabilities are adapted into Phoenix's durable task/run architecture, with source-grounded behavior mapped to Phoenix-owned APIs and persistence. This covers core orchestration rather than unrelated provider, tool, MCP, memory, example, and logging subsystems. No `swarms-rs` runtime dependency was added and Phoenix's agent loop remains authoritative. Phoenix already implements persistent tasks and dependency DAGs, worker leases, bounded execution, bots, swarm lifecycle and budgets, message exchange, provider routing, typed tool dispatch, MCP client, cancellation, and SQLite-backed event/state history. Importing parallel framework authorities would create a second lifecycle and persistence system.

Instead, review and adapt a small number of source-grounded patterns into Phoenix's existing interfaces. The initial candidates are workflow composition semantics (sequential, concurrent, conditional DAG, batch) and ergonomics for declaring typed tools. Provider protocol details and delegation/handoff semantics are follow-up candidates only when an observed Phoenix gap exists. Each implementation proposal must be a narrow, independently reviewable vertical slice with Phoenix-owned authorization, budgets, cancellation, audit events, and persistence.

## 2. Inspection evidence and working-tree safety

- Phoenix root workspace declares 22 crates, Rust `1.82`, edition `2021`; the orchestrator depends on Phoenix core, agent, runtime, storage and model abstractions.
- Phoenix already has an SQLite-backed worker loop using `JoinSet`, cancellation tokens, concurrency limits (1–128), leases, retry behavior, and a shared `AgentRunner` lifecycle.
- Phoenix storage validates task-plan dependency DAGs transactionally, including cycle rejection. Swarm/task scheduling is durable rather than in-memory.
- Existing workforce API/store surfaces cover bot lifecycle, swarm create/start/pause/resume/cancel and settlement, member assignment, per-swarm concurrency and budgets, and agent message delivery.
- Phoenix provider adapters/router, tool registry, MCP client and Python bridge are already distinct crates. These remain the authoritative integrations.
- Phoenix working tree already had uncommitted work across CLI/config, API, core state, storage, migration, and roadmap/parity documentation when inspected. The integration was applied additively on top of that work; no unrelated feature or file was reverted.
- Swarms-RS root workspace has 3 members: `swarms-rs`, `swarms-macro`, and `examples/*`. The framework source is organized into `agent/`, `llm/`, `structs/`, prompts, and logging. The public README describes agents, OpenAI-compatible/OpenAI, Anthropic and OpenRouter providers, typed tools, stdio/SSE MCP, sequential/concurrent/graph workflows, rearrange flows, batch execution, swarm routing, and file-based persistence.
- Swarms-RS crate manifest requires Rust `1.88` and edition `2024`; Phoenix currently supports Rust `1.82` / edition `2021`. Direct workspace/crate adoption is therefore not compatible without an intentional toolchain policy change and dependency/lifecycle review.
- **License discrepancy:** the root `LICENSE` is Apache-2.0 and the inspected `swarms-rs`/`swarms-macro` manifests declare Apache-2.0, but the README's License section says MIT. No root `NOTICE` file was found in the tracked file inventory. To satisfy the requested source integration while limiting the copied material, the selected flow-parser adaptation retains Apache attribution and the complete upstream Apache license text, and records the conflicting README statement here and in `THIRD_PARTY_NOTICES.md`. Confirm intended licensing with upstream before broader source redistribution. This is a technical summary, not legal advice.

### Upstream internals and dependency audit

- **Agent runtime:** `agent/swarms_agent.rs` combines system/user prompts, bounded loops, state/conversation and tool invocation; `agent/delegation.rs` adds subagent delegation and handoff-shaped calls. `structs/agent.rs` exposes the agent trait/configuration and builder. Phoenix already centralizes execution in `AgentRunner`, with budgets, approvals, cancellation and durable run state, so this loop is not imported.
- **Model/provider layer:** `llm/request.rs` and `completion.rs` define upstream request/response structures; provider modules implement OpenAI-compatible/OpenAI, Anthropic, OpenRouter, plus model-name routing in `any.rs`. Phoenix has normalized streaming requests, provider adapters, usage accounting and circuit breaking, so only protocol-specific proven gaps should be ported.
- **Tools and MCP:** `structs/tool.rs` contains typed tool contracts/dispatch and MCP client setup; `swarms-macro` derives tool schema wrappers. The manifest includes `rmcp` with child-process and SSE transports. Phoenix already routes plugin and MCP tools through schema validation, policy, approval, sandboxing and bounded output.
- **Orchestration:** sequential and concurrent workflows, graph workflow (`petgraph` stable directed graph), `AgentRearrange` (`->` sequence and comma-parallel groups), batch execution, swarm routing and swarm collection are separate modules under `structs/`. Phoenix maps these to persisted DAG execution, conditional route edges, ordered prerequisite context, bounded `JoinSet` workers, flow expressions, swarm membership/budgets, bounded result reports, selectable goal-DAG/sequential/concurrent/rearrange strategies, and flow-plan graph analysis. Heuristic routing and graph analysis for arbitrary/model-authored persisted plans remain open.
- **Subagents:** `agent/delegation.rs` generates delegate and transfer model tools. Phoenix advertises bounded `delegate_to_<bot>` and `transfer_to_<bot>` tools for active profiles when `orchestrator.enable_subagents` is enabled. Children run as durable child runs, inherit cancellation, are unlimited by default unless the host or bot profile configures a limit, and can be inspected at `/api/runs/{run_id}/children`. Transfer ends the parent turn with the specialist response. `orchestrator.max_delegation_depth` bounds the configured depth to 0–4 (default 2).
- **State and support:** conversation and file persistence are separate modules; graph agents can also cache last results in memory. Logging and collaboration prompts are separate from orchestration. The repository's knowledge-graph memory service is an example MCP server, not a Phoenix-compatible embedded memory subsystem. Phoenix SQLite memory/events remain the source of truth.
- **Examples:** reviewed examples cover individual agents, provider/tool usage, MCP, multi-agent workflows, delegation/handoffs, routing, Binance tools and a knowledge-graph MCP server. Domain-specific trading examples are not runtime dependencies and were excluded.
- **Build/dependency compatibility:** the upstream framework manifest declares edition 2024 / Rust 1.88 and uses resolver 3. Major dependencies include `async-openai`, `reqwest`, `rmcp`, `petgraph`, `dashmap`, `erased-serde`, `zstd`, `tokio`, `schemars`, and `futures`. Phoenix declares edition 2021 / Rust 1.82 and resolver 2 and already owns overlapping HTTP, MCP, graph/DAG, async and schema-validation responsibilities. No upstream dependency was needed for this integration.

## 3. Source-to-Phoenix feature map

All paths below refer to reference commit `ee1e74cb6e2c94775db88dddb311f2235e3fe9e3`.

| Swarms-RS paths / feature | Phoenix status and destination | Decision | Security, compatibility, and verification |
|---|---|---|---|
| `swarms-rs/src/structs/sequential_workflow.rs` | `->` flow expressions compile to a persisted task DAG; direct prerequisite results are injected into dependent prompts as bounded, explicitly untrusted context. | Integrated as Phoenix task plans and executor context. | 50 prerequisites per task; 4096 characters per result and 32 KiB total JSON. Phoenix keeps its verifier gate and retry/lease lifecycle. |
| `swarms-rs/src/structs/concurrent_workflow.rs`, `execute_agent_batch.rs` | Phoenix worker loop uses leases, `JoinSet`, cancellation and configured concurrency. Terminal swarm settlement now persists a bounded, deterministic report of member-assigned task outcomes. | Reuse Phoenix implementation; adapt batch ergonomics only if needed. | Report is capped at 256 KiB and 64 task excerpts; larger results set `truncated`. It does not perform LLM synthesis. Focused settlement test verifies persistence. |
| `swarms-rs/src/structs/graph_workflow.rs` | Phoenix validates task DAGs, persists conditional edges and resolves branch/join outcomes transactionally. | Core execution behavior is covered by Phoenix storage. Graph inspection is now route-aware: `GET /api/goals/{goal_id}/plan/analysis` reports the conditional edges with their persisted decision, the critical path, the tasks that can run now and the tasks that can no longer run, and `GET /api/swarms/{swarm_id}/graph` reports the same analysis scoped to one swarm's task assignment. | No executable transforms. Conditions are bounded declarative string predicates; plans cap at 64 nodes and routes at 512 edges. |
| `swarms-rs/src/structs/rearrange.rs` | Phoenix already supports task DAGs and a configured role/focus catalog, but lacked a compact flow expression. | Adapt its sequential/parallel grammar into the bounded `phoenix-orchestrator::flow` compiler and `/plan/flow` API, targeting the existing plan format. | Parse without `eval`; bound length/count; reject unknown names/roles, duplicate identifiers and ambiguous syntax; task plan remains reviewable and requires operator activation. |
| `swarms-rs/src/structs/swarms_router.rs`, `swarm.rs` | Phoenix has persisted swarm lifecycle, assignment and budgets; sequential/concurrent/flow shapes compile into persisted DAGs and the scheduler executes concurrency. | API exposes `goal_dag`, `sequential_workflow`, `concurrent_workflow`, and `agent_rearrange`; chat agents can use `route_to_best_agent` to select an active bot using exact required capability filters and deterministic task/profile token scoring, and a model may arbitrate between the candidates the deterministic score could not separate. | Routing cannot grant tools/permissions. Existing claim path enforces fairness, budget caps, paused/kill-switch gates. The arbitration answer is validated against the offered candidate set and fails closed. Every decision is journaled in `routing_decisions` and reviewable at `GET /api/routing/decisions`. Learned route-quality scoring and consensus synthesis remain future work. |
| `swarms-rs/src/agent/delegation.rs`, `structs/agent.rs` subagent/handoff interfaces | Phoenix exposes bounded delegate, transfer, and async spawn tools for active bot profiles; each child is a parent-linked persisted run. | Integrated with `AgentRunner`; child model/budget/identity specialize from the bot while tool policy stays shared. Unset budgets are unlimited; an explicit bot budget narrows that bot's run. | Feature-gated, configurable depth 0–4 (default 2), per-runner semaphore, input/output bounds, cancellation propagation. Direct child runs can be listed and collected by id; final output/state persist atomically. Transfer includes a bounded, redacted text transcript as untrusted context, omits system messages, and never replays prior tool calls. Explicit ancestor budget aggregation is implemented, with admitted in-flight provider calls still able to finish after a limit is crossed. |
| `swarms-rs/src/agent/swarms_agent.rs` | Phoenix's `AgentRunner` owns model/tool loop, approvals, budgets, events and persistence. | Exclude the duplicate run loop. Use behavior-level comparisons to find missing features. | Avoid conflicting tool authorization, unbounded calls, disk autosave and completion claims. Maintain Phoenix approval and verifier gates. |
| `swarms-rs/src/llm/request.rs`, `completion.rs`, `provider/{openai,anthropic,openrouter}.rs` | Phoenix `phoenix-models` owns provider-neutral requests, streaming, adapters, routing and usage. | Exclude duplicate provider stack; port a specific protocol fix only if Phoenix lacks it and tests demonstrate parity need. | No second API-key/config system. Validate tool-call arguments through Phoenix schema/policy gates; preserve deadlines, redaction, usage tracking and model-specific errors. |
| `swarms-rs/src/structs/tool.rs`, `swarms-macro/src/{lib,tool}.rs` | Phoenix has a central typed registry, bounded JSON Schema validation, permissions, approvals and plugin contributions. | Reimplement ergonomic ideas as Phoenix-native macro/API only if it preserves central validation. Do not adopt macro-generated direct execution. | Generated schemas are untrusted declarations and must flow through Phoenix authorization. Macro expansion tests, schema conformance, bounds and compatibility are required. |
| MCP support in `swarms-rs/src/structs/tool.rs` and provider/agent builder | Phoenix has `phoenix-mcp` and a tool contribution path. Current MCP transport/capabilities need separate gap review. | Reuse Phoenix connector; adapt only missing supported transport/capability. | Child process allowlist, environment redaction, timeouts, output caps, cancellation, origin policy, and user consent for server registration. No SSRF/loopback bypass. |
| `swarms-rs/src/structs/conversation.rs`, `persistence.rs` | Phoenix message, run, task, memory and event state is persisted in SQLite with migrations. | Exclude file autosave/conversation storage. | No parallel file-based source of truth; preserve SQLite transactions, ownership and retention policies. |
| `swarms-rs/src/logging.rs`, prompts and examples | Phoenix has tracing/observability and existing prompts/skills. | Reference ideas only; adapt safe diagnostics or generic workflow templates when useful. | Redact credentials, user secrets and sensitive tool outputs. Avoid importing product-specific/trading examples into runtime. |

## 4. Proposed implementation sequence

### Stage 0 — Baseline and provenance (before source changes)

1. Confirm clone remote, exact commit, clean status, root/package license, relevant file headers, and complete dependency/license inventory.
2. Snapshot Phoenix's current dirty-file list and avoid touching those files. Inspect the relevant orchestration/store/API implementations in full before changes.
3. Run only baseline commands necessary to understand the current relevant build/test state and note failures separately from integration changes.
4. Expand this report with exact source findings and implementation acceptance criteria before porting code.

**Exit:** pinned provenance and license review documented; no unreviewed code copied; existing working tree preserved.

### Stage 1 — Workflow gap audit (first implementation gate)

Compare Phoenix persisted task plan/claim/worker semantics with Swarms-RS sequential, concurrent, graph and batch examples. Specify one Phoenix-owned workflow model that compiles to current task plans where possible. Prove which semantics Phoenix already provides and identify only missing semantics (likely conditional edge outcomes/joins or a user-facing flow compiler).

**Exit:** written data model, API impact, limits, state transitions, failure and restart behavior, and tests approved by code inspection. No new graph dependency unless a measured need exists; do not add `petgraph` merely because Swarms-RS uses it.

### Stage 2 — Conditional DAG execution (initial slice implemented)

Phoenix now accepts optional plan routes over dependency edges and persists route conditions and outcomes through a SQLite migration. The route condition set is `always`, `contains`, `not_contains`, and `equals` on bounded task result text. Route resolution occurs within the task completion/failure transaction. A target waits for all incoming route decisions; it is skipped if all are rejected, with rejection propagated downstream. Selected targets remain behind existing dependency, goal activation, scheduler, lease, and verifier gates. This is a Phoenix-native implementation; no upstream source was copied.

Remaining acceptance: deeper nested skip graphs, restart/failure-injection scenarios, migration acceptance from deployed database fixtures, and a route-status API projection. Focused storage tests cover a multi-parent join with one selected edge and one failed/rejected edge, target eligibility, and branch skipping; API tests cover route validation and model-generated plans without routes. Conditions do not execute code and do not authorize tools. The settlement test also verifies terminal report persistence. After the result-report change, `cargo test -p phoenix-storage settlement_classifies_completed_partial_failed_and_cancelled -j 1`, `cargo fmt -p phoenix-storage -- --check`, and `git diff --check` passed; refresh the broader check set before release.

### Stage 3 — Flow DSL / plan preview (implemented)

Parse a strict expression with sequential groups and parallel branches into the same validated DAG. The response returns normalized persisted tasks and bounded graph structure (roots, terminals, topological layers, paths, and DOT export); activation remains a separate explicit operator action.

Acceptance: grammar boundary tests; malformed/ambiguous input rejected; no `eval`; same persistence validation path as model-generated plans.

### Stage 4 — Delegation and handoffs (bounded implementation landed)

The model can call an active bot's `delegate_to_<name>` to obtain a specialist result and continue, `transfer_to_<name>` to end the parent turn with the specialist response, or `spawn_subagent_to_<name>` to start an independent child run and continue immediately. Transfer includes up to 32 KiB of recent parent-thread transcript as explicitly untrusted context; system messages are omitted, configured provider/server secrets are redacted, and transcript tool calls are never replayed. `list_subagents` reads direct-child state/progress; `collect_subagent` waits up to 30 seconds and returns the persisted result, with a strict parent-child check. Each specialist runs through the existing `AgentRunner` in a new SQLite-backed thread and parent-linked run. Bot identity/model/budget specialize the child; host tool policy remains unchanged. The feature is gated by `orchestrator.enable_subagents`, recursion depth is configurable from zero to four (default two), child concurrency is semaphore-bounded, and task/context/result sizes are bounded. `GET /api/runs/{run_id}/children` lists child runs and their latest progress.

Verified: scripted agent tests cover delegate result return, transfer termination with transcript context and credential redaction, capability-filtered specialist routing, parent-linked child run persistence, async spawn/list/collect, persisted output, and specialist identity. Startup recovery pauses eligible root chats and reconstructable bot-backed subagent chains for explicit `POST /api/runs/{id}/resume`; recovery restores the child bot identity, model, toolsets, ancestor budget observers and delegation depth. Unresolved tool calls are marked indeterminate and never repeated automatically. Root and subagent resume tests and the reopen-database recursive recovery test pass. Scheduler-owned and approval-owned runs still fail closed. Remaining: model-assisted ranking and route-quality feedback, generic persisted-plan graph diagnostics, and process-kill injection around real external side effects.

### Stage 5 — Tool declaration ergonomics (optional)

Assess whether the existing typed plugin/tool registration API needs a procedural macro. If yes, create a Phoenix macro crate or derive mechanism that generates only schemas/adapters and registers through `ToolRegistry`; authorization and dispatch stay in Phoenix. Do not copy the Swarms macro wholesale without per-file license/provenance review.

Acceptance: generated schema matches runtime arguments, policy denial and approval tests still apply, size/depth limits remain, and expansion does not execute tools.

### Stage 6 — Provider/MCP follow-ups (gap-driven)

Do not import Swarms provider clients by default. Add only a named missing provider capability to `phoenix-models` or `phoenix-mcp` after checking current official provider/MCP specs, existing Phoenix adapters, dependencies, version compatibility and credential handling.

Acceptance: provider/transport conformance tests, deadlines, cancellation, retries, error normalization, redaction and usage accounting; tool calls still pass Phoenix validation/authorization.

### Stage 7 — Licensing, operations, and release review

For every copied or derived file: preserve Apache-2.0 license/copyright/attribution notices, mark material changes, include a readable upstream license/attribution in the required distribution location, and update `THIRD_PARTY_NOTICES.md`/license inventory (create if absent). Review transitive licenses, platform support and advisories for any new dependency. Prefer clean-room Phoenix-native implementations when copying would add unnecessary coupling.

Run formatting, focused unit/integration/security tests for modified slices, workspace check, and relevant dependency/license scan. Update feature parity, roadmap, known issues, and this report with actual command outputs; do not report an implementation as verified based only on a successful compile.

## 5. Explicitly excluded from initial scope

- Copying or merging the full Swarms-RS workspace or adding it as a runtime dependency.
- Replacing Phoenix's `AgentRunner`, SQLite persistence, provider router, tool registry, MCP implementation, worker scheduler, swarm tables, or API contracts with in-memory Swarms-RS equivalents.
- Swarms-specific trading/Binance examples, demo apps, console formatting, logging globals, and environment-variable conventions.
- Adopting Rust 1.88 / edition 2024 solely to make the upstream crate compile as a dependency.
- Porting upstream code with `unwrap`/`expect`, unbounded `join_all`, hardcoded 300-second limits, arbitrary callback closures, unbounded task fan-out, or file autosave without redesign and focused safety tests.

## 6. Implemented integration slice

### Stage 3 — Strict flow compiler (selected slice)

**Gap:** Swarms-RS `swarms-rs/src/structs/rearrange.rs` provides a compact authoring expression where `->` advances sequential stages and commas run peers in a parallel stage. Phoenix currently accepts task plans as JSON or asks a model to create them; it has no deterministic expression compiler for operators or callers.

**Architecture:** Add `phoenix_orchestrator::flow` as a pure parser/compiler and deterministic graph analyzer. It accepts the expression plus a caller-provided map of flow names to bounded task descriptions/roles, emits Phoenix task-plan nodes/dependency keys, and reports roots, terminal nodes, topological layers, at most 256 execution paths, and DOT text. It performs no execution or persistence. A name appearing in multiple stages is rejected to avoid ambiguous task identity. The caller sends the result through existing plan validation and transactional `insert_task_plan`; no alternate workflow state is introduced. The implementation is derived from the upstream rearrange grammar and graph-inspection behavior, with Phoenix-specific bounds and error types.

**Bounds and semantics:** Limit expression length to 4096 bytes, stages to 32, participants/tasks to 64, identifier length to 64 ASCII characters, and reject empty stages, duplicate names, unknown names, malformed arrows/commas, and unused definitions. A one-stage comma group is accepted, matching upstream parallel-only flow behavior. Every task in stage N depends on every task in stage N-1, making stage joins explicit. No conditions, code execution, hidden fan-out, loops, or implicit permissions are supported.

**Implementation:** Added `phoenix-orchestrator::flow::{compile_flow, FlowTaskDefinition, FlowTask, CompiledFlow}` and `POST /api/goals/{goal_id}/plan/flow`. The API compiles then calls Phoenix's existing goal-plan validator/persistence path; the response preserves `requires_operator_activation`. No upstream dependency or new crate was added. `flow.rs` includes an upstream commit/path attribution header, and `THIRD_PARTY_NOTICES.md` plus the upstream Apache license text preserve attribution and licensing information. Existing dirty files were retained.

**Persisted-plan inspection:** `GET /api/goals/{goal_id}/plan/analysis` loads a goal's persisted tasks, dependency edges and conditional routes and reports the plan's structure. The report is route-aware: every conditional edge carries its declared condition and its persisted decision (taken, rejected or undecided), the report names the tasks that can run right now and the tasks whose every incoming branch was rejected, and it counts progress per task state. `phoenix_orchestrator::graph` performs the analysis and is a pure function over an explicit node/edge model, so it is testable without a database. `GET /api/swarms/{swarm_id}/graph` reports the same analysis scoped to one swarm's explicit task assignment, so it shows the shape of the work that swarm owns rather than the whole goal. The critical path is the longest chain of *unconditional* dependencies: a branch that may never be taken is not guaranteed serial work. Empty plans return `409`; plans over 512 nodes and invalid graph structure fail closed.

### Stage 8 — Model-assisted routing arbitration and routing telemetry

**Gap:** the capability-aware router ranked profiles with a deterministic token score and failed closed when the top candidates were too close. There was no way to break a genuine tie, and no record of which profile was chosen.

**Architecture:** `AgentRunner::route_target` keeps the capability filter as a hard gate and the deterministic score as the ranking. When the top candidates are within the ambiguity margin, the run's model is asked to choose between exactly those candidates. The answer must be a JSON object with a `choice` that is one of the offered candidate ids; anything else, including a provider failure, leaves the caller on the fail-closed ambiguity path. The model therefore cannot widen the candidate set, satisfy a capability filter, or change the selected profile's tools and budget. The arbitration request and its usage are charged to the run's budget like any other model call.

**Telemetry:** every routing decision is written to a new `routing_decisions` table with the task digest (never the task text), the requested capabilities, the candidate list with their scores, the selected profile and the method (`deterministic`, `model`, `ambiguous` or `rejected`). `GET /api/routing/decisions` exposes the records for operator review. Telemetry failures never break a route.

### Stage 9 — Write-ahead tool invocation ledger

**Gap:** Phoenix recorded a tool call in the transcript and its result afterwards. A process stop between an external side effect and the transcript write left no evidence that the call had been attempted, so a recovery could repeat the effect.

**Architecture:** a new `tool_invocations` table records the intent to run a tool before the tool body starts. The row is committed with the tool name and a SHA-256 digest of the canonicalized arguments, never the arguments themselves. After the call, the row is updated to a terminal status. A `pending` row that survives a restart means the process stopped mid-call: startup recovery converts it to `indeterminate`, and the agent refuses to replay the exact same non-idempotent call once, telling the model to inspect the current state first. The recorded refusal is the newest row for that digest, so an informed retry afterwards is allowed. Tools that declare themselves idempotent are never blocked. `GET /api/runs/{run_id}/tools` exposes the ledger of a run.

### Full workspace verification

`cargo test --workspace -j 1 --message-format short` (2026-10-20): passed; 595 unit/integration tests and 0 failures, and all unit, integration, and doc-test targets completed. `cargo check --workspace --all-targets` completes with no warnings, and `cargo fmt --all -- --check` plus `git diff --check` pass after the final implementation changes.

Focused affected suites, re-run individually after the final changes: `phoenix-agent` 53/53, `phoenix-api` 31/31, `phoenix-orchestrator` 34/34, `phoenix-storage` 58/58, `phoenix-tools` 42/42, `phoenix-cli` 45/45. The new coverage includes the route-aware workflow and swarm graph reports, model-assisted routing arbitration and its durable telemetry, the write-ahead tool invocation ledger, the crash test that stops the process while a real file-writing tool is in flight, and a hardened `exec_command` interrupt test that no longer depends on a 250 ms race.

## 7. Primary reference locations

- Repository and source at pinned commit: <https://github.com/The-Swarm-Corporation/swarms-rs/tree/ee1e74cb6e2c94775db88dddb311f2235e3fe9e3>
- License at pinned commit: <https://github.com/The-Swarm-Corporation/swarms-rs/blob/ee1e74cb6e2c94775db88dddb311f2235e3fe9e3/LICENSE>
- Swarms architecture README: <https://github.com/The-Swarm-Corporation/swarms-rs/blob/ee1e74cb6e2c94775db88dddb311f2235e3fe9e3/README.md>
- Framework manifest: <https://github.com/The-Swarm-Corporation/swarms-rs/blob/ee1e74cb6e2c94775db88dddb311f2235e3fe9e3/swarms-rs/Cargo.toml>
- Phoenix roadmap: [`IMPLEMENTATION_ROADMAP.md`](IMPLEMENTATION_ROADMAP.md)
- Phoenix workforce API: `crates/hosts/phoenix-api/src/workforce.rs`
- Phoenix orchestration: `crates/plugins/delegation/phoenix-orchestrator/src/lib.rs`
- Phoenix durable plan/claim store: `crates/phoenix-storage/src/store.rs`
