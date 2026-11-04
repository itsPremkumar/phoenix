# Phoenix plugin system: research and implementation plan

**Research started:** 2026-10-18
**References:** Alpha's local `backend/packages/harness/alpha/extensions/` and `backend/packages/extension-api/`; DeepSeek Harness's public architecture; Extism and Wasmtime documentation. Phoenix's Rust API remains the host boundary; SurrealDB is the primary durable database and SQLite is retained for compatibility/import paths.

## Source findings

### Alpha

Alpha's extension loader reads ordered configuration entries with `enabled`, `required`, private settings and a Python entry point. Its registration registry attributes each contribution to the source extension and builds an immutable runtime view. Failed installs can roll back to a registration mark. The loader records diagnostics and can skip optional failures; required failures stop startup. Alpha explicitly treats installed extensions as trusted operator code, so the Python loader is not a sandbox. Relevant source: `backend/packages/harness/alpha/extensions/loader.py`, `registry.py`, `stack.py`, and `manager.py`.

### DeepSeek Harness

DeepSeek Harness describes plugins as service providers, event contributors and reversible effects mounted into shared context. Models, tools, session persistence, agent loops, scheduling and UI are composed from plugins and configuration layers. Its architecture separates durable session facts from transient process-local stream events and stresses deterministic plugin order. Phoenix adopts those composition and lifecycle ideas, not its TypeScript/Cordis implementation or its compatibility surface. Source: [DeepSeek Harness architecture](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/architecture.md) and [project overview](https://github.com/deepseek-ai/deepseek-harness).

### Safe execution boundary

In-process native plugins have the host process's authority. Phoenix therefore treats Rust plugin implementations linked into the application as trusted code and refuses to load arbitrary native libraries. For third-party or cross-language plugins, a WebAssembly boundary is the preferred future direction: [Wasmtime's security model](https://docs.wasmtime.dev/security.html) isolates guest memory and exposes filesystem access only through granted WASI capabilities; [Extism's plugin SDK](https://docs.rs/extism/latest/extism/) provides a language-neutral WebAssembly ABI and host functions. This remains a researched direction, not a currently implemented sandbox.

## Phoenix design decisions

- Keep the core runtime and durable data path in Rust and SurrealDB. Plugins reuse host repositories instead of adding parallel databases.
- Use explicit plugin IDs, versions, host API versions, dependencies, capabilities, permission requests, operator grants and private settings.
- Validate the full plugin graph and grants before invoking plugin code; mount in deterministic dependency/order sequence.
- Attribute service registrations to their source plugin. Activation failure rolls back registrations and unmounts previously activated plugins in reverse order.
- Give consumers typed services by name and explicit per-plugin service access grants. Duplicate registrations, dependency cycles and API-version mismatch fail closed.
- Keep side effects behind existing Phoenix policy-owned interfaces. A plugin's declared capability is descriptive; it never grants filesystem, network, shell, secret, or database authority by itself.
- Keep durable run and task facts in the selected primary repository, SurrealDB in the production server path. In-memory plugin services, hooks and stream events are process-local and must be reconstructable or reported unavailable after restart.
- Prefer the existing stable Rust extension traits for provider and tool contributions. Do not use `libloading`/native dylibs as a general-purpose plugin boundary.

## Implemented in this slice

`crates/kernel/phoenix-plugins/` provides a reusable in-process plugin contract, manifest/API version validation, dependency ordering, permission grant validation, typed named services, explicit per-plugin service visibility, lifecycle status, and rollback/shutdown. The CLI loads its statically linked filesystem plugin through this host using TOML activation settings, and exposes the startup status snapshot at `GET /api/plugins`. The filesystem plugin contributes `PhoenixTool` implementations through `tools.register`; `phoenix-tools` applies the same policy, timeout and total text/structured-output bounds used by built-ins, and attributes each tool to its plugin. Context-aware tools can receive trusted owner, thread, run and call identity through `PhoenixToolContext`, separately from model arguments; existing tools keep the legacy `execute` contract through the default adapter. Unknown configured plugin IDs fail startup. Source tests cover dependency order, reverse teardown, service cleanup, rejected grants, activation failure, dependency cycles, configuration parsing/rejection, filesystem plugin mounting, the status endpoint and contextual tool dispatch; the latest contextual tests have not been compiled or run.

The host is an extension foundation. Phoenix's existing provider, tool, storage and API implementations have not all been converted to independently selectable plugins yet. There is no external plugin directory loader, signature/allowlist manager, hot reload, UI manager, WASM runtime, cross-process plugin protocol, or plugin data migration lifecycle yet; none is claimed complete.

### The package registry

The operator-lifecycle phase (step 5) has a bounded first slice: a **package registry** of
*declarative* plugins. `crates/kernel/phoenix-plugins/src/registry.rs` owns a directory of packages,
each with a `phoenix-plugin.json` manifest that is validated against the same rules as a
linked plugin. `phoenix plugins packages|search|install|enable|disable|remove` is the whole
lifecycle, and `crates/kernel/phoenix-plugins/src/declarative.rs` mounts an enabled package as a
real plugin whose tools are bounded HTTP requests.

The restriction is deliberate. A declarative package carries no native code, so installing one
cannot execute anything; it starts disabled; enabling it grants exactly the permissions it
declared; its requests pass the egress guard; and its response is bounded. A native or WASM
package loader remains the researched future direction described above. See
[`PLUGIN_REGISTRY.md`](PLUGIN_REGISTRY.md).

## Phased implementation

1. **Kernel and initial composition (implemented):** manifests, dependency graph, scoped typed services, permissions, rollback, lifecycle diagnostics, TOML activation settings, CLI host startup, filesystem tool contribution and read-only status endpoint.
2. **Core capability seams:** migrate provider/model adapters, memory backends, verifier, scheduler and event observers to plugin contributions without weakening their existing authorization/persistence ownership.
3. **Local composition config:** load ordered built-in/linked plugin selections and validated per-plugin settings from `phoenix.toml`; expose active/disabled/failed status through local API and UI.
4. **External sandboxed plugins:** choose one versioned WASM ABI (evaluate Extism versus direct Wasmtime), use capability-limited host calls, time/fuel/memory/output budgets and cancellation; add Rust and Python SDK templates and conformance fixtures.
5. **Operator lifecycle:** local install/enable/disable/upgrade/rollback, compatibility checks, permissions review, SQLite migration namespacing and audit trail. Installation must be explicit because it executes or activates third-party logic.
6. **Verification:** compatibility, malicious-input, permission-denial, timeout/resource exhaustion, crash, rollback, SQLite migration and restart tests before advertising external plugin support.

Do not expose arbitrary plugin install or activation over HTTP. Keep management local to the operator's workstation until authentication and authorization exist.
