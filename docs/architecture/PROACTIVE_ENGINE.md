# Proactive engine, scheduler and background work

## Overview and purpose

Phoenix can act without an active user turn. Background loops run inside the
always-on server process: the proactive engine, the scheduler, the
superagent pass cycle, the goal autopilot and the ticket/subagent workers.

## Responsibilities

- Turn signals into suggestions, briefs and approval-gated actions.
- Run durable scheduled jobs at most once.
- Execute cron and automation definitions with IANA time zones.
- Coordinate superagent assignments and approvals.
- Supervise workers and recover them.

## Components

### Proactive engine (`crates/plugins/proactive/phoenix-proactive`)

`ProactivePlugin` registers inbox/engine services, three tools, a route
surface and a supervised tick loop (`plugin.rs:235-260`) calling
`ProactiveEngine::tick_full` (`engine.rs:483-835`). The tick pipeline:
prune expired cards → owner isolation → anomaly detection → watch rules →
predicted need → learning → gate policy → heuristic/model-assisted judgment
(per-tick cap) → trust/trigger clamps → kill-switch demotion (Act → Ask) →
attention arbitration → card creation and dispatch → batching/digest → brief
rendering → status counters.

Learned trust and sensitivity survive restarts through host-provided state
stores backed by SurrealDB operator preferences. The suggestion inbox is
in-memory; dispatched cards go to Kanban.

### Scheduler (`crates/plugins/scheduling/phoenix-scheduler`)

Durable scheduled jobs with at-most-once dispatch, a scheduler loop, the cron
tool, and an automations engine. Cron parsing is the canonical
`phoenix-scheduler-cron` engine with IANA time zones.

### Superagent (`crates/plugins/proactive/phoenix-superagent`)

Autopilot with a cost ledger, decision reuse and delegation, plus a
first-class approval stage (`person/approval`) and an effects/outbox. It runs a
supervised pass cycle.

### Goal autopilot (`crates/plugins/delegation/phoenix-goal-engine`)

Drives goals through recon, planning, staffing, running and completion with
integrity checks and repair rounds.

### Ticket and subagent workers

Workers claim durable tasks and run agent turns. The ticket worker path calls
`execute_turn` without a task link, so a tool requiring approval would park
the run and the worker would report failure.

## Background loop topology

```mermaid
flowchart TB
  SERVER[phoenix serve] --> PROACT[Proactive tick loop]
  SERVER --> SCHED[Scheduler loop]
  SERVER --> SUPER[Superagent pass cycle]
  SERVER --> GOAL[Goal autopilot]
  SERVER --> SUBW[Subagent worker]
  SERVER --> TICK[Ticket workers]
  PROACT -->|signals| SIGNALS[Signal worker: failed runs, blocked cards]
  PROACT -->|cards| KANBAN[Kanban]
  SCHED -->|jobs| TICK
  SUPER -->|assignments| TICK
  GOAL -->|swarm tasks| SCHED
  TICK --> AGENT[AgentRunner turn]
```

## Approval and safety

- Proactive engine actions are approval-gated: the engine proposes, the
  operator approves; a kill switch demotes Act to Ask.
- Tool-level approvals still apply to any agent turn.
- The supervisor handles process restarts, crash-loop detection and a fleet
  kill switch.

## Can Phoenix continue work without a user? (evidence-based answer)

Yes for the loops above: they run in the server process and are supervised.
They cannot bypass approvals: consequential actions park for a human. Some
paths lose work on restart (in-memory proactive inbox) and some workers fail
rather than park when approval is required.

## Testing

`phoenix-proactive` 140 tests, `phoenix-superagent` 433, `phoenix-scheduler`
and related 478, `phoenix-goal-engine` 22.

## Current limitations

- 32 trigger families are declared, but only those fed by the signal worker,
  watches and the predictor are live.
- `ChangefeedConsumer` (approval signals) is unused outside its crate.
- Proactive inbox is in-memory.
- Ticket worker lacks an approval-parking branch.
- Goal autopilot is insufficiently tested at the DB stage level.

## Related documentation

- [`MULTI_AGENT.md`](MULTI_AGENT.md)
- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`SECURITY_MODEL.md`](SECURITY_MODEL.md)
- [`../user/AUTOMATIONS.md`](../user/AUTOMATIONS.md)
