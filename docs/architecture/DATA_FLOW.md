# Data flow

## Overview

This document traces real request paths through Phoenix: from a CLI command
and from the web UI, through the API and agent runtime, into tools and
SurrealDB, and back out as streamed events.

## 1. CLI: `phoenix exec "<task>"`

1. `phoenix-cli/src/main.rs` → `ops/exec.rs::run`.
2. Config load (`phoenix-config`), model/local-provider resolution, security
   flags → sandbox/read-only/approval posture.
3. `open_store`: requires the external SurrealDB service (`Remote` endpoint),
   probes TCP reachability, opens `SurrealRepositories`, scopes to the owner.
4. Creates a thread, builds the tool registry and plugin host, constructs
   `AgentRunner::new(...)`.
5. `execute_turn_stream` → `execute_turn_inner` → run creation and
   `Running` → `run_loop`.
6. CLI renders streamed events (text deltas, tool cards, turn diff, usage).
   Ctrl-C requests cancellation.

## 2. HTTP: web UI chat

```mermaid
sequenceDiagram
  participant UI as React SPA
  participant API as phoenix-api (Axum)
  participant AG as AgentRunner
  participant MR as ModelRouter
  participant TR as ToolRegistry
  participant DB as SurrealDB
  UI->>API: POST /api/threads/{id}/runs/stream (cookie)
  API->>API: auth + ownership + threads:execute
  API->>DB: load thread (owner-scoped)
  API->>AG: execute_turn_stream_cancellable
  AG->>DB: create run (Ready -> Running)
  AG->>MR: chat request
  MR-->>AG: stream chunks / tool calls
  AG->>TR: execute gated tool
  TR-->>AG: result
  AG->>DB: persist messages, tool results, usage
  AG-->>API: mpsc<AgentStreamEvent>
  API-->>UI: SSE (terminal_event_stream)
```

Route anchors: `POST /api/threads/{thread_id}/runs/stream` →
`stream_message` (`phoenix-api/src/lib.rs:6086`), agent specialization
(`:5355-5419`), stream start (`:6148`), SSE response (`:6164-6175`).

Alternative entries: `POST .../runs` (persist and return `202` +
`events_url`), `POST .../runs/wait` (blocking), and
`GET /api/runs/{run_id}/events/stream` (replay persisted events).

## 3. A turn inside `AgentRunner`

```mermaid
flowchart TB
  START[execute_turn_inner] --> ESTOP{estop / thread checks}
  ESTOP --> RUN[create run, bind model, Ready -> Running]
  RUN --> CTX[load history, compact]
  CTX --> RECALL[memory recall 1.5s deadline]
  RECALL --> CATALOG[tool catalogue + prompt template]
  CATALOG --> LOOP{step loop}
  LOOP --> MODEL[model call]
  MODEL --> HEAL[self-heal / classify]
  HEAL -->|no tool calls| FINAL[persist answer, complete run]
  HEAL -->|tool calls| GATE[budget, audit, middleware, approval]
  GATE --> TOOL[execute tool]
  TOOL --> PERSIST[persist result, memory, evidence]
  PERSIST --> LOOP
  GATE -->|approval needed| PARK[AwaitingApproval - resume later]
```

## 4. Persistence

Every durable fact goes through repository traits into SurrealDB over the
WebSocket client: runs, messages, tool ledger, side-effect journal, approvals,
memory items/vectors/traces, usage, audit and events. The migration runner owns
the schema; repositories own the queries.

## 5. Background flows

- Scheduler claims a due job → runs a turn → records the outcome
  (at-most-once dispatch).
- Proactive tick → judgment → brief/card → Kanban; approval before action.
- Superagent pass → assignment → scoped agent turn → effects/outbox.
- Goal autopilot → planning → swarm tasks → scheduler → runs.

## 6. Event and stream surfaces

The agent emits `AgentStreamEvent` over an `mpsc` channel; the API converts it
to SSE; the CLI renders it; persisted run events can be replayed. Cancellation
propagates through `CancellationToken`s from UI/CLI to the run.

## Related documentation

- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`SURREALDB_ARCHITECTURE.md`](SURREALDB_ARCHITECTURE.md)
- [`PROACTIVE_ENGINE.md`](PROACTIVE_ENGINE.md)
