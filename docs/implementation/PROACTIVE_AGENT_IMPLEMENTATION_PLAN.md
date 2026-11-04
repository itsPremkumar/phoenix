# Phoenix proactive agent implementation plan

**Status:** active implementation plan  
**Owner:** Phoenix Rust runtime  
**Design source:** [Phoenix Proactive AI System Blueprint](../Phoenix_Proactive_AI_System_Blueprint.md)  
**Primary database:** SurrealDB, through `phoenix-storage-surrealdb`  
**Research review:** 26 October 2026

## Goal

Build a proactive control plane that can turn authorized signals and persistent goals into
useful, evidence-backed agenda items; choose whether to act, ask, defer, or do nothing; and
eventually execute approved work as bounded durable goal/task graphs. It must remain quiet
when nothing actionable changed, recover after restarts, and never treat a model-generated
proposal as authorization.

“All possible features” is an open-ended space, so implementation is measured against the
finite trigger, behavior, and control taxonomies in the blueprint. The runtime will grow in
stages, with each stage independently useful and evaluated before broader autonomy is enabled.

## Non-negotiable architecture

1. **SurrealDB is the only database for the proactive subsystem.** Candidates, receipts,
   lifecycle events, promotion reservations, and promoted goal/task records must all use the
   same configured SurrealDB instance through `phoenix-storage-surrealdb`. The subsystem has
   no SQLite tables, adapter, mirror, or fallback. If the runtime is not using SurrealDB, the
   proactive endpoints fail as unavailable instead of persisting any workflow data elsewhere.
   This subsystem boundary does not claim that every legacy Phoenix subsystem has completed
   its separate SQLite migration.
2. **One control plane, not one daemon per persona.** Trigger handlers, candidate rules,
   ranking, policy checks, execution, verification, and outcomes are modules behind one
   durable agenda and repository contract.
3. **Signals are untrusted evidence.** A source may add or refresh a candidate; it cannot
   grant tool capabilities, change policy, or request an external side effect through this
   intake API.
4. **Candidate ranking is not authorization.** The initial score is deterministic and
   explainable. Accepted candidates still require explicit promotion to a goal/task plan and
   execution through Phoenix's existing tool and approval boundaries.
5. **Every decision has provenance.** Preserve the source, event ID, evidence, stable dedup
   key, score version, lifecycle event, timestamps, owner, and any human decision.
6. **Failures stay visible.** Missing repositories, invalid transitions, stale evidence,
   model/provider failures, and unavailable integrations remain errors or explicit states;
   they are never rendered as empty success.

## Current Phoenix building blocks

- Durable schedule and automation services with run history and owner scoping.
- Persisted goals, tasks, dependencies, conditional routes, task leases, and swarm execution.
- SurrealDB primary engine, schema, typed repository adapters, ownership adapter, and runtime
  composition in `crates/platform/storage/phoenix-storage-surrealdb`.
- API extension seam in `phoenix-api::Extras`, configured by the selected repository bundle
  in `phoenix-cli/src/serve.rs`.
- The research-grounded trigger/agent taxonomy, policy boundaries, failure modes, and phase
  plan in `docs/Phoenix_Proactive_AI_System_Blueprint.md`.

The main product gap is not another scheduler: it is a durable agenda and arbitration lifecycle
that connects signals to existing goals, graphs, permissions, verification, and user-visible
decisions.

## Delivery sequence

### Phase 1 — SurrealDB candidate agenda (code implemented; verification pending)

- Add typed `ProactiveCandidateRepository` contracts and deterministic input validation/ranking.
- Add native SurrealDB tables for candidates, event history, and event-idempotency receipts;
  keep schema changes append-only and declare indexes for owner, stable dedup key, status,
  priority, expiry, and source event.
- Compose the Surreal repository in `SurrealRepositories` and inject only on the Surreal path.
- Add owner-scoped APIs to ingest, list, inspect, accept, dismiss, snooze, unsnooze, complete,
  and inspect lifecycle events.
- Enforce evidence, bounded payload sizes, stable event idempotency, deduplication, 24-hour
  dismissal cooldown, 72-hour default expiry, automatic expiry/unsnooze reconciliation, and
  deterministic score versioning.
- Keep candidate acceptance separate from task execution.

