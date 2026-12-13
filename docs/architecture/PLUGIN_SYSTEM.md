# Plugin system

## Overview and purpose

Phoenix is plugin-first: backend capabilities (agents, models, tools, memory,
scheduling, protocols, governance, work surfaces) are implemented as plugin
crates composed by a generic host through `phoenix-plugin-sdk` and
`phoenix-plugins`. The host composes, configures, authorizes, discovers,
activates, supervises and routes plugins; it is not supposed to contain
feature-specific logic.

## The SDK is a lifecycle + DI container

It is not a domain-typed plugin API. Extension points are services registered
by name, tools, routes, tasks, seams and effects:

| Extension point | API | SDK location |
|---|---|---|
| Plugin lifecycle | `PhoenixPlugin::{manifest, validate_settings, activate, health_check, deactivate}` | `crates/kernel/phoenix-plugin-sdk/src/plugin.rs:64-80` |
| Tool | `PhoenixTool::{plugin_id, spec, execute, execute_with_context}` | `plugin.rs:11-24` |
| Service (DI) | `PluginContext::{register_service, register_service_key}`, `ServiceKey<T>` | `context.rs:139-157`, `context.rs:60-77` |
| API route | `register_route` / `register_required_route`, `ApiRouteContribution` | `context.rs:174-205`, `routes.rs` |
| Background task | `spawn_task` (requires `tasks.spawn`) | `context.rs:235-241` |
| Shutdown hook | `on_shutdown` | `context.rs:228-233` |
| Reversible effect | `record_effect`, `EffectJournal` | `context.rs:128-137` |
| Event listener | `PluginEvent`, `EventHandler<E>`, `EventBus` | `events.rs:26-59` |
| Capability seam | `SeamRegistry`, `SeamDefinition`, `SeamBinding` | `seams.rs` |

`PluginCategory` is free-form metadata (lowercase strings), not an enum and not
used for routing.

## Host lifecycle

States: `Active`, `Disabled`, `Failed`, `Stopped` (`manifest.rs:75-82`).

1. **Register** — validate manifest, reject duplicate ids (`phoenix-plugins/src/lib.rs:306-314`).
2. **Configure** — per-plugin activation: enabled, order, grants,
   accessible services, settings (`manifest.rs:55-73`).
3. **Compose** — layered composition: defaults → bundles → profile →
   operator → invocation overlays (`composition.rs:80-140`).
4. **Plan** — iterative topological sort with cycle detection and
   disabled-dependency checks (`phoenix-plugin-sdk/src/plan.rs:5-89`).
5. **Preflight** — unknown config ids, dependency closure, all requested
   permissions must be granted, then every `validate_settings` runs before any
   activation (`lib.rs:490-563`).
6. **Activate** — `PluginHost::mount` gives each plugin a `PluginScope` and
   `ScopedContext`; `activate` is wrapped in `catch_unwind`; on failure the
   mount rolls back in reverse order (`lib.rs:469-628`, `915-938`).
7. **Runtime add** — `mount_additional` is the only post-mount operation;
   there is no per-plugin unmount/disable/reload (`lib.rs:630-763`).
8. **Shutdown** — reverse order, bounded by `shutdown_timeout` (default 5 s):
   `deactivate`, scope tasks/cleanups, then kernel release of effects, seams
   and listeners (`lib.rs:831-909`).
9. **Health** — panic-isolated checks with a 5 s timeout (`lib.rs:145-271`).

```mermaid
flowchart LR
  REG[register] --> CONF[configure]
  CONF --> COMP[compose]
  COMP --> PLAN[plan / topo sort]
  PLAN --> PRE[preflight: grants + settings]
  PRE --> MOUNT[mount + activate]
  MOUNT -->|failure| ROLLBACK[rollback in reverse]
  MOUNT -->|success| ACTIVE[Active]
  ACTIVE --> HEALTH[health checks]
  ACTIVE --> SHUT[shutdown reverse order]
```

## Composition mechanisms

1. **Linked in-process plugins** registered in `phoenix-host-composition`
   (`crates/hosts/phoenix-host-composition/src/lib.rs:707-1328`).
2. **Registry packages** installed under `PHOENIX_HOME/plugins/packages/<id>`
   and mounted as `DeclarativePlugin`.
3. **External process plugins** over JSON-RPC stdio with `plugin.toml`
   manifests, mounted from a SHA-256-pinned catalog in production.

## Trust and permissions

- Enforced by the SDK: `services.register`, `tools.register`,
  `routes.register`, `tasks.spawn`, plus `accessible_services` for lookups.
- Every other permission string (e.g. `agents.fleet`, `memory.read`) is
  declared but not enforced.
- In-process plugins are trusted code: no sandbox, seccomp or capability
  boundary.
- External process plugins are contained (job object / process group) and
  their tools are hosted at `RiskLevel::Privileged` or higher; authenticity is
  a SHA-256 catalog pin, with no publisher signatures.

## Current state of the ecosystem

- 88 Phoenix plugin crates (87 in the workspace; `phoenix-workflow` is
  excluded as an orphan).
- `qa/plugin-format-ledger.json`: 86 plugin definitions.
- `qa/plugin-reachability.json`: 19 registered, 36 reachable, 47
  library-only, 0 unreachable, 12 unresolved registration sites (waived
  until 2027-06-30).
- 20 plugin types are exported but never constructed outside their own
  files/tests (e.g. ten `Subagent*ContributionPlugin`s).
- `crates/plugins/tools/phoenix-python/src/lib.rs` is a single
  `#![forbid(unsafe_code)]` line.

## Testing

`phoenix-plugin-sdk` 48 tests, `phoenix-plugins` 126, `phoenix-host-composition`
31 (including full default-composition tests against the external test store).

## Current limitations

- No hot reload in any host (`PluginReloader` is unwired).
- Advanced SDK contracts (event bus, seams beyond one verifier seam, effects)
  have almost no production users.
- No plugin signature/provenance beyond the catalog hash pin.

## Related documentation

- [`PLUGIN_DEVELOPMENT.md`](../development/PLUGIN_DEVELOPMENT.md)
- [`AGENT_RUNTIME.md`](AGENT_RUNTIME.md)
- [`MCP_A2A_ACP.md`](MCP_A2A_ACP.md)
