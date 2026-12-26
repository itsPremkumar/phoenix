# Architecture overview

Phoenix is a self-hosted AI agent platform written in Rust. A supervised
service hosts long-lived agents, a plugin-first backend, durable memory in an
external SurrealDB server, a local HTTP API, a web UI, a CLI and a TUI.

This page is a map, not a deep dive. Each subsystem has its own document under
[`architecture/`](architecture/ARCHITECTURE_INDEX.md).

## 1. Shape of the system

```mermaid
flowchart TB
  subgraph Interfaces
    UI[Web UI - React SPA]
    CLI[CLI - phoenix]
    TUI[TUI]
    API[HTTP API - Axum]
  end
  subgraph Hosts
    SUP[Supervisor - always-on service]
    COMP[Host composition]
  end
  subgraph Kernel
    CORE[phoenix-core]
    CFG[phoenix-config]
    PH[Plugin host - phoenix-plugins]
    SDK[Plugin SDK]
  end
  subgraph Plugins
    AGENT[Agent runtime]
    MODELS[Model router]
    MEMORY[Memory]
    TOOLS[Tools]
    DELEG[Delegation]
    PROACT[Proactive + scheduling]
  end
  subgraph Platform
    STORE[Storage repositories]
    SEC[Security + sandbox]
    OBS[Observability]
  end
  DB[(External SurrealDB server)]
  UI --> API
  CLI --> CORE
  TUI --> CLI
  API --> CORE
  SUP --> CLI
  COMP --> PH
  CORE --> CFG
  CORE --> PH
  PH --> SDK
  PH --> AGENT
  AGENT --> MODELS
  AGENT --> MEMORY
  AGENT --> TOOLS
  AGENT --> DELEG
  PROACT --> AGENT
  MEMORY --> STORE
  STORE --> DB
```

## 2. Layers

| Layer | Directory | Responsibility |
|---|---|---|
| Kernel | `crates/kernel` | Domain types, configuration, plugin host and SDK, contracts, architecture tests |
| Contracts | `crates/contracts` | Pure shared wire and domain types |
| Platform | `crates/platform` | Storage, durable execution, security/sandbox, runtime utilities, networking, observability, speech |
| Plugins | `crates/plugins` | Feature capabilities implemented against the plugin SDK |
| Hosts | `crates/hosts` | CLI, API and route families, supervisor, composition root, web content library |

Dependency direction is enforced by architecture tests
(`crates/kernel/phoenix-arch-tests`). There are no crate-level dependency
cycles; a small number of layer inversions exist and are documented in the
workspace inventory.

## 3. Interfaces

- **Web UI** (`frontend/`): React 19 + Vite, served by `phoenix-api`.
- **CLI** (`crates/hosts/phoenix-cli`): 55 top-level commands including
  `serve`, `exec`, `tui`, `service`, `memory`, `plugins`, `config`, `mcp`.
- **HTTP API** (`crates/hosts/phoenix-api` + 18 route crates): Axum 0.8,
  SSE and WebSocket, bearer token or HttpOnly session cookie, owner-scoped
  authorization.
- **TUI** (`crates/plugins/desktop/phoenix-tui` + CLI adapter).
- **Service**: `phoenix service` supervises the server process (systemd,
  launchd or Windows Task Scheduler).

## 4. Data

SurrealDB is the only durable store. It runs as an external server
(default endpoint in `config/endpoints.json`); no storage engine is embedded in the
Phoenix process. Schema is owned by `phoenix-storage-schema` migrations and
applied by the migration runner in `phoenix-surreal-engine`. See
[`architecture/SURREALDB_ARCHITECTURE.md`](architecture/SURREALDB_ARCHITECTURE.md).

## 5. Execution in one paragraph

A request (CLI `exec` or `POST /api/threads/{id}/runs/stream`) constructs or
reuses an `AgentRunner`. The runner creates a durable run, assembles context
(system prompt, skills, memory, history, tools), calls the model router, and
executes tool calls under budget, approval and audit controls until the model
returns a final answer or a limit is reached. Delegated work runs in child
runners with shared budgets; background work (scheduler, proactive engine,
superagent, goal autopilot) runs in the same server process. See
[`architecture/AGENT_RUNTIME.md`](architecture/AGENT_RUNTIME.md) and
[`architecture/DATA_FLOW.md`](architecture/DATA_FLOW.md).

## 6. Configuration

`config/versions.json` pins toolchain and product versions;
`config/models.toml` and `config/providers.toml` are the model catalog
authorities; `config/endpoints.json` owns ports and hosts; operator choices
live in `operator.toml`. `phoenix.toml.example` documents the full operator
surface. The model-configuration authority map is in
[`ARCHITECTURE.md`](ARCHITECTURE.md).

## 7. Current status

Not production-ready. The generated roll-up in [`STATUS.md`](STATUS.md)
(never hand-edited) lists verified items and open release gates.