**Acceptance:** a signal writes to SurrealDB; duplicate event delivery is idempotent; distinct
signals with one dedup key refresh one agenda item; cooldown and snooze behavior survive
restart; owners cannot read or mutate each other's candidates; transitions produce history;
SQLite mode refuses the feature rather than writing proactive state to SQLite.

The first vertical slice is implemented in `phoenix-storage`,
`phoenix-storage-surrealdb`, `phoenix-api`, and the Surreal CLI composition. Candidate
creation and decisions are persisted by the written repository path. Build verification after
the current edits and runtime acceptance (including a live SurrealDB transaction/restart and
owner-isolation exercise) remain pending. The SQLite
runtime does not receive the proactive repository; it returns an unavailable response for
these routes, with no writes to SQLite.

### Phase 2 — Candidate-to-goal promotion and evidence-backed graph planning (started)

- Promote an accepted candidate into a draft goal with a backlink to the candidate.
- The promotion endpoint reserves one durable goal id on the accepted candidate before
  inserting an owner-scoped `draft` goal. Retries reuse that id and return an existing goal
  unchanged, preserving operator edits and generated plans. Candidate evidence stays in goal
  provenance, and promotion does not start task execution. The input `goal_id` linkage is
  distinct from `promoted_goal_id`, so an incoming signal linked to an existing goal cannot
  be mistaken for the reserved draft created by promotion.
- `POST .../promote/plan` reuses the draft and invokes Phoenix's existing tool-free goal
  planner and DAG validation/persistence gates; the generated plan still requires operator
  activation before execution.
- A SurrealDB approval binding now records the owner, accepted proactive candidate, promoted
  goal, and SHA-256 digest of canonical persisted plan JSON plus its task definitions,
  dependencies, and conditional routes. Owner-bound users can request the current digest,
  approve that exact digest, then activate it as a separate explicit step. Activation refuses
  stale digests and superseded approvals. Approval and activation append corresponding
  candidate lifecycle events in the same SurrealDB transaction as the approval/goal change.
- The lightweight `apps/web` proactive page now lists and filters agenda items, exposes
  evidence/history, and wires candidate decisions plus draft-goal/plan promotion.
- Generate bounded task DAGs from the accepted objective and evidence; validate node/edge
  limits, dependency references, cycles, acceptance criteria, and resource budget before
  persisting the graph.
- A human-readable task graph preview now shows task roles, priorities, acceptance criteria,
  workflow analysis, the exact digest, and finite budget before approval.
- End-to-end runtime validation of approval binding, stale-plan refusal, and promotion
  idempotency under concurrent requests remains required.
- Delegate execution through existing goal/task/scheduler services only after policy allows.

**Acceptance:** promotion creates one owner-scoped draft goal, replay returns the same goal,
plan cycles are rejected, and no task executes before the exact plan is accepted.

### Phase 3 — Durable signal inbox, triggers, and arbitration (inbox implemented)

- Normalize domain events into typed signals with source, event ID, trust label, observed time,
  project/goal scope, and optional evidence references.
- The authenticated `/api/proactive/signals` intake now writes to a SurrealDB inbox keyed by
  owner/source/event. A supervised worker leases bounded batches, upserts candidates using the
  existing receipt idempotency, retries storage failures with capped exponential backoff,
  dead-letters malformed/permanently invalid payloads, and recovers expired leases.
- A SurrealDB event-cursor adapter now watches Phoenix's durable terminal task-failure events,
  emits evidence-backed signals for the task owner, and commits its cursor with inbox inserts
  so a crash cannot advance past an unrecorded failure. On first enable it establishes a
  baseline rather than generating proposals from old task history. Task descriptions and
  failure details are explicitly labeled untrusted evidence. If an event's task join fails,
  a diagnostic dead-letter signal is committed with cursor progress instead of dropping it.
- A deterministic stalled-task sweep now proposes owner-scoped attention for `blocked` and
  `waiting_dependency` tasks unchanged for 15 minutes, `ready` and `verifying` tasks unchanged
  for 30 minutes, and `running` tasks with an expired lease or 30 minutes without an update.
  The verification signal asks for acceptance evidence or reviewer resolution and does not
  treat the `verifying` state itself as proof of completion. The source event
  identity includes the task state and persisted update time, so repeated polling is idempotent
  and a later transition can create fresh evidence. Before promotion, the inbox worker checks
  that the task still has the same owner, state, and update time; stale observations are consumed
  without creating candidates, while storage errors remain retryable. A versioned owner/state/
  update-time index supports the scan, including existing databases that already created v1.
