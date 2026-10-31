# Phoenix plugin SDK

Lightweight Rust contracts for reviewed, linked plugins. The SDK contains manifests,
operator activation, scoped context access, typed service keys, lifecycle/factory
traits, composition data, and pure dependency/grant preflight. It does not contain
a database, HTTP client, process launcher, or a native dynamic-library loader.

Existing `phoenix_plugins::PhoenixPlugin`, `PluginContext`, `PhoenixTool`, and related
imports remain compatibility re-exports of these same types. Configuration depends
on the SDK rather than the heavyweight plugin host.

## Author contracts

- Implement `PhoenixPlugin` for lifecycle-managed contributions.
- Implement `PluginFactory` when construction must wait until preflight/dependencies.
- Declare `services.register` or `tools.register` before registering capabilities.
- Obtain explicit `accessible_services` to read another plugin's service.
- Runtime context grants are the intersection of declared requests and operator grants.
- Use `ServiceKey<T>` for typed service access; raw type erasure stays in the backend.
- Use `context.on_shutdown(...)` for an awaited async disposer.
- Use `context.spawn_task(...)` for supervised cooperative work; it requires `tasks.spawn`.
- Observe `context.cancellation()` and keep expensive work bounded.

Callers must await `PluginHost::shutdown`. Drop only cancels/aborts owned work and
releases captured RAII resources; it does not execute asynchronous disposers or undo
external side effects. Cancellation and timeouts cannot forcibly interrupt hostile
non-yielding linked Rust. This is trusted native code, not a sandbox or stable DLL ABI.

## Composition

`PluginComposition` selects ordered bundles, profile overrides, and final overlays.
Patch operations are `enable`, `disable`, `replace_settings`, and `set_order`.
Unknown fields and grant/service-access/factory/command injection are rejected.
Replacement settings replace the whole object; they do not deep-merge.

The host provides approved defaults and explicit operator activation separately.
Order is defaults -> selected bundles -> profile -> operator -> invocation overlays.
Patches never add grants. `PluginSet::require` protects host-required registrations
against profile or legacy disable attempts.

Compilation and inspection do not instantiate factories, load secrets, or start
processes. Inspection reports planned/disabled entries and omits private settings.
The current format composes v1 plugin-ID dependencies; versioned service bindings,
general live replacement, and independent Wasm loading remain future work.

## Runnable example

The [profile example](../phoenix-plugins/examples/profile.rs) uses two real linked
factories and selects only one. From the workspace root:

```powershell
cargo run -p phoenix-plugins --example profile --offline
cargo run -p phoenix-plugins --example profile --offline -- --inspect
cargo run -p phoenix-plugins --example profile --offline -- examples/plugins/composition/profile-spanish.toml
```

It uses no model, database, network, or installed package. Adding a Rust file to a
directory does not load it: a reviewed build must register a linked implementation.
