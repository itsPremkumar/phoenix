# Rust plugin foundation: implementation status

**Date:** 2026-10-31.
**Status:** first implementation slice; the full plugin-first platform migration is not complete.
**Plan:** [DeepSeek-style Rust plugin plan](../architecture/DEEPSEEK_STYLE_RUST_PLUGIN_PLAN.md).

## Implemented

### Lightweight SDK and compatibility

`crates/phoenix-plugin-sdk` owns the v1 manifest, activation, lifecycle, tool,
context, error, and typed service-key contracts. Existing `phoenix_plugins::*`
imports re-export the same types, rather than maintaining incompatible duplicates.
The SDK's only Phoenix dependency is `phoenix-core`; it contains no database,
network client, or process launcher. Configuration now depends on the SDK.

### Lazy linked factories

`PluginFactory` describes construction separately from activation.
`PluginSet::register_factory` registers an inspectable descriptor without creating
its service. The host checks settings and dependencies before constructors run,
rejects mismatched returned manifests, and disposes rejected instances.

Disabled factories are not instantiated. These are reviewed linked Rust plugins,
not arbitrary dynamically loaded libraries.

### Owned lifecycle resources

Contexts support `on_shutdown`, `spawn_task`, and `cancellation`.
Owned work requires `tasks.spawn`. Effective context grants are limited to the
intersection of operator grants and declared requests.

The host:

- Cancels and joins owned tasks and awaits ordered async cleanup.
- Applies configurable task/cleanup limits and a shutdown deadline.
- Releases task capacity when work completes and retains observed task failures.
- Rejects new registrations/work from stopped contexts.
- Retains provider access during dependent teardown.
- Revokes partial registrations when activation is cancelled or fails.
- Reports cleanup failures and isolates lifecycle panics without returning their payloads.
- Breaks callback/context ownership cycles in the Drop safety net.

Explicit shutdown must be awaited. Drop does not execute asynchronous disposers
or undo external effects. Native non-yielding code remains trusted and cannot be
forcibly interrupted by a Rust future timeout.

### Declarative profiles and bundles

The implemented data model is `PluginComposition`, with optional profile,
bundles, and final overlays. Operations are `enable`, `disable`,
`replace_settings`, and `set_order`.

Order is defaults -> selected bundles -> profile -> explicit operator activation
-> invocation overlays. Settings replacement replaces the entire object.
Patches cannot inject grants, service access, factory paths, or commands.

Compilation validates IDs, versions, dependencies, required registrations, bounds,
and grants without creating factories. Inspection omits private settings and
reports planned/stopped entries, not falsely active plugins.

The host's `PluginSet::require` prevents profiles from disabling mandatory
registrations. Dependency traversal is iterative and preserves the old v1 order.

### Configuration and serving integration

`Config.plugin_composition` is parsed and structurally validated. The CLI tooling
assembly calls `mount_composition`, preserves normalized explicit operator
configuration, and protects the audit registration with `PluginSet::require`.

The configuration tests pass. The serving-path change is source-wired but cannot
be verified end-to-end until the remaining application storage contracts compile.

Example inline configuration:

```toml
[plugin_composition.profile]
schema_version = 1
id = "coding"

[[plugin_composition.profile.overrides]]
id = "phoenix.tools.filesystem"
operation = "set_order"
order = 10
```

Every target must already be registered in the build/composition. This does not
load Rust code from disk or enable an uninstalled capability.

### Build and contract repairs

- Workspace metadata now includes the SurrealDB adapter and SDK: 95 packages.
- Missing regular storage dependencies were declared for active consumers.
- The storage contract crate no longer imports the concrete SurrealDB engine.
- MCP task repository methods now have the async, owner-scoped signatures used
  by their callers and primary adapter.
- MCP task run/call/cancel fields retain optionality; worker counters use `u32`.
- Active process-plugin inventory reports discovered tools, fixing an existing
  failing test, rather than relying on an optional stale manifest list.

## Verified

| Check | Result |
|---|---|
| SDK and host unit/integration tests | 139 passed: 11 SDK, 103 existing host, 2 architecture, 10 composition, 13 lifecycle |
| Configuration composition integration tests | 4 passed |
| MCP task contract integration tests | 4 passed |
| `cargo check -p phoenix-config` | Passed after async storage-contract repair |
| Runnable profile example | Printed `Hello from a Rust plugin` |
| Alternate linked provider example | Printed `Hola` |
| Read-only composition inspection example | Produced the planned order/layers without constructing factories |
| Full CLI check | Blocked in `phoenix-memory`: 286 errors from incomplete storage interfaces/types and resulting trait-bound failures |

The 147 focused tests are not a workspace-wide or production-readiness claim.
Existing unrelated lint warnings remain. No real database migration, restore,
model request, application server, or installed external plugin was run.

## Try the working foundation

From the repository root:

```powershell
cargo test -p phoenix-plugin-sdk -p phoenix-plugins --locked --offline
cargo test -p phoenix-config --test plugin_composition --locked --offline
cargo test -p phoenix-storage --test mcp_task_contract --locked --offline

cargo run -p phoenix-plugins --example profile --locked --offline
cargo run -p phoenix-plugins --example profile --locked --offline -- --inspect
cargo run -p phoenix-plugins --example profile --locked --offline -- examples/plugins/composition/profile-spanish.toml
```

The example requires no credentials, model, database, network, or installed package.

## Remaining gates

1. **Storage baseline:** rebuild the real memory/storage repository contracts and
   row types. Missing examples include `MemoryRow`, `MemoryRecordFilter`,
   `MemoryRecordPatch`, `MemoryConflictRow`, `PendingMemoryProposalRow`, and `Tier`.
   The current `MemoryRepository` also lacks its full async/scoped interface and
   Send/Sync contract. Do not remove host safety bounds or create fake adapters
   merely to make the binary compile.
2. **Primary application parity:** the current `Store` is still a partial key/value
   trait, not the concrete compatibility surface expected by many callers. A
   Surreal-only server and all repository-backed routes remain unverified.
3. **Capability conversion:** models, the default agent driver, context/history,
   orchestration, and application surfaces are not all lazy provider plugins yet.
4. **Versioned/scoped runtime:** v1 plugin-ID dependencies are supported; full
   service-version resolution, owner/agent composition realms, generation leases,
   and general live replacement remain future phases.
5. **Independent loading:** arbitrary native libraries are not loaded. Wasmtime/WIT
   and fully sandboxed external process execution remain separate milestones.
6. **Release evidence:** complete workspace checks, real server/frontend E2E,
   primary-database recovery/restore, and platform smokes before promotion.

No user configuration, credentials, conversation data, or database was overwritten.
