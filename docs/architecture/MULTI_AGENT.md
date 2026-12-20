# Multi-agent architecture

## Overview and purpose

Phoenix has several independent multi-agent mechanisms at different maturity
levels: native in-agent delegation, a subagent runtime, a task scheduler, a
swarm service, a superagent orchestrator, plus fleet and workforce surfaces.
This document describes what each actually does.

## Mechanisms

### 1. Native in-agent delegation (live)

`run_one_delegation` (`crates/plugins/agents/phoenix-agent/src/lib.rs:2175-2465`)
builds a specialized child runner with its own thread and run:

- **delegate** — the child returns findings as a tool result.
- **transfer** — the child takes over the turn; the parent ends.
- **spawn** — a detached background run, collected later with
  `collect_subagent`.

Children share the parent budget tree (`lib.rs:2259`), respect
`orchestrator.max_delegation_depth` (`lib.rs:7140`) and a delegation
semaphore (`lib.rs:742`, checked at `2189-2195`).

### 2. Subagent runtime

`SubagentRuntime` (`crates/plugins/delegation/phoenix-subagents/src/runtime.rs:135-153`):
semaphore-bounded children, durable run store, verifier chain, lineage depth
checks, cancel/cascade, resume and recovery, drain/close. Its lifecycle is a
12-state machine with an explicit transition table
(`phoenix-subagents/src/state.rs:7-109`).

### 3. Task scheduler / orchestrator worker

`TaskScheduler` (`crates/plugins/delegation/phoenix-orchestrator/src/lib.rs:745-760`)
claims durable tasks, runs them with lease heartbeats, verifies results and is
supervised by the server.

### 4. Goal autopilot

`GoalEngine` (`phoenix-goal-engine/src/goal_engine/mod.rs:90-106`) drives goals
through recon → planning → staffing → running → done/failed, creates swarms,
supervises, and repairs with durable dedupe. It runs as a supervised tick loop
in the server.

### 5. Swarm

`phoenix-swarm` provides worker identity, fenced task leases, peer messaging,
shared context and a catalogue of LLM-driven swarm structures behind a
`SwarmStructure` trait. It is wired in the server with the real model router.

### 6. Superagent

`phoenix-superagent` (31.6k lines, 433 tests) implements durable tickets,
assignments, worker slots, an approval stage, effects/outbox and a pass cycle.
Each assignment executes as a host-scoped agent turn.

### 7. Fleet and workforce

- `phoenix-fleet` is a 110-line plugin: batch/supervision data structs and a
  router with a health check and a hard-coded batches summary. No tests.
- `phoenix-workforce` has a real roster + RBAC router (~381 lines), but
  councils are an in-memory `Vec` and the war room is a struct only.

## Communication and state

Agents communicate through durable repositories (runs, tasks, session
messages, tool ledger, approvals), in-process `watch`/`mpsc` channels,
cancellation tokens, plugin services (`phoenix.agent.loop`,
`phoenix.subagents.runtime`, `phoenix.model-config`), HTTP plugin routes and a
cross-session inbox. Shared state is predominantly the database, not shared
memory.

## Limits and supervision

- Parallelism: delegation semaphore, subagent semaphore, scheduler
  `max_concurrency`, swarm `max_workers`.
- Supervision: `JoinSet` in the scheduler worker, watch channels in the
  subagent runtime, lease heartbeats, parent-run child tokens.
- Termination: run state machine, budgets, cancel tokens, timeouts, step
  limit, consecutive-error limit.
- Result synthesis: delegate returns a tool result; transfer returns the
  child message as the parent answer; spawn + collect reads the durable child
  result; verifier chains gate results.

```mermaid
flowchart TB
  PARENT[Parent AgentRunner] -->|delegate| CHILD1[Child runner - findings]
  PARENT -->|transfer| CHILD2[Child runner - takes over]
  PARENT -->|spawn| BG[Detached run] --> COLLECT[collect_subagent]
  PARENT --> SUBRT[SubagentRuntime]
  SUBRT --> VERIFY[Verifier chain]
  SCHED[TaskScheduler] --> PARENT
  GOAL[GoalEngine] --> SCHED
  SWARM[Swarm service] --> PARENT
  SUPER[Superagent] -->|scoped turn| PARENT
```

## Subagent and swarm pool rules

The subagent/swarm consolidation keeps one rule per concept instead of each
surface re-deriving it:

- **Identity.** A managed subagent's canonical id is the row's `subagent_id`.
  Every `/api/subagents/control/{subagent_id}` route resolves the id first and
  the name only as an alias at the boundary; a result is recorded through the
  same route and read back parsed, not fabricated as null. A `subagent_id`
  cannot be moved to a second name: the upsert checks id ownership and answers
  `Conflict` in one transaction instead of rewriting both rows.
- **One member limit.** `MAX_SWARM_MEMBERS` lives once in
  `phoenix-storage-records` (32); the swarm projection advertises it and the
  membership transaction enforces it.
- **One transition table.** The supervisor asks `TaskState::is_terminal`, so
  `blocked` settles its swarm exactly like `failed`/`cancelled`.
- **Worker-owned transitions.** Budget exhaustion requests cancellation
  (`request_task_cancellation`); a straggler releases its lease
  (`release_task_claim`, Running -> Retrying). Both report successes and
  refusals instead of writing an illegal state and dropping the error.
- **Batch honesty.** Counts include `cancelling` and a `cancelled` counter
  (migration 0122), so completed + failed + cancelled equals the settled rows; a
  succeeded batch is never relabelled cancelled, completion with open items is
  refused (and stays reopenable), and an admission rate limit is requeued as
  backpressure, never recorded as a permanent failure.
- **Reads do not start work.** The batch read routes only read; workers start
  from writes, recovery and the supervisor. A read that changed a row or
  spawned a worker is a defect.
- **Liveness over stored words.** A member bot is leader only if it exists and
  is dispatchable (not archived, not paused); a managed subagent is running
  only while its heartbeat is inside one named window, otherwise it reports
  `stalled`. The supervision sweep discloses its 32-swarm page cap.

## Maturity

| Mechanism | Classification | Evidence |
|---|---|---|
| Native delegation | Fully implemented | 309 tests in `phoenix-agent` |
| Subagent runtime | Fully implemented | 140 tests |
| Scheduler worker | Fully implemented | 178 tests |
| Goal autopilot | Implemented but insufficiently tested | 22 tests, mostly pure logic |
| Swarm structures / leases / messaging | Implemented but insufficiently tested | ~1 test per structure; 0 in leases/messaging |
| Superagent orchestration | Fully implemented | 433 tests |
| Superagent delegation ladder | Partially implemented | Empty handles installed by default |
| Fleet | Experimental | 110 lines, 0 tests |
| Workforce councils/war room | Planned/Experimental | In-memory types only |

## Current limitations

- The default server composition installs empty `DelegationHandles`, so the
  subagent/swarm ladder degrades to self-run in production.
- Fleet and workforce council surfaces are placeholders relative to their names.
- Communication is DB-centric; there is no shared-memory agent mesh.

## Related documentation

- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`PROACTIVE_ENGINE.md`](PROACTIVE_ENGINE.md)
- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
