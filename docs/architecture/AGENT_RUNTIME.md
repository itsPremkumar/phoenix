# Agent runtime

## Overview and purpose

The agent runtime turns a user message into a durable, auditable, cancellable
agent turn: it assembles context, calls a model, executes tools under
approval/budget/audit controls, and persists every step so a run can be
inspected or resumed.

Primary implementation: `crates/plugins/agents/phoenix-agent`
(`AgentRunner` at `src/lib.rs:425`, main loop `run_loop` at `lib.rs:7107`).

## Responsibilities

- Construct agents from configuration, models, tools, memory and storage.
- Execute turns (blocking or streaming) with cancellation.
- Persist run state transitions and messages.
- Park and resume runs that need human approval.
- Delegate to specialized child agents (delegate / transfer / spawn).
- Compact context when the window fills.
- Recover interrupted runs.

## Source directories and crates

| Crate | Path | Role |
|---|---|---|
| `phoenix-agent` | `crates/plugins/agents/phoenix-agent` | Agent runner, loop, tools resolution, approvals, delegation, compaction, self-heal |
| `phoenix-agent-ai` | `crates/plugins/agents/phoenix-agent-ai` | Legacy provider facade (streaming, models) |
| `phoenix-ai-providers` | `crates/plugins/agents/phoenix-ai-providers` | Provider implementations |
| `phoenix-ai-types` / `phoenix-ai-utils` / `phoenix-ai-oauth` | same directory | Shared provider vocabulary, HTTP/SSE helpers, OAuth |
| `phoenix-context-management` | `crates/plugins/agents/phoenix-context-management` | Standalone compaction toolkit (not wired) |
| `phoenix-models` | `crates/plugins/models/phoenix-models` | Model router, registry, capabilities, usage |

## Important traits and types

- `AgentLoop` trait and `AgentLoopService` — `phoenix-agent/src/loop_contract.rs:65-87`;
  service key `phoenix.agent.loop` (`loop_contract.rs:12`).
- `AgentRunner` (`lib.rs:425`), `AgentStreamEvent` (`lib.rs:9761-9799`),
  `TaskIdentity` (`lib.rs:124-136`).
- `AgentMiddleware`, `ToolGate`, `MiddlewareStack` (`middleware.rs`).
- `SelfHealDetector` (`selfheal/mod.rs:43`).
- `RunState` (`phoenix-core/src/state.rs:7-21`).

## Execution loop

```mermaid
sequenceDiagram
  participant Host as CLI / API
  participant R as AgentRunner
  participant M as ModelRouter
  participant T as ToolRegistry
  participant S as Storage
  Host->>R: execute_turn_stream(thread, prompt)
  R->>S: create run (Ready -> Running)
  R->>R: assemble context (prompt, skills, memory, history)
  loop up to step limit
    R->>M: chat request (stream)
    M-->>R: text + tool calls + usage
    alt final answer
      R->>S: persist message, complete run
    else tool calls
      R->>R: approval / budget / audit gates
      R->>T: execute tool
      T-->>R: output
      R->>S: persist tool result
    end
  end
  R-->>Host: stream events
```

Key numbers (source): goal loop up to 32 turns
(`AgentLoopPolicy::goal_loop_max_turns`, `loop_policy.rs:21`, consumed at
`lib.rs:5042-5044`); step limit clamped to 1–200
(`AgentLoopPolicy::MAX_STEPS_CEILING`, `loop_policy.rs:31`); history load up to
500 messages (`history_message_limit`, `lib.rs:7153-7156`); memory recall
deadline 1,500 ms (`memory_recall_budget_ms`, `lib.rs:7249-7264`); self-heal
retries capped at 3 (`self_heal_max_retries`, `loop_policy.rs:23`). The defaults
(32 / 200 / 500 / 1,500 / 3) are declared in `phoenix-config/src/lib.rs:6761-6774`.

## Lifecycle and recovery

- Run states: 13 states with an explicit transition table
  (`phoenix-core/src/state.rs:7-114`); illegal transitions are rejected.
- Cancellation: `CancellationToken` per run, registered by `ActiveRunGuard`
  (`lib.rs:9844-9873`), persisted flag honored at run start
  (`lib.rs:6932-6939`), checked at step boundaries and while awaiting model
  or tool I/O.
- Approval: a tool call that needs approval resolves to
  `CallResolution::Parked` (`lib.rs:4557`); the store records the run as
  `awaiting_approval` (`phoenix-storage-core-repos/src/repositories/core.rs:5014`)
  and `resume_approved_call` (`lib.rs:5815`) resumes it.
- Interrupted runs: `resume_interrupted_run` (`lib.rs:5534`) marks pending tool
  invocations indeterminate before replay.
- Compaction: micro-compaction prunes old tool results; full compaction keeps
  the head and recent tail and writes a model summary with a deterministic
  fallback; compacted windows can be archived and read back through agent
  tools.

## Dependencies

`phoenix-agent` depends on `phoenix-core`, storage contracts, memory, models,
tools, delegation, governance and observability. It is mounted as a plugin by
the host composition and exposed over HTTP by `phoenix-api`.

## Error handling

Typed errors at each boundary; provider timeouts, stream failures and
tool errors are classified, recorded on the run, and either retried or
terminated with a state transition. Errors carry a statement/request
fingerprint rather than raw prompt or statement text where sensitive.

## Security considerations

- Tool calls pass middleware gates, policy and approval checks; risk levels
  come from the tool registry.
- Output screening and redaction run before results are persisted or shown.
- The runtime is trusted in-process code; sandboxing applies to tool
  execution, not to the agent crate itself.

## Testing

`phoenix-agent` has 338 test attributes (132 async), including cancellation,
approval resume, interrupted-run recovery, delegation and compaction tests.
Provider crates add 257 (`phoenix-ai-providers`), 298
(`phoenix-model-providers`) and 229 (`phoenix-models`) test attributes.

Known testing gap: a duplicated stream test in
`phoenix-agent-ai/src/stream.rs` still asserts `max_tokens == Some(400)` while
the updated copy in `phoenix-ai-providers` asserts `Some(0)`; it would fail if
run.

## Current limitations

- `phoenix-context-management` is not wired into the runtime (a separate
  compaction implementation exists inside `phoenix-agent`).
- `phoenix-agent/src/lib.rs` carries crate-level `allow` attributes for unused
  imports/variables/dead code, which conflicts with the repository lint policy.
- Superagent delegation installs empty `DelegationHandles` in the default
  composition, so its ladder degrades to self-run.
- Gemini streaming is not implemented in the `ProviderAdapter`.

## Related documentation

- [`MULTI_AGENT.md`](MULTI_AGENT.md)
- [`MODEL_ROUTING.md`](MODEL_ROUTING.md)
- [`TOOL_EXECUTION.md`](TOOL_EXECUTION.md)
- [`MEMORY_SYSTEM.md`](MEMORY_SYSTEM.md)
- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
