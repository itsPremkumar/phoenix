# Architecture documentation index

This index is the entry point to Phoenix's architecture documents. Each
document is written from source code, cites the crates it describes, and uses
the same terminology throughout.

## Where to start

| If you want to… | Read |
|---|---|
| Understand the system as a whole | [`../ARCHITECTURE_OVERVIEW.md`](../ARCHITECTURE_OVERVIEW.md) |
| Understand the kernel and core domain types | [`CORE_ENGINE.md`](CORE_ENGINE.md) |
| Understand how an agent turn executes | [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md) |
| Understand plugins and the host | [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md) |
| Understand memory | [`MEMORY_SYSTEM.md`](MEMORY_SYSTEM.md) |
| Understand the database layer | [`SURREALDB_ARCHITECTURE.md`](SURREALDB_ARCHITECTURE.md) |
| Understand subagents, swarms and fleets | [`MULTI_AGENT.md`](MULTI_AGENT.md) |
| Understand what one bot owns in bot mode | [`BOT_MODE_OWNERSHIP.md`](BOT_MODE_OWNERSHIP.md) |
| Understand model selection and routing | [`MODEL_ROUTING.md`](MODEL_ROUTING.md) |
| Understand tool execution and sandboxing | [`TOOL_EXECUTION.md`](TOOL_EXECUTION.md) |
| Understand MCP, A2A and ACP | [`MCP_A2A_ACP.md`](MCP_A2A_ACP.md) |
| Understand background/proactive work | [`PROACTIVE_ENGINE.md`](PROACTIVE_ENGINE.md) |
| Understand trust boundaries | [`SECURITY_MODEL.md`](SECURITY_MODEL.md) |
| Understand logging, metrics and tracing | [`OBSERVABILITY.md`](OBSERVABILITY.md) |
| Follow a request through the system | [`DATA_FLOW.md`](DATA_FLOW.md) |

## Relationship to `docs/ARCHITECTURE.md`

`docs/ARCHITECTURE.md` is the canonical **model/provider configuration**
architecture (authority map, invariants I1–I10, runtime loader, migration
stages). It is not a description of the whole system. This directory contains
the whole-system architecture set; where the two overlap (model configuration),
`docs/ARCHITECTURE.md` remains the authority.

## Documentation status legend

- **Current** — describes the code on `main` and is maintained with it.
- **Historical** — a point-in-time record; kept for provenance, may not match
  current code.

All documents in this directory are **Current** unless their header says
otherwise.
