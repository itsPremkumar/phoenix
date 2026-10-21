# ADR-001: No LangChain or LangGraph in the Phoenix runtime

- Status: accepted
- Date: 2026-10-19
- Scope: the whole workspace

## Context

Alpha's agent runtime is built on LangChain v1 agent middleware and LangGraph 1.2. Nine:

- 65 middleware modules subclass `langchain.agents.middleware.AgentMiddleware` and hook
  `wrap_model_call`, `wrap_tool_call` and lifecycle callbacks.
- The checkpointer contract uses LangGraph's `DeltaChannel`, `MemorySaver` and
  `langgraph-sdk` stream-mode semantics.
- The agent loop, the state schema and the run lifecycle are all expressed in LangGraph terms.

Porting that to Rust by transliteration would mean re-implementing LangChain's middleware
dispatch, its message model and its graph runtime inside Phoenix. That is a large, unbounded
surface whose only purpose would be to reproduce a dependency Phoenix has chosen not to take.

## Decision

Phoenix does not depend on LangChain or LangGraph, in any form.

The behaviour Alpha gets from its middleware stack is reproduced behind a Phoenix-native hook
contract, in a new `phoenix-pipeline` crate:

- `ModelHook` — Phoenix's equivalent of `wrap_model_call`.
- `ToolHook` — Phoenix's equivalent of `wrap_tool_call`.
- `LifecycleHook` — turn start, turn end and teardown.

Hooks are registered in a deterministic order, declare the phase they run in, and return
`Result`, so a hook can never panic across the boundary or corrupt run state. The 65 Alpha
middlewares are ported **one at a time**, in the order given in the port plan, each with a
contract test — not copied as a batch.

## Consequences

- Phoenix keeps a single, explicit agent loop that it fully owns.
- The port is incremental: a behaviour is ported when it earns its place, not because
  LangChain has it.
- Alpha behaviours that depend on LangChain internals rather than on the observable contract
  (graph checkpoints, stream-mode names) are re-specified rather than translated.
- The LangGraph Studio application and the `langgraph.json` graph registry are retired; see
  the retirement table in the port plan.