- A versioned durable task-event cursor now observes terminal task completions, reviewer
  acceptances, failures, and cancellations. It queues low-urgency completion/cancellation
  summaries or higher-urgency failure signals through the idempotent inbox. Missing task joins
  remain dead-letter diagnostics; event evidence is not treated as human approval or an
  independent verifier result.
- A separate event cursor observes the scheduler's durable `task.ready` transition after
  dependency satisfaction and queues an owner-scoped readiness signal. It uses event identity
  for deduplication, ignores blank/legacy owners, and verifies the task remains `ready` before
  notifying so the transient ready transition immediately followed by a claim stays quiet.
  Missing owner-scoped task joins become diagnostic dead-letter inbox records. A dedicated
  SurrealDB index supports this cursor.
- A separate SurrealDB cursor watches failed scheduled-run occurrences for owner-bound jobs;
  it uses the occurrence ID for idempotency and never attributes ownerless jobs to a person.
- That scheduled-run cursor also captures successful (`completed`) owner-bound occurrences as
  low-urgency agenda summaries. Blank and legacy owner IDs are ignored while cursor progress
  remains durable, and both failure and completion records use occurrence-level idempotency.
- A separate cursor now watches terminal failed and completed agent runs in SurrealDB, emits
  owner-scoped evidence-backed signals, and advances its cursor with inbox creation in one
  transaction. Completion summaries use low urgency; blank and legacy owners are skipped.
- A goal-completion cursor now watches persisted terminal goal records and queues an
  owner-scoped final summary with the stored result as untrusted evidence. It establishes a
  startup baseline and deduplicates by goal ID, so old completions are not replayed on first
  enable and repeated polling does not create duplicate candidates.
- Before reading that cursor, the same transaction reconciles active goals whose task graph has
  at least one completed task and whose remaining nodes are all completed or conditionally
  skipped. It marks the goal complete and records a bounded summary, repairing a crash between
  the last task completion and the parent-goal projection. The transition appends a sequenced
  `goal.task_graph_completed` audit event in that same transaction.
- Owner-scoped inbox listing exposes queue state and bounded diagnostics; an atomic retry
  endpoint requeues only dead-lettered records, preserves cumulative attempts and failure
  context, caps each worker cycle at eight attempts and manual retry cycles at three, and
  appends replay events in SurrealDB.
- Remaining first-party source coverage includes app/resource health and repository/build
  events where Phoenix has a real source of truth. Source-specific signed
  webhooks and external task/MCP/A2A adapters remain deferred until an actual integration,
  owner mapping, and credential lifecycle exist; generic unauthenticated intake is not added.
  Owner-scoped prospective memories with explicit `due_at` values now create idempotent due
  signals; freshness is rechecked before promotion so completed or rescheduled intentions stay
  quiet. Task descriptions and free-text plans are never parsed to invent deadlines.
  Notification outbox and preference controls are described in Phase 4 below.
- Implement deterministic trigger templates, cooldowns, no-change suppression, conflict
  checks, deadline semantics, and hard budget/policy arbitration before any model invocation.
- Run cheap deterministic checks first. Call an LLM only for a material, unresolved semantic
  question and store its structured hypothesis separately from source evidence.

**Acceptance:** replayed events do not create duplicate work; restarts recover unfinished
signals safely; the same unchanged heartbeat stays silent; no provider call occurs when
deterministic rules can decide the case.

### Phase 4 — Quiet heartbeat and proactive inbox experience (UI started)

- Add a low-cost reconciliation heartbeat that compares durable goals, events, queue state,
  deadlines, provider/resource status, and prior observations.
- Do not use a heartbeat as a substitute for durable scheduled work. Preserve missed-run,
  timezone, retry, and cancellation semantics already represented by the scheduler.
- Add a proactive inbox UI with source/evidence, rationale, score components, lifecycle,
  expiration, snooze, accept/dismiss controls, and API-unavailable/error states.
