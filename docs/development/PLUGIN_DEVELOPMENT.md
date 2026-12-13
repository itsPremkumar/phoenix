# Plugin development

## What a plugin is

A Rust crate that implements the plugin contracts in
`crates/kernel/phoenix-plugin-sdk` and is composed by the host
(`crates/kernel/phoenix-plugins` + `crates/hosts/phoenix-host-composition`).

The SDK is a lifecycle + dependency-injection container. A plugin can:

- provide services under typed `ServiceKey<T>` keys,
- register tools (`PhoenixTool`),
- contribute API routes under `/api/plugins/<plugin-id>/…`,
- spawn background tasks and register shutdown cleanup,
- record reversible effects,
- listen to events and bind capability seams.

## Contract methods

`PhoenixPlugin` (`crates/kernel/phoenix-plugin-sdk/src/plugin.rs:64-80`):

| Method | Purpose |
|---|---|
| `manifest()` | Identity, version, requested permissions, category metadata |
| `validate_settings(settings)` | Reject invalid configuration **before** activation |
| `activate(ctx)` | Register services/tools/routes/tasks |
| `health_check()` | Report health (panic-isolated, 5 s timeout) |
| `deactivate()` | Release resources |

`PhoenixTool` (`plugin.rs:11-24`) exposes `plugin_id`, `spec`, `execute` and
`execute_with_context`.

## Steps

1. **Create the crate** under `crates/plugins/<category>/<name>` with a
   `Cargo.toml` inheriting workspace package fields and `[lints] workspace = true`.
2. **Depend on `phoenix-plugin-sdk`** (and contracts you need), not on host
   crates.
3. **Implement `PhoenixPlugin`.** Keep business logic in the plugin, not in
   the host.
4. **Declare the manifest** with only the permissions you actually use
   (`services.register`, `tools.register`, `routes.register`, `tasks.spawn` are
   enforced; other permission strings are metadata today).
5. **Add the crate to the workspace** (`Cargo.toml` members and
   `[workspace.dependencies]` if shared).
6. **Register it in composition** (`crates/hosts/phoenix-host-composition`) or
   document why it is library-only.
7. **Test it** (unit + at least one lifecycle test through `PluginHost`).
8. **Add a `docs/PLUGIN_MIGRATIONS.md` row** only if you remove/replace an
   existing plugin surface.

## Composition

`PluginComposition` layers: defaults → bundles → profile overrides → operator
config → invocation overlays. Example profile:
`crates/examples/plugins/composition/profile.toml`. A declarative package
plugin example lives at `examples/plugins/acme-status/phoenix-plugin.json`.

## Lifecycle rules

- `validate_settings` runs for every plugin before any activation; never do
  I/O in it.
- `activate` failures roll back the whole mount; clean up what you registered.
- Use `spawn_task` for background work (it is cancelled on shutdown) instead
  of raw `tokio::spawn`.
- Register `on_shutdown` cleanup for external resources.
- Respect the shutdown timeout (5 s default).

## Permissions and trust

- In-process plugins are trusted code: there is no sandbox.
- External process plugins speak JSON-RPC over stdio, are pinned by a SHA-256
  catalog, and their tools are hosted at `RiskLevel::Privileged` or higher.
- Do not request permissions you do not use; the host may auto-grant requested
  permissions for builtins.

## Testing

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo nextest run -p <plugin-crate> -j 1
```

Look at `phoenix-plugin-sdk` tests (48) and `phoenix-plugins` tests (126) for
lifecycle, scoping, rollback and external-process examples.

## Known pitfalls

- Adding a plugin type without registering it makes it "library-only"; the
  reachability gate will not fail, but it will not run either.
- The host has no hot reload: `phoenix.toml.example`'s "without a restart"
  claim is stale.
- Do not add feature-specific logic to host crates.

## Related documentation

- [`../architecture/PLUGIN_SYSTEM.md`](../architecture/PLUGIN_SYSTEM.md)
- [`CONTRIBUTION_WORKFLOW.md`](CONTRIBUTION_WORKFLOW.md)
- [`../PLUGIN_MIGRATIONS.md`](../PLUGIN_MIGRATIONS.md)
