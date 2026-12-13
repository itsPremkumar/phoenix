# Core engine (kernel layer)

## Overview and purpose

The kernel layer (`crates/kernel`) defines the domain vocabulary and the
lifecycle machinery that every other crate builds on: identifiers and errors,
durable run/task/goal state machines, the model and tool descriptor types,
budgets, typed configuration, the plugin host and SDK, operator-facing contract
shapes, the event log, and the architecture tests that enforce boundaries.

It contains no feature-specific business logic and no provider branches.

## Responsibilities

- Own the canonical domain types (`phoenix-core`).
- Own configuration loading and the model-config service (`phoenix-config`).
- Own the plugin lifecycle and composition (`phoenix-plugins`,
  `phoenix-plugin-sdk`).
- Own the durable event log and audit trail (`phoenix-events`, currently
  parked).
- Own operator contract shapes (`phoenix-contracts`).
- Enforce architecture rules in tests (`phoenix-arch-tests`).

## Source directories and crates

| Crate | Path | Role |
|---|---|---|
| `phoenix-core` | `crates/kernel/phoenix-core` | Domain types, identifiers, errors, state machines, model/tool/budget types |
| `phoenix-config` | `crates/kernel/phoenix-config` | Typed configuration, env overrides, model-config locator/loader/watcher |
| `phoenix-plugins` | `crates/kernel/phoenix-plugins` | Plugin host: set, composition, factory, mount, shutdown, health |
| `phoenix-plugin-sdk` | `crates/kernel/phoenix-plugin-sdk` | Contracts linked plugins are built against |
| `phoenix-contracts` | `crates/kernel/phoenix-contracts` | Contract shapes the operator UI reads |
| `phoenix-events` | `crates/kernel/phoenix-events` | Durable event log, live stream, security audit trail (parked) |
| `phoenix-arch-tests` | `crates/kernel/phoenix-arch-tests` | Boundary, composition-budget, panic-ratchet and affected-area gates |

## Important types and traits

- State machines: `RunState` (13 states, explicit transition table),
  `TaskState`, `GoalState` — `crates/kernel/phoenix-core/src/state.rs`.
- `ModelDescriptor`, `Capabilities`, `Usage`, `Pricing`, `FallbackMode` —
  `crates/kernel/phoenix-core/src/model.rs`.
- `ToolSpec`, `ToolOutput`, `ToolDecision`, `RiskLevel`, `ToolSource` —
  `crates/kernel/phoenix-core/src/tool.rs`.
- `Budget`, `BudgetSnapshot`, `BudgetTracker`, `CostReservation` —
  `crates/kernel/phoenix-core/src/budget.rs`.
- `PhoenixPlugin`, `PhoenixTool`, `PluginContext`, `ServiceKey`, `PluginManifest`
  — `crates/kernel/phoenix-plugin-sdk/src/{plugin,context,manifest}.rs`.

## Diagram

```mermaid
flowchart LR
  CONTRACTS[phoenix-contracts] --> CORE[phoenix-core]
  CORE --> CFG[phoenix-config]
  CORE --> EVENTS[phoenix-events]
  SDK[phoenix-plugin-sdk] --> CORE
  PH[phoenix-plugins] --> SDK
  CFG --> PH
  ARCH[phoenix-arch-tests] -.checks.-> CORE
  ARCH -.checks.-> PH
```

## Data flow and lifecycle

1. `phoenix-config` loads `phoenix.toml` (project/user), applies environment
   overrides and CLI flags, and starts the model-config service.
2. `phoenix-plugins` registers, configures, plans and mounts plugins; each
   plugin receives a scoped context and can register services, tools, routes
   and tasks.
3. `phoenix-core` types travel through every boundary: runs, tools, models,
   budgets, errors.

## Error handling

`phoenix-core` defines the `PhoenixError` taxonomy; crates map their typed
errors into it at boundaries (`PhoenixError::Storage`, etc.) rather than
stringifying.

## Security considerations

The kernel contains no sandboxing itself, but it defines the trust vocabulary
(`RiskLevel`, tool decisions) that the security layer enforces.

## Testing

Architecture tests in `phoenix-arch-tests` encode dependency boundaries,
composition budgets and a panic ratchet with a per-file baseline. `phoenix-core`
has ~120 unit tests.

## Current limitations

- `phoenix-events` is parked (`crates/OWNERS.toml` status `parked`).
- The strict workspace lint matrix is opted into by only one crate
  (`[lints] workspace = true` in `phoenix-storage-persistence`), so most kernel
  crates do not inherit it.
- `phoenix-config` has a compiled SurrealDB version fallback of `4.0.1`
  (`src/versions.rs`) that no longer matches the pinned client (4.1.0).

## Related documentation

- [`PLUGIN_SYSTEM.md`](PLUGIN_SYSTEM.md)
- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`SURREALDB_ARCHITECTURE.md`](SURREALDB_ARCHITECTURE.md)
- [`../ARCHITECTURE.md`](../ARCHITECTURE.md) (model configuration authority)