- The first browser inbox implementation is in `apps/web`; heartbeat candidate reconciliation,
  owner notification policy, quiet-hour scheduling, and durable receipts are implemented.
- The inbox refresh loads the agenda, metrics, signals, notification preferences, and receipts
  independently. A failing endpoint clears only its own displayed snapshot and shows a
  section-specific error, so stale values are not presented as current or mistaken for zero.
- The supervised SurrealDB inbox worker runs a separate candidate reconciliation pass. It
  expires overdue proposals, returns due snoozes to the inbox, writes lifecycle events
  transactionally, and logs counts only when state changed. An unchanged pass is silent.
- Owner-scoped notification preferences now live only in SurrealDB: enabled toggle, minimum
  candidate priority, local quiet-hour interval, and validated IANA timezone.
- A SurrealDB notification outbox deduplicates one in-app receipt per owner/candidate, applies
  quiet-hour deferral before enqueue, exposes owner-scoped receipts, and supports bounded
  leases with recovery after expiry plus explicit delivered/failed completion. Claims lock the
  selected outbox row, and concurrent delivery transactions retry bounded write conflicts with
  short backoff from fresh snapshots. No transport is implicitly treated as successful delivery.
- The supervised SurrealDB worker automatically creates eligible outbox entries and delivers
  due ones to Phoenix's existing owner-scoped SurrealDB in-app notification inbox in one
  transaction. Stale/expired candidates are suppressed. Push/email transports, bundling, and
  external channel delivery remain outstanding.

**Acceptance:** quiet clean runs produce no user notification; meaningful changes link to the
source event and candidate; the UI never infers a zero count or healthy state from missing API
data.

### Phase 5 — Durable graph execution, verification, and recovery

- The existing Phoenix task runtime already persists owner-scoped task DAGs, task leases,
  bounded retries, cancellation requests, run links, and verification/review events in
  SurrealDB. Proactive plan review now adds a digest-bound approval record and a separate
  explicit activation operation; promoted goals now carry a finite run budget (120k total
  tokens, $0.50, 24 steps, 40 tool calls, 10 minutes), the budget appears during review, is
  included in the approval digest, and activation rejects missing or unlimited budgets. The
  task executor adds a persisted goal-usage observer after activation; per-role budgets narrow
  the goal and host ceilings further. SurrealDB writes a goal dispatch epoch during each
  budgeted claim, so independent claims in the same goal cannot both commit from one stale
  usage snapshot under snapshot isolation.
- Checkpoint each task graph and tool effect in SurrealDB; use leases, bounded retries,
  idempotency keys, cancellation, and reconciliation when an external effect may have
  succeeded before a crash.
- A finite goal budget is now attached to every promoted goal and included in its reviewed
  digest. The Surreal task repository reconstructs goal usage from task-linked durable runs;
  both task executor paths share a per-goal live BudgetTracker, and a SurrealDB goal-record
  write serializes simultaneous task claims so replicas cannot start two budgeted tasks from
  the same stale snapshot. Goal approval and activation use an append-only sequenced audit
  journal exposed through an owner-scoped API.
- Enforce a central tool-policy gateway at execution time with least privilege, exact
  approval bindings, hard workflow/model/token/time/resource budgets, cycle limits, and
  backpressure.
- Capture trace spans across signal → arbitration → candidate → plan → task → tool → evidence
  → verification → user outcome.
- Verify postconditions independently from the agent's completion claim; store evidence and
  distinguish success, partial, blocked, failed, and unverified results.
- The production worker now wires the existing fail-closed acceptance verifier to optional
  operator-configured command recipes. Each recipe is exact-criterion matched, run without a
  shell inside the configured workspace, bounded by argument, captured-output, and time limits,
  and cannot be generated by the model. Criteria without a configured measurement remain in
  verification review; a command's passing exit code is measured evidence only for its
  explicitly configured criterion.

Example host configuration (the criterion text must match a task criterion exactly):

```toml
[[orchestrator.verification_recipes]]
criterion = "Unit tests pass"
program = "cargo"
args = ["test", "-p", "my-crate"]
cwd = "."
timeout_ms = 120000
expected_exit_code = 0
```

**Acceptance:** a crash at each lifecycle boundary can resume or reconcile without duplicate
side effects; an agent cannot widen its own tools or mark an unverified task complete.

The source audit found three task execution layers: `AgentTaskExecutor::specialized_runner`,
`TaskScheduler::execute_claimed_task`, and the public
`AgentRunner::execute_claimed_task_cancellable` lifecycle. Both orchestrator wrappers bind their
task repository onto the runner; the runner itself reconstructs persisted goal usage and adds a
shared per-goal budget observer before model/tool execution. Budgeted SurrealDB claims serialize
per goal and write the goal dispatch epoch transactionally. This is source inspection only; live
multi-worker budget enforcement remains unverified. Direct library callers must also bind the
task repository when executing a budgeted goal claim.

An owner-scoped append-only SurrealDB reconciliation journal now records a reviewer's `applied`,
`not_applied`, or `still_uncertain` finding for an indeterminate tool call, with bounded reason
and evidence. Authenticated run-scoped create/list endpoints expose that journal. Recording a
finding does not change the invocation's indeterminate status or enable replay.

**Still required:** tool-specific adapters that independently inspect the external system and
automatically establish the effect state, plus crash-boundary runtime exercises.

The SurrealDB tool invocation ledger now rejects reuse of a `(run, call)` identity with a
different tool, argument digest, or retry-safety declaration. Terminal transitions are limited
to the documented status vocabulary and only update a matching pending owner/run/call record.
Human reconciliation decisions are now durable and owner-scoped. Automatic external-effect
reconciliation after a process crash still depends on a tool-specific adapter and remains
outstanding.

### Phase 6 — Specialist profiles and bounded parallelism

- Define typed role profiles for planner, researcher, implementer, reviewer/verifier, memory
  curator, incident triage, and communication.
- Dispatch only when a task requires the profile; enforce per-run concurrency, depth, model,
  time, and token budgets.
- Typed Phoenix specialist roles now receive distinct finite token, cost, step, tool-call, and
  wall-clock caps. These limits narrow host and bot budgets; they do not change tool access.
- Run independent DAG nodes in parallel while preserving dependencies and deterministic
  merge/review steps.
- Keep independent verification separate from the producing agent; preserve provenance for
  delegated and remote results.

**Acceptance:** parallelism is limited to ready independent nodes, specialists inherit no
implicit authority, and an independent verifier can reject a false completion.

**Still required:** budgeted tasks in the same goal currently run single-flight to preserve a
shared durable budget across replicas. Implement atomic per-task budget reservations before
enabling same-goal parallel execution; add explicit specialist provenance and independent
reviewer dispatch for every role.

### Phase 7 — Memory, prediction, evaluation, and controlled adaptation

- Add scoped, provenance-backed candidate memory with freshness, confidence, and expiry.
- Measure intervention precision, missed opportunities, no-action quality, duplicate rate,
  interruption burden, recovery, latency, resource use, and cost per verified outcome.
- Owner-scoped candidate, signal, and notification outcome counts are now available through
  `/api/proactive/metrics` and surfaced in the agenda. These operational counts are a baseline,
  not yet calibrated intervention-quality metrics; verified outcome labels and replay cohorts
  remain required before adaptive ranking.
- Owners can append `useful`, `not_useful`, and `false_positive` judgments for an agenda item.
  These labels are stored as append-only, owner-scoped SurrealDB outcomes and can be listed in
  the UI. The public endpoint cannot claim an independently verified result; those labels need
  a future internal verifier integration. Per-label totals are included in operational metrics.
  Feedback is captured but does not yet alter ranking.
- When a proactive goal's tasks all reach `completed` through the persisted verification gate,
  the signal worker writes an idempotent system-sourced `verified_success` outcome alongside
  completing the signal inbox record. Graphs with conditionally skipped tasks can complete but
  do not receive that fully verified success label. Owner feedback and system verification
  counts remain separate in the UI and SurrealDB metrics. A server-written inbox origin marker
  prevents public callers from forging internal goal-completion provenance.
- Establish frozen replay/simulation datasets and a reactive/event-only baseline.
- Add predictive candidate generation only after a material signal, calibration labels, and
  holdout evaluation exist. Prediction proposes or researches; it does not authorize effects.
- Treat skill, workflow, prompt, policy, and code changes as versioned candidates. Use
  sandboxing, independent review, frozen evaluations, approval, canary, rollback, and an
  immutable policy enforcement boundary.

**Acceptance:** learned ranking improves holdout results without increasing false
interventions or cost beyond configured bounds; every self-improvement is reversible and
cannot alter its own authorization boundary.

### Phase 8 — External integrations and agent protocols

- Add source-specific authenticated webhooks, MCP tools, external task sources, and A2A
  adapters only when a concrete use case and account scope exist.
- Validate signatures, replay windows, schema, rate limits, idempotency, provenance,
  capabilities, and cancellation. Remote agents receive no local implicit trust.
- Treat all external text and tool results as untrusted evidence; isolate secrets and enforce
  egress policy at the tool gateway.

**Acceptance:** forged/replayed events are refused, remote work is budgeted and cancellable,
and remote output cannot directly authorize local writes or publication.

## Initial operational defaults

- Default mode: `recommend`; expand to prepare or bounded execution only through explicit
  per-tool and per-workflow policy.
- One active candidate per owner and stable dedup key; use source event receipts for
  idempotency.
- Candidate score version 1: `100 × (0.30 urgency + 0.25 impact + 0.25 confidence +
  0.20 × (1 − risk))`.
- Evidence is required; score is an ordering hint only.
- Default proposal expiry: 72 hours; dismissal cooldown: 24 hours.
- No automatic push, merge, publish, deploy, external send, destructive delete, policy change,
  or permission escalation.
- All source, state, decisions, and output shown to an LLM keep trust/provenance labels.
- SurrealDB-only persistence for every record in this subsystem; no SQLite fallback or
  secondary store. Configure SurrealDB as Phoenix's selected primary engine for use.
- Use SurrealDB snapshot isolation and write-conflict detection on the budgeted goal record to
  reject stale concurrent claims; task claims retry write conflicts up to four total attempts,
  each against a fresh transaction snapshot.

## Research review

Research supports the shape of the system rather than a single “most advanced” framework:

- The [Google Research 2026 proactive-agent paper](https://research.google/pubs/proactive-ai-for-superintelligent-agents/)
  frames proactivity as purposeful initiative complementing intelligence and alignment.
- [ProAct (ICML 2026, PMLR)](https://proceedings.mlr.press/v306/zhu26bj.html) evaluates
  structure-aware proactive response and uses explicit task graphs to represent dependencies
  and parallel opportunities.
- [Anthropic's agent engineering guidance](https://www.anthropic.com/research/building-effective-agents)
  recommends simple composable patterns and evaluating whether added autonomy is worth its
  cost and complexity.
- [OpenAI Agents SDK docs](https://openai.github.io/openai-agents-python/) describe useful
  production patterns for scoped handoffs, guardrails, sessions, and tracing; Phoenix adopts
  these as design references, not as a new runtime dependency.
- [LangGraph persistence docs](https://github.com/langchain-ai/docs/blob/main/src/oss/langgraph/persistence.mdx)
  distinguish graph checkpoints used for resumability from long-term stores.
- [SurrealDB transaction guidance](https://surrealdb.com/docs/learn/querying/concepts-and-guides/transactions)
  documents snapshot isolation, write conflicts, and record-targeted `FOR UPDATE`; budgeted
  goal dispatch also writes a shared goal record because predicate scans alone do not protect
  cross-task invariants.
- [OWASP Agentic Applications Top 10 (2026)](https://genai.owasp.org/resource/owasp-top-10-for-agentic-applications-for-2026/)
  informs prompt-injection, excessive agency, delegation, and tool-control boundaries.
- [A2A specification](https://a2a-protocol.org/latest/specification/) provides task lifecycle,
  asynchronous update, idempotency, and remote capability-discovery considerations for the
  later interoperability phase.
- Phoenix's accepted [ADR-012](../adr/ADR-012-surrealdb-primary-database.md) requires every
  new subsystem to use SurrealDB first and fail closed where that adapter is unavailable.

## Out of scope for the first delivery

Continuous screen/audio surveillance, autonomous account access, open-ended remote swarms,
self-modifying production code, autonomous publishing/deployment, and learned policies are
not first-delivery features. They require explicit opt-in signals, source-specific permissions,
replayable evaluation data, and rollback boundaries before they can be responsible features.
