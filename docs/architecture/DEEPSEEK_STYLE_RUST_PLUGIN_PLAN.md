# Phoenix: DeepSeek-style, Rust-first plugin architecture plan

**Status:** staged implementation started; SDK/lifecycle/composition foundation verified, full platform migration incomplete.
**Prepared:** 2026-10-31.
**Checkout inspected:** `620e04d6e9a789d6dc99f3df7ad696720819f280`.
**Scope:** Phoenix's Rust runtime, composition, extensions, persistence, protocols, and existing frontend integration.
**Relationship to existing plans:** a decision-oriented implementation supplement to [PLUGIN_FIRST_PLATFORM.md](PLUGIN_FIRST_PLATFORM.md) and [PHOENIX_MODULAR_PLATFORM_IMPLEMENTATION_PLAN.md](../PHOENIX_MODULAR_PLATFORM_IMPLEMENTATION_PLAN.md), not a replacement for accepted storage, ownership, or security decisions.

**Implementation update:** see [Rust plugin foundation status](../implementation/RUST_PLUGIN_FOUNDATION.md) for code, verified checks, runnable examples, and remaining build blockers. The initial checkout inventory below remains a historical baseline, not a claim that every proposed capability is now implemented.

## Executive decision

Make **every independently configurable runtime capability a lifecycle-managed plugin**, while retaining a small Rust kernel that owns composition, identity, capability enforcement, admission, and resource supervision.

Adopt DeepSeek Harness's architectural ideas, not its TypeScript/Cordis runtime:

- Services are contracts, not concrete implementations imported by every consumer.
- Plugins contribute services, tools, hooks, context sections, jobs, and surface metadata.
- Applications are compositions of ordered bundles, profile settings, and explicit overrides.
- Registrations and owned resources have a reversible lifecycle.
- Model-visible context has an attributable, reconstructable local history.
- Agents can use scoped compositions without gaining additional authority.

**Recommended execution model:** reviewed built-ins remain linked native Rust; declarative and process packages retain their existing adapters; independently loadable third-party Rust plugins eventually use WebAssembly components with a versioned host interface. Do not introduce arbitrary DLL/SO loading.

**Recommended migration:** extend the existing `PhoenixPlugin`, `PluginContext`, `PluginHost`, `PluginSet`, `PhoenixTool`, repository traits, and provider abstractions. Do not build a competing second plugin host or rewrite the entire application at once.

## Contents

1. [Scope and success criteria](#1-scope-and-success-criteria)
2. [Current checkout and baseline findings](#2-current-checkout-and-baseline-findings)
3. [DeepSeek concepts to adopt](#3-deepseek-concepts-to-adopt)
4. [Target architecture](#4-target-architecture)
5. [Rust plugin formats and ABI](#5-rust-plugin-formats-and-abi)
6. [Crate and file ownership](#6-crate-and-file-ownership)
7. [Plugin contracts and SDK](#7-plugin-contracts-and-sdk)
8. [Lifecycle, dependency resolution, and resources](#8-lifecycle-dependency-resolution-and-resources)
9. [Profiles, bundles, configuration, and grants](#9-profiles-bundles-configuration-and-grants)
10. [Capability migration map](#10-capability-migration-map)
11. [Agent loop, tools, and event history](#11-agent-loop-tools-and-event-history)
12. [Storage and canonical data](#12-storage-and-canonical-data)
13. [API, frontend, and integrations](#13-api-frontend-and-integrations)
14. [Safe plugin authoring and future Wasm](#14-safe-plugin-authoring-and-future-wasm)
15. [Phased implementation roadmap](#15-phased-implementation-roadmap)
16. [Verification and release gates](#16-verification-and-release-gates)
17. [Operations, rollback, and risk register](#17-operations-rollback-and-risk-register)
18. [First implementation slice and decisions](#18-first-implementation-slice-and-decisions)
19. [Sources and verification record](#19-sources-and-verification-record)

## 1. Scope and success criteria

### What fully plugin-based means

Each runtime subsystem has a stable contract, an implementation provider, validated configuration, declared dependencies, an owned lifecycle, observable availability, and a real consumer. The default agent loop itself must be replaceable; plugins are not limited to tools attached to a permanently hard-coded loop.

At completion:

1. The executable selects a composition; it does not manually construct every business service.
2. Models, tools, agent drivers, prompt/context assembly, compaction, memory strategies, storage adapters, orchestration, protocols, observability, and application surfaces are registered capabilities.
3. Defaults reproduce existing configured behavior; unrelated plugin toggles do not remove existing capabilities.
4. Disabling an optional capability makes callers report unavailable, not silently reconstruct a fallback behind the host.
5. A profile cannot start without its required storage, run journal, policy, and execution capabilities.
6. Every contribution has an owner and exact cleanup boundary.
7. All normal plugin tool calls use the same authorization, approval, cancellation, sandbox, output, and accounting pipeline.
8. SurrealDB remains the primary application database. Plugins do not open competing application databases.
9. Existing API routes, tool names, persisted records, and frontend behaviors survive through compatibility adapters.
10. A plugin is complete only when it is composed, consumed, persisted correctly, and tested in the real entry path.

### What should not become a plugin

Pure IDs, errors, DTOs, math/string helpers, parsers, foundational algorithms, and small utilities remain ordinary Rust libraries. A plugin owns meaningful behavior, not every function or source file.

The trusted enforcement boundary remains mandatory. Policy and sandbox implementations can be provider plugins, but plugin code cannot remove the host checks, self-grant authority, or disable required policy enforcement.

### Non-goals

- Rewriting Rust into TypeScript or embedding Cordis/Node as Phoenix's core.
- Replacing the Next.js/React frontend with a new framework.
- Making downloaded native libraries execute inside the server.
- Automatically compiling or executing third-party code at install time.
- Treating process isolation as filesystem/network sandboxing.
- Removing SQLite compatibility or old data before migration and restore tests pass.
- Claiming that a registration rollback reverses arbitrary external side effects.
- Automatically uploading sessions, source code, credentials, or plugin inventories to DeepSeek.

## 2. Current checkout and baseline findings

### Inspection and verification boundary

The initial working tree was clean. The following read-only command succeeded:

```powershell
cargo metadata --no-deps --format-version 1 --locked --offline
```

It reported **93 workspace members**. This includes automatically included path packages; counting only the explicit root member list is not sufficient. Workspace manifests declare Rust 2021 and a Rust version of 1.82; `rust-toolchain.toml` selects `stable`.

No workspace compilation, Rust tests, live database migration, or browser E2E was run for this planning task. A successful metadata query is not a successful build. Older verification claims in existing documents are not evidence for this checkout.

### Source-backed starting point

| Area | Existing source | Consequence for the plan |
|---|---|---|
| Linked plugin host | `phoenix-plugins/src/lib.rs`: manifests, grants, typed services/tools, ordering, rollback, shutdown | Extend this host rather than replacing it |
| Composition helpers | `PluginSet`, `SharedServicePlugin<T>` | Reuse them; wrapping a preconstructed service is only an intermediate migration step |
| Plugin activation | `PluginActivation`: `enabled`, `order`, `grants`, `accessible_services`, `settings` | Preserve old TOML while adding a versioned composition layer |
| Current lifecycle status | `Active`, `Disabled`, `Failed`, `Stopped`; health reported separately | New transitions and applied generations require additive/versioned metadata |
| Declarative packages | `registry.rs`, `declarative.rs`, `phoenix-plugin.json` | Preserve package behavior and explicit local operator lifecycle |
| Process plugins | `host.rs`, `manifest.rs`, `catalog.rs` | Preserve protocol compatibility; unify inventory and improve enforcement |
| Providers | `ChatProvider`, `ModelRouter`, `CapabilityRegistry` | Existing seams are reusable, but provider construction is not uniformly plugin-driven |
| Tools | `ToolRegistry`, `PhoenixTool`, `ToolBundlePlugin`, `ToolInvocation`, `ToolOutcome` | Migrate all tool families through the existing governed dispatch path |
| Existing feature plugins | Memory, cognition, Letta, graph, middleware, bot modes, delegation, subagents, swarm, durable harness | Complete their wiring rather than reimplementing their domain logic |
| Main assembly | `phoenix-cli/src/serve.rs` and `setup.rs` | Move manual service construction into a validated factory/catalog composition |
| Primary agent | `phoenix-agent::AgentRunner` | Wrap and extract the existing driver incrementally |
| Agent runtime names | `phoenix-agent-runtime` is a separate Prime Agent loop; `phoenix-runtime` provides lifecycle helpers | Do not assume similarly named crates are interchangeable or all are live server drivers |
| Event abstractions | `phoenix-events` has log, streams, and audit vocabulary | Reuse types where suitable; validate their actual persistence boundary |
| API and UI | Axum, `AppState`/`Extras`, Next relay, frontend plugin inventory | Retain routes and UI contracts while replacing underlying service resolution |

### Concrete gaps to address

1. **Build graph:** `serve.rs` references `phoenix_storage` and `phoenix_storage_surrealdb`, but the inspected CLI manifest declares neither directly. The SurrealDB adapter is present on disk but absent from the metadata package list. Repair and verify this graph before migrating runtime behavior; this is an inspection finding, not captured compiler output.
2. **Storage bootstrap:** the server calls `Store::new` before selecting the engine. A Surreal composition still needs the compatibility Store. Do not describe the current server as Surreal-only.
3. **Linked host behavior:** it rejects a second mount while active, and any linked activation failure rolls back the mounted set. Required/optional recovery, single-plugin replacement, and safe live recomposition are not current guarantees.
4. **Dependency semantics:** manifests currently use plugin ID strings, not a unified cross-runtime, versioned plugin-and-service dependency graph.
5. **Registry identity:** typed services use `(name, TypeId)` keys. Provider registries can replace a same-named provider. Define collision and explicit replacement rules before making these the universal composition surface.
6. **Resource ownership:** context cleanup currently removes services/tools. Background tasks, listeners, subscriptions, adapters, and stale cloned handles need a uniform effect scope and generation lease model.
7. **Preconstruction:** the CLI constructs models, memory, graph, and repositories before registering many wrappers. Target factories must own construction and teardown, not only inventory.
8. **Event durability:** `phoenix_events::DurableEventLog` contains an in-memory `VecDeque` and sequence counter. Its name is not proof of crash durability; persistent run facts must use the actual primary repositories.
9. **Subagent duplication:** the standalone subagent runtime/store and the established AgentRunner child/run history overlap. Unify authority before switching the default executor.
10. **Process trust:** process tools have a host-imposed privileged risk, but manifest filesystem/network labels are not OS grants. `StdioTransport::start_in` inherits ambient environment, and catalog-enforced mounting is an explicit path rather than a universal guarantee.
11. **API trust:** contributed routers are merged after core auth middleware and must enforce their own credentials. Current namespace metadata does not inspect every path in an opaque Axum router.
12. **Configuration reload:** the watcher validates a candidate and updates `LiveConfig`; its documentation explicitly says model/provider connections wait for a new process. General plugin HMR must not be claimed from this watcher alone.

These are migration gates. This document does not fix or delete the existing implementations.

## 3. DeepSeek concepts to adopt

| DeepSeek idea | Phoenix equivalent | Rust-specific adaptation |
|---|---|---|
| Cordis context | Evolved `PluginContext` plus typed capability handles | Keep type erasure inside the registry, not across domain APIs |
| Service definition/provider/consumer | Existing Rust traits, provider plugins, API/tool consumers | Use `Arc<dyn Trait>` or typed wrappers behind stable contracts |
| Reactive dependencies | Dependency planner and scoped runtime generations | Explicit cancellation, quiescence, leases, and dependent restart |
| Reversible effects | Host-owned registration/resource scope | Explicit async shutdown; `Drop` is only a safety net |
| Profiles and ordered bundles | TOML compositions and reviewed built-in factory catalog | No `!!js`, evaluated expressions, or module path execution |
| Replaceable loop | `AgentDriver` contract and default AgentRunner adapter | Host retains IDs, budgets, admission, journal, and tool authority |
| Durable session facts | Canonical run/conversation/context history | Reuse repository contracts; do not introduce a parallel session database |
| Agent presets | Scoped composition over bot/preset/role contracts | Presets narrow policy and remain distinct from permission modes |
| PTC/Code Mode | Existing `phoenix-code-mode` and governed dispatch | Every nested call follows the same host gates and receipts |
| Plugin UI | Existing Integration view plus bounded declarative metadata | No arbitrary third-party JavaScript in the authenticated browser origin |

Do not copy preview API churn, unsafe native loading assumptions, install-time execution, or default external session-log uploads.

## 4. Target architecture

```text
phoenix executable / existing frontend
                 |
                 v
Profile compiler + built-in factory catalog + package inventory
                 |
                 v
Plugin kernel
  graph validation / grants / scopes / generations / effects / diagnostics
                 |
                 v
Required host capabilities
  identity + admission + policy + budgets + journal + primary repositories
                 |
       +---------+-----------+---------------------+
       |                     |                     |
       v                     v                     v
Agent driver plugins    Application surfaces   Background/orchestration
prompt/context/loop     HTTP/TUI/ACP/SDK        jobs/cron/swarm/workflows
       |
       +--> model router --> provider plugins
       +--> tool dispatcher --> capability/tool plugins
       +--> memory and knowledge providers
       +--> scoped subagent compositions
                 |
                 v
Selected primary storage adapter
  shared SurrealDB handle + repository contracts + migrations/recovery
```

The dependency direction is **contracts -> implementations -> composition**, where arrows in that phrase indicate construction layering, not a requirement for low-level contracts to import implementations. The kernel must not import concrete agent/model/memory/API/CLI implementations. The composition root selects factories; API and tool consumers use domain interfaces.

Two graphs must be visible separately:

- **Build graph:** Rust crate/feature dependencies; linked code availability depends on the binary build.
- **Runtime graph:** selected plugins, provided/required services, ownership, grants, and scopes.

A linked plugin can be built but disabled. A package can be installed but inactive. A manifest can be valid but unsupported by this build. None of those is equivalent to a healthy, usable capability.

## 5. Rust plugin formats and ABI

| Format | Recommended role | Loading and trust | Reload reality |
|---|---|---|---|
| Linked Rust | Built-ins and reviewed performance-sensitive services | Compiled into Phoenix; trusted Host authority | Config/provider instance replacement can be added; new Rust source requires rebuilding the binary |
| Declarative package | Bounded HTTP/allowlisted-command tools and metadata | Host interprets validated data | Recompose validated registrations once draining exists |
| Rust process plugin | Existing independent executables and cross-language bridges | Versioned IPC; OS isolation depends on the configured runner | Restart the child and replace its generation safely |
| Rust Wasm component | Future independently distributed third-party logic | Versioned WIT imports; capability-limited host functions | Replace instances after quiescence and validation |
| Native DLL/SO/dylib | Not part of this plan | Native pointers, Rust ABI/layout, allocator, unwinding, and unload hazards | No safe arbitrary hot-unload promise |

Normal Rust trait objects, `Arc`, futures, `String`, and concrete type layouts are not a stable independently compiled plugin ABI. A C ABI could be designed for reviewed native interoperability, but would remain trusted arbitrary code, require explicit ownership/unwinding rules, and conflict with Phoenix's current refusal of arbitrary native loading.

**Therefore:** plugin-first built-ins are achievable without dynamic loading. Independent third-party Rust loading is a separate Wasm/process milestone. Neither should be represented as the other.

## 6. Crate and file ownership

### Keep existing domain ownership

| Owner | Target responsibility | Migration style |
|---|---|---|
| `phoenix-core` | Policy-neutral IDs, errors, domain values | Remains a library; no provider/HTTP/database implementation dependencies |
| `phoenix-contracts` | Existing operator/UI projection contracts | Preserve its purpose; do not turn it into a giant plugin implementation crate |
| `phoenix-plugins` | Kernel, registries, composition primitives, runtime adapters | Extend and internally modularize; preserve public re-exports |
| `phoenix-config` | Load/validate legacy configuration and new composition inputs | Consume lightweight plugin configuration contracts rather than heavyweight runtime implementations |
| `phoenix-models` | Provider traits, adapters, routing, capability checks, usage | Add provider/router plugin factories around existing implementations |
| `phoenix-tools` | Tool registration and governed dispatch | Separate registry/executor core from feature bundles without duplicating tools |
| `phoenix-agent` | Default driver, prompt/context, approvals, delegation facade | Adapt AgentRunner first; extract seams with behavioral parity tests |
| `phoenix-events` | Event vocabulary, stream/access rules, observer interfaces | Distinguish ephemeral buffers from persistent repository adapters |
| `phoenix-storage` | Repository contracts and explicit SQLite compatibility | Remove mandatory concrete Store requirements from migrated entry paths |
| `phoenix-storage-surrealdb` | Primary connection, repositories, schema/migrations | Complete build membership and one-handle injection before claiming live parity |
| `phoenix-memory`, `phoenix-cognition`, `phoenix-letta`, `phoenix-graphrag` | Memory/knowledge behavior and providers | Extend existing plugins over the shared primary repositories |
| `phoenix-subagents`, `phoenix-orchestrator`, `phoenix-swarm` | Child runtime and orchestration policies | Resolve overlapping history before changing the default executor |
| `phoenix-runtime`, `phoenix-unified-exec`, `phoenix-sandbox` | Supervision, execution-world and confinement backends | Reuse process containment and platform-specific limitations |
| `phoenix-api` | Axum transport, route policy, DTOs, surface adapters | Consume host-selected services; preserve compatibility routers |
| `phoenix-cli` | Executable, built-in factory catalog, command-to-profile selection | Be the process composition root, not the owner of feature implementations |
| `apps/frontend` | Existing React UI, Next relay, browser-specific state | Consume measured capabilities and bounded declarative UI metadata |

### Minimal additions

One new lightweight crate is justified: **`phoenix-plugin-sdk`** (implemented in the first foundation slice). It holds public lifecycle/configuration/registration contracts and author helpers that previously dragged the whole host into consumers. It must not depend on CLI, API, concrete models, memory, SurrealDB, HTTP clients, or process launching.

Keep existing imports such as `phoenix_plugins::PhoenixPlugin` working through re-exports/adapters during migration. Domain-specific interfaces remain in suitable low-level domain modules; the SDK's generic registry must not import those implementations.

A separate **`phoenix-plugin-wasm`** adapter crate is optional later, so Wasmtime does not become a mandatory dependency of every build. Add a dedicated platform/composition crate only if multiple real entrypoints need it; do not create one merely to move code around.

### Proposed internal layout

The following is a target layout, not a list of existing files:

```text
crates/kernel/phoenix-plugin-sdk/src/
  manifest.rs        versioned descriptors, dependencies, resource declarations
  context.rs         scoped registration and capability access contracts
  lifecycle.rs       plugin/factory interfaces and state/error vocabulary
  service.rs         typed keys, ownership, contract versions, leases
  effects.rs         registration/task/subscription ownership
  metadata.rs        bounded configuration, command, and UI metadata

crates/kernel/phoenix-plugins/src/
  kernel/            validation, dependency plan, activation, rollback, shutdown
  composition/       profiles, bundle patches, deterministic compiled plans
  registries/        services, tools, observers, commands, surfaces, factories
  runtimes/          linked/declarative/process adapters
  diagnostics/       desired/applied state, health, compatibility, redaction
  lib.rs             compatibility re-exports and small public facade

crates/hosts/phoenix-cli/src/composition/
  catalog.rs         reviewed linked factories available in this binary
  legacy.rs          current phoenix.toml -> composition compatibility adapter
  profiles.rs        command-to-surface profile selection
  boot.rs            preflight, primary storage, activation, readiness, shutdown

config/bundles/      shipped, versioned composition data
examples/plugins/   author examples and manifests, no credentials
docs/architecture/  current architecture and migration evidence
```

Do not move every existing file in the first PR. Extract one boundary, retain a forwarding facade, update callers, and verify it. Architecture dependency matrices and source-budget ratchets must be updated with evidence, not disabled.

## 7. Plugin contracts and SDK

### 7.1 Descriptor contract

Keep the existing manifest identity and compatibility surface. Add a versioned descriptor for new semantics rather than silently changing what API version 1 means.

| Field | Purpose | Required rule |
|---|---|---|
| `schema_version` | Descriptor serialization format | Unknown major formats are refused |
| `id`, `version`, `api_version` | Stable identity and compatibility | New descriptors use parsed SemVer; old accepted manifests retain explicit compatibility behavior |
| `runtime_kind` | Linked, declarative, process, or Wasm | Never infer trust from file extension or a display name |
| `category`, `subcategory` | Inventory taxonomy | Metadata only; not an authorization grant |
| required/optional plugin dependencies | Versioned ordering and activation needs | Cycles and incompatible versions are explicit errors |
| required/optional services | Capability and contract-version requirements | Resolve an unambiguous selected provider before activation |
| `provides` | Offered capabilities and interface versions | Verify against actual registrations |
| requested permissions | Authority requested by the author | Distinct from operator grants |
| settings schema/version | Validation and migration of settings | Unknown fields and invalid values fail preflight |
| resource limits | Time, concurrency, queues, outputs, tasks, guest memory/fuel | Effective limit is the intersection with host ceilings |
| lifecycle/reload policy | Restart-only, reconfigure, replace-at-boundary | Cannot promise hot reload for a stateful backend without a migration/drain protocol |
| provenance | Build/package digest, source, signer where supported | Signatures identify a publisher; they do not prove safe code |

`required` is a property of a profile's selection, not a package's self-declared ability to force itself into every application. The host maintains the mandatory capability set for each surface.

### 7.2 Author-facing lifecycle

Retain the current entrypoint behavior:

```text
PhoenixPlugin
  manifest()
  validate_settings(settings)
  activate(plugin_context)
  health_check()
  deactivate()
```

Add a **side-effect-free descriptor/factory catalog**. A factory's descriptor can be inspected without constructing a database connection, starting a worker, or contacting a provider. Instance creation occurs only after graph, settings, grants, and compatibility preflight.

The first adapter can construct today's plugin implementations. Later factories move service creation into dependency-managed activation. `SharedServicePlugin<T>` remains useful for already-owned services but is not the final answer to every lifecycle problem.

New lifecycle methods must use a new interface or compatibility defaults; do not break existing plugin implementations by adding required methods without a migration window.

### 7.3 Context and typed services

Evolve `PluginContext`, rather than replacing it with unrestricted global state. It supplies:

- Plugin ID, instance ID, profile ID, scope ID, generation, validated settings.
- Typed service access granted to the consumer.
- Registration methods for services, tools, observers, commands, context sections, and metadata.
- An owned cancellation token, bounded task supervision, and an effect scope.
- Narrow repository/secret/egress capabilities instead of a universal raw database or credential handle.

The target key includes scope, capability identity, interface major version, and provider identity. A domain consumer uses a typed `ServiceKey<T>`/handle. `Any` downcasting may remain an internal implementation detail for linked Rust; ordinary callers must not pass untyped maps between every subsystem.

Rules:

1. A singleton binding has one selected provider per scope and interface.
2. Multiple named providers can coexist in a declared registry.
3. Duplicate registration fails unless an explicit, preflighted replacement operation names the current provider and generation.
4. Aliases point to the same instance and retain the same ownership; they do not create another authority.
5. A plugin cannot read arbitrary services just because it is in the same dependency graph.
6. No mutex/RwLock is held across plugin callbacks or `.await`.
7. The consumer acquires a generation lease for an operation; stale handles cannot create new operations after revocation.
8. Existing in-flight leases keep required providers alive until their documented drain boundary.

These rules govern cooperative trusted native code. They do not sandbox a hostile linked plugin that bypasses the SDK.

### 7.4 Invocation context

Reuse the existing `ToolInvocation`/`ToolOutcome` identities and cancellation channel. `PhoenixToolContext` currently carries owner/thread/run/call IDs; add a compatible richer invocation contract for plugins that need cancellation, deadline, origin, profile generation, and resource budget.

Do not place these trusted values in model-controlled arguments. A repository write requiring an owner must reject an invocation with no authenticated owner, not substitute another user's identity.

### 7.5 Narrow domain seams

The names below describe proposed interfaces, not claims of APIs already present:

| Contract family | Existing seed | Target behavior |
|---|---|---|
| Agent driver/factory | AgentRunner | Execute/resume/cancel using host-issued run context |
| Prompt section/context provider | Stable prompt, context files, archive, memory assembler | Ordered, provenance-aware contributions with bounded size |
| Model provider/router | ChatProvider, ModelRouter | Streaming, capability validation, usage, retries, explicit routing |
| Tool definition/executor | PhoenixTool, ToolRegistry, ToolOutcome | Validated definitions and one governed dispatch pipeline |
| Repository provider | Existing repository traits | One selected backend with owner-scoped methods and transactions |
| Memory strategy | Existing retrieval/reranking/context/consolidation types | Compose behavior over shared records without cloning persistence |
| Subagent provider | DelegationProvider and subagent extension traits | Local/external execution, continuation capabilities, result collection |
| Jobs/workflows | Current scheduler/orchestrator/automation types | Lease-fenced work, cancellation, idempotency, recovery |
| Observers | Existing tracing/events/usage sinks | Bounded read-only observations; no ability to widen policy |
| Surface contribution | Existing API routes, commands, frontend inventory | Host-authorized handlers or declarative metadata |

Define object-safe async contracts using the project's existing async-trait/boxed-future patterns where dynamic dispatch is required. Keep transport-specific details out of the lifecycle SDK.

## 8. Lifecycle, dependency resolution, and resources

### 8.1 Activation algorithm

```text
Discover descriptors without executing plugins
  -> normalize legacy manifests
  -> validate schema, IDs, versions, settings, build/platform support
  -> resolve plugin and service dependencies
  -> validate selected providers, grants, and host-required capabilities
  -> build deterministic activation plan
  -> instantiate selected factories in dependency order
  -> activate into staged owned scopes
  -> perform bounded readiness checks
  -> publish the complete runtime generation
  -> accept requests
```

The primary storage provider is a trusted bootstrap capability: its descriptor/configuration validates before opening the database, and the host does not execute third-party factories while discovering durable grant/install state. Document this bootstrap boundary explicitly to avoid a circular requirement where opening the grant store first requires reading grants from that same store.

Required plugins failing preflight/activation/readiness stop the profile. An optional plugin failure can leave independent branches usable, but every dependent branch must become unavailable with the root cause. A disabled required provider is a configuration error, not a reason to substitute another backend.

Deterministic order uses dependency edges first, then explicitly declared order and stable ID. Registration/hash-map iteration order must not decide routing or prompt order.

### 8.2 State model

Target states:

```text
discovered -> validated -> waiting_dependencies -> activating -> active
                           |                       |            |
                           +-> blocked             +-> failed   +-> degraded
active/degraded -> quiescing -> stopped
disabled remains visible without invoking its factory
```

Keep lifecycle state distinct from health, desired configuration, and applied generation. The existing four serialized states remain supported through compatibility fields; future enum values must not be coerced into a successful known state by clients.

Readiness is a real capability check, not a default method returning success. Process liveness is not protocol readiness. An unhealthy observer does not automatically remove a critical storage provider; recovery policy belongs to the host.

### 8.3 Owned effect scope

Every registration returns an exact owner/instance/generation token. The scope owns:

- Services, provider entries, tools, aliases, and prompt sections.
- Commands, API metadata/handlers, and UI metadata.
- Event subscriptions and bounded callback queues.
- Supervised Tokio tasks, timers, workers, child processes, sockets, and watchers.
- Per-agent resources and explicitly acquired service leases.

If activation fails, remove only that scope's contributions, stop its tasks, and release staged resources. Then unwind dependent activations in reverse dependency order. Report cleanup failures separately from the original activation failure.

Rust `Drop` cannot perform arbitrary awaited shutdown. Provide explicit `quiesce()`/`shutdown()` futures and keep cancellation/process-tree termination in Drop only as a safety net. Async timeouts cannot kill non-yielding hostile native code; linked plugins remain trusted and expensive/untrusted work belongs in a process or guest runtime.

### 8.4 Shutdown and replacement

1. Close admission for the affected profile/capability generation.
2. Deny new leases and new dependent work.
3. Cancel or drain existing work according to the declared policy and grace period.
4. Settle tool/run receipts; interrupted external effects become indeterminate where appropriate.
5. Stop consumers before their providers.
6. Keep provider access needed for consumer teardown available until teardown completes.
7. Flush required durable state, unregister exact contributions, and close resources.
8. Publish stopped state and retain the failure history.

A stale cached `Arc` is not automatically revoked when a registry entry is removed. New SDK operations need generation/lease checks, and actual callers must stop caching unrestricted handles indefinitely. Existing cloned ToolRegistry handlers and health-checker snapshots need explicit migration tests.

### 8.5 Scoped composition

Use installation/profile, owner/workspace, agent/session, and invocation scopes. A child sees the permitted inherited services plus its own overrides; it does not gain access to another owner's instances. Stateful factories create per-run state where necessary instead of sharing loop-detection/budget counters between unrelated runs.

If a provider disappears, dependents quiesce. They can restart only after a compatible replacement is healthy and a validated new generation is published. A scope realm is a routing/lifecycle boundary, not a security sandbox for native Rust.

## 9. Profiles, bundles, configuration, and grants

### 9.1 Profile model

A profile names ordered bundles, selected providers, local overrides, and required application capabilities. Initial target profiles are `web`, `headless`, `tui`, `acp`, and `automation`, implemented only as each real entry path is adapted. SDK/desktop profiles should not be advertised before their actual carriers exist and are verified.

The current CLI does not already implement all the commands or manifest formats below. They are target interfaces.

```text
$PHOENIX_HOME/
  profiles/<name>/profile.toml
  profiles/<name>/overrides.toml
  packages/<plugin-id>/<version>/...
  composition.lock
```

Respect existing Phoenix home discovery rather than inventing a competing home. Preserve current `phoenix.toml` behavior through a legacy-to-profile adapter. Do not replace or overwrite the user's actual local configuration during this planning task or an automatic upgrade.

### 9.2 Bundle model

A bundle is versioned composition data selecting known plugins/factories and validated settings. It is not executable installation logic and must not be confused with today's tool-only declarative package.

Target bundles include:

- `phoenix.bundle.core`: primary repositories, journal, policy, model/tool registries, default driver.
- `phoenix.bundle.coding`: existing filesystem/process/code capability set.
- `phoenix.bundle.research`: current web/research/knowledge capabilities.
- `phoenix.bundle.memory`: existing memory/cognition/Letta strategy selections.
- `phoenix.bundle.orchestration`: selected subagent/workflow/scheduler/swarm providers.
- `phoenix.bundle.web`: existing API transport and bounded UI metadata.

These IDs are proposed. Catalogs must identify the actual build/runtime availability of every referenced factory. A bundle cannot dynamically load an arbitrary Rust module path.

### 9.3 Patch precedence

Apply in this order:

1. Shipped core/default bundle data.
2. The selected profile's bundles in declared order.
3. Profile-specific overrides.
4. Resolved legacy/operator configuration, respecting the current Config loader's precedence.
5. Explicit invocation overlays in command-line order.

Agent presets create a separate scoped composition over the resulting profile; they are not another opportunity to override global grants or storage identity.

Adopt an explicit **whole-settings replacement** operation, like DeepSeek's whole-config patch rule. If a row replaces settings, it must restate values it wants to preserve. Do not introduce ambiguous recursive merges where an old security value survives unexpectedly. Separate enable/disable, provider selection, and settings replacement operations.

Identity, requested capability metadata, source digest, and operator grants are not ordinary patchable plugin settings. Changing runtime/source/provider identity requires a validated replacement and any necessary new approval.

### 9.4 Proposed configuration example

This illustrates the new composition schema. It is **not accepted by today's Config parser** until the relevant implementation phase lands:

```toml
schema_version = 1
id = "web"
bundles = ["phoenix.bundle.core", "phoenix.bundle.coding", "phoenix.bundle.web"]

[bindings]
"agent.driver" = "phoenix.agent.loop.default"
"storage.primary" = "phoenix.storage.surrealdb"
"models.router" = "phoenix.models.router.default"

[[overrides]]
id = "phoenix.agent.loop.default"
operation = "replace_settings"

[overrides.settings]
max_steps = 40
request_timeout_seconds = 120

[[overrides]]
id = "phoenix.models.provider.openai_compatible"
operation = "replace_settings"

[overrides.settings]
provider_id = "company_gateway"
base_url = "https://gateway.example/v1"
credential_ref = "env:PHOENIX_GATEWAY_API_KEY"
```

Plugin-owned settings validate through their schema. Existing model IDs, aliases, fallback configuration, tool policy, and database settings need explicit mappings; do not silently invent defaults for unmapped values.

### 9.5 Authority model

| Data | Authority | Rule |
|---|---|---|
| Operator-authored desired composition | Versioned TOML/profile inputs | One writer/precedence model; never two mutable copies of the same setting |
| Shipped bundle/factory definitions | Reviewed build/package artifacts | Digest/version identified; read-only at runtime |
| Plugin files and workspace artifacts | Filesystem, with provenance metadata | Assets are files; database records do not replace executable bytes |
| Durable grants, installation receipts, applied generations, audit | Primary SurrealDB repositories once migrated | Exact package/profile/scope identity; no per-plugin database |
| Per-agent selection and runtime facts | Owner-scoped canonical records/events | Reconstructable across restart |
| Secrets | Existing secret/keyring/environment-reference facilities | Do not persist literal credentials in profile exports, plugin manifests, logs, or tool arguments |

During compatibility migration, today's TOML grants and `registry.json` activation state retain their declared role until an explicit import/cutover. Provide a dry-run and backup; do not read two stores as competing grant authorities. Legacy mirrors become read-only once their authority moves.

Applied configuration stored in SurrealDB is an immutable revision/evidence record, not a second independently editable TOML copy. Introducing database-managed desired overlays later requires a separate authority/precedence ADR.

### 9.6 Grants and management

Effective authority is the intersection of host policy, reviewed operator grants, requested plugin capabilities, owner/workspace scope, and invocation constraints. A permission request never grants itself. Presets, roles, and bot behavior modes cannot widen this intersection.

Keep trusted bootstrap registration grants narrowly defined for known built-ins. Do not automatically grant a newly discovered process/Wasm package the permissions listed in its manifest. Bind external approval to package digest/version, runtime kind, profile, and scope; upgrades needing additional authority require review.

Existing local package commands remain compatible. Proposed additions include profile inspect/validate, plugin plan/apply/configure, reload, and rollback. An install must not mean activate, and an activation request must not mean successfully applied.

Management results should report:

```text
operation_id, target, desired_revision, applied_generation,
changed, application_status, restart_reason,
failed_stage, diagnostics, rollback_status
```

Use a single application mutation queue and a manifest/package writer lock. Write candidate files atomically, validate before publication, and retain the last good generation. Filesystem writes, database records, and runtime publication are not one atomic transaction: use an operation journal and idempotent reconciliation after crashes.

Start management locally. An eventual HTTP manager requires authenticated operator authorization, CSRF/origin protection, bounded operation logs, package/path validation, and an explicit policy preventing model-originated installation from self-authorizing.

## 10. Capability migration map

### Runtime families

All target plugin IDs in this table are illustrative unless identified as existing. Preserve current public IDs and aliases when assigning the final catalog.

| Family | Existing seed | Plugin target and completion requirement |
|---|---|---|
| Agent loop | AgentRunner and its execute/resume/cancel methods | Default driver plugin; alternate driver test proves replacement without changing the server |
| Prompt/context | `stable_system_prompt`, context files/archive, memory assembler | Ordered section/provider registry with provenance, limits, and replayable input |
| Compaction | `phoenix-agent/compaction.rs`, context archive | Selectable compaction provider retaining original window lineage |
| Models | ChatProvider, ProviderAdapter, ModelRouter | Provider factories plus router plugin; keep capability checks and explicit fallback |
| Filesystem | Existing FilesystemPlugin | Keep tool names/policy; expose execution-world filesystem capability |
| Shell/terminal | ToolRegistry process handlers, unified exec, environment and sandbox traits | Registered execution provider/tool bundles with process-tree cleanup |
| Code/tools | Code Mode, search/index/AST/patch/test/utility handlers | Feature bundles using one governed dispatcher, including nested calls |
| Web/browser/desktop | Existing web, browser, computer, audio and vision implementations | Opt-in provider bundles preserving URL, window, clipboard, and resource restrictions |
| Memory | Existing `phoenix.memory.*` plugin family | Factory-owned lifecycle, shared record service, owner-scoped strategy bindings |
| Cognition/Letta/graph | Existing plugin adapters | Same primary database handle; no second domain database |
| Storage | Repository traits, SurrealRepositories, Store | Primary provider plugin and explicit compatibility/import provider |
| Run journal/checkpoints | RunRepository, tool ledger, archive, checkpoint code | One canonical run/event identity and recovery authority |
| Bots/roles/presets | BotDirectory, behavior modes, subagent extension catalog | Bounded scoped composition; distinguish role, lifecycle, and permission posture |
| Subagents | DelegationProvider, extension adapters, standalone runtime | One canonical child lifecycle; local/external continuation capabilities explicit |
| Swarm/workflows/tasks | SwarmPlugin, scheduler, orchestrator, recipes, automations, cron | Strategy/provider plugins over common leases, cancellation, and repositories |
| Hooks/skills | Current hook configuration and skill providers | Attributed registration/content; neither grants extra permissions |
| Protocols/channels | MCP, ACP, A2A, gateway, channels, Python worker | Managed transport adapters with identity, egress, and deadline controls |
| Harness/evolution | Recursive harness and learning/evaluation code | Proposal/evidence plugins; deployment requires review, not self-granting |
| Observability | Existing audit recorder plugin, tracing/usage/health | Read-only observer providers; required accounting stays host-enforced |
| API/TUI/UI | Existing Axum/CLI/Next surfaces | Surface plugins and declarative metadata behind host access checks |

### Complete workspace classification

These groups cover the **93 metadata-reported packages**. Names are exact package names. Grouping is navigation, not proof that each crate already is a plugin or should become one plugin.

| Group | Packages | Treatment |
|---|---|---|
| Foundations and governance | `phoenix-core`, `phoenix-contracts`, `phoenix-config`, `phoenix-identity`, `phoenix-trust`, `phoenix-security`, `phoenix-secrets`, `phoenix-events`, `phoenix-observability`, `phoenix-vitals`, `phoenix-arch-tests` | Contract/utility libraries remain libraries; selectable service implementations and observers become plugins |
| Agents, cognition, and harness | `phoenix-agent`, `phoenix-agent-runtime`, `phoenix-agent-types`, `phoenix-brain`, `phoenix-cognition`, `phoenix-decisions`, `phoenix-epistemic`, `phoenix-learning`, `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-harness`, `phoenix-pipeline`, `phoenix-supervisor` | Driver/strategy/context/evaluation providers; preserve distinct engines and neutral types |
| Model, memory, and knowledge | `phoenix-models`, `phoenix-memory`, `phoenix-letta`, `phoenix-graphrag`, `phoenix-codegraph` | Plugin factories and strategies over shared repositories |
| Execution and tools | `phoenix-tools`, `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-execpolicy`, `phoenix-unified-exec`, `phoenix-sandbox`, `phoenix-bwrap`, `phoenix-environments`, `phoenix-file-search`, `phoenix-file-watcher`, `phoenix-command-analysis`, `phoenix-async-utils`, `phoenix-process-hardening`, `phoenix-sanitization` | Tool/backend providers at capability seams; parsers, hardening, and helpers stay reusable libraries |
| Extensions and integrations | `phoenix-plugins`, `phoenix-extensions`, `phoenix-hooks`, `phoenix-skills`, `phoenix-mcp`, `phoenix-mcp-guidance`, `phoenix-acp`, `phoenix-a2a`, `phoenix-python`, `phoenix-channels`, `phoenix-gateway`, `phoenix-web`, `phoenix-browser`, `phoenix-voice` | One extension inventory with distinct runtime/protocol adapters |
| Work and product capabilities | `phoenix-cron`, `phoenix-scheduler`, `phoenix-automations`, `phoenix-recipes`, `phoenix-orchestrator`, `phoenix-swarm`, `phoenix-subagents`, `phoenix-checkpoint`, `phoenix-research`, `phoenix-evals`, `phoenix-documents`, `phoenix-office` | Strategies/services/tools through lifecycle registration and canonical domain repositories |
| Durable engine | `phoenix-durable-core`, `phoenix-durable-env`, `phoenix-durable-storage`, `phoenix-durable-agent`, `phoenix-durable-ext`, `phoenix-durable-plugin`, `phoenix-durable-api` | Preserve the opt-in durable engine and existing adapter; do not merge its semantics into another engine without evidence |
| Carriers and support | `phoenix-runtime`, `phoenix-cli`, `phoenix-api`, `phoenix-diagnostics`, `phoenix-turso-bench`, `phoenix-ansi-escape`, `phoenix-collaboration-mode-templates`, `phoenix-keyring-store`, `phoenix-otel-trace-websocket`, `phoenix-tcp-tunnel`, `phoenix-terminal-detection`, `phoenix-terminal-tool-display`, `phoenix-terminal-workspace`, `phoenix-update-core`, `phoenix-usage-types`, `phoenix-experimental-api-macros` | Thin application surfaces and reusable support libraries; optional transport/observer providers only where justified |
| Storage contracts/compatibility | `phoenix-storage` | Separate repository contracts from concrete SQLite access; retain explicit compatibility |

`crates/platform/storage/phoenix-storage-surrealdb` and other directories outside that metadata inventory require build-membership/reachability decisions. Do not label a directory active just because it exists. Regenerate this classification after manifest repair.

## 11. Agent loop, tools, and event history

### 11.1 Driver extraction

Start with an `AgentRunnerDriver` adapter forwarding existing execute, attachment, resume, approval-resume, and cancellation methods. Existing HTTP/task/subagent callers continue to use their established DTOs through a facade.

Then extract:

1. Run admission and identity resolution.
2. Prompt/context section assembly.
3. Model selection and request preparation.
4. Streaming settlement and durable message/event recording.
5. Tool batch dispatch and approval continuation.
6. Turn/step continuation and termination.
7. Compaction, memory capture, and post-turn hooks.

Each extraction needs differential tests using scripted model replies and deterministic tools. Compare messages, tool schemas, tool receipts, usage, terminal states, cancellation, and restart behavior before changing semantics.

The driver receives host-issued run identity, scoped capabilities, cancellation, journal, and budgets. It cannot bypass the host dispatcher, raw-write another owner's repository, or enlarge the run budget. Alternative drivers must use the same envelope.

### 11.2 Prompt and context contributions

Register stable section IDs with owner, order, scope, size bound, and provenance. Keep trusted system policy separate from untrusted retrieved documents, files, MCP instructions, and user-authored bot content.

Maintain byte-stable prefixes where current behavior depends on cache stability. Log the admitted context/projection and effective model/tool selection. Injected context waits for the documented next input/step boundary; a plugin must not mutate an in-flight frozen request.

Compaction retains the original source window and summary lineage. Historical replay uses the contribution versions/projections recorded at the time, not whatever plugin happens to be installed today.

### 11.3 One tool pipeline

Preserve the existing typed invocation/outcome model and extend its registration seam:

```text
host-stamped invocation and generation lease
  -> schema and byte/depth bounds
  -> current policy/owner/origin checks
  -> narrowing middleware/hooks
  -> exact-call approval where needed
  -> non-bypassable deny/resource/sandbox guards
  -> write-ahead tool receipt
  -> bounded executor/provider body
  -> bounded canonical result and presentation processing
  -> authoritative tool outcome/receipt
  -> durable event then live UI publication
```

Normal calls, MCP tools, process plugins, tool-search dispatch, Code Mode subcalls, and future Wasm tools use this same route. Native plugin authors remain trusted, but the supported API must not offer a convenient raw-dispatch bypass.

Denial wins; observers/postprocessors cannot convert a denied or unexecuted operation into successful execution. Preserve provenance through canonical values, structured output, errors, images/artifacts, and presentation.

Cancellation does not imply external rollback. If a command or network operation may have executed before termination, settle it as indeterminate according to the existing ledger/recovery rules. Never automatically replay an uncertain destructive operation.

### 11.4 Typed live hooks versus durable records

Define observer/serial/interceptor contracts per seam. Prefer explicit `Continue`, `Deny`, or validated replacement decisions to unrestricted middleware mutation. Around-middleware must delegate intentionally; host invariants run outside overridable chains.

Live streams may use bounded queues and report lag/gaps. Required durable events cannot be dropped because an observer is slow. Commit to the canonical repository before publishing the corresponding durable notification.

A suggested event vocabulary includes run/turn/step boundaries, admitted context, prepared model requests, assistant settlements/attempts, tool calls/results, approvals, plugin generation bindings, and terminal outcomes. These are proposed additions: version and migrate the current formats rather than overwriting them.

### 11.5 History, diagnostics, and privacy

Use existing conversation/run/archive repositories as canonical history, with keyed request/context details where necessary. Do not create a parallel session database simply to imitate DeepSeek JSONL.

Separate:

- **Authorized local content history:** reconstructable messages/tool results/context references, with owner access and retention controls.
- **Operational diagnostics:** redacted, bounded metadata and coarse errors, not a duplicate full transcript.
- **External telemetry/capture:** explicit opt-in with documented destination and payload.

Credentials and authorization headers never enter tool arguments or model-history records. Content deletion/retention must produce an explicit replay limitation, not an invented replacement message. A content hash alone is not sufficient to reconstruct a model request.

## 12. Storage and canonical data

### 12.1 Primary storage plugin

The primary adapter opens one selected SurrealDB handle and exposes repository contracts. Memory, graph, bots, tasks, runs, approvals, plugin grants, and other domains receive that handle through their existing adapter types, not a database of their own.

A different storage implementation may implement the same contracts for tests or explicitly approved compatibility profiles. Do not silently substitute SQLite when SurrealDB is selected and unavailable.

On the final Surreal profile, disabling SQLite compatibility must not prevent startup, tools, API requests, background workers, cancellation, or recovery. Until this gate passes, report remaining compatibility dependencies accurately.

### 12.2 Canonical ownership

| Fact | Canonical authority | Extension behavior |
|---|---|---|
| Thread/message/attachment lineage | Conversation and artifact repositories | Refer to IDs/content revisions, not duplicate transcripts |
| Run identity/state/events/usage | RunRepository and existing accounting contracts | Add keyed detail/projections where necessary |
| Tool effects/approvals | Tool ledger and approval repositories | Preserve exact call/argument digest, one-use decisions, and indeterminate recovery |
| Child runs | Canonical run/parent/event stream | Subagent detail holds strategy/preset/lineage-specific fields only |
| Tasks/workflows/swarms | Their existing domain repositories | Strategies propose validated transitions/plans, not independent copies |
| Memory | Shared memory repository and provenance | Kind/retrieval/lifecycle plugins do not create separate record databases |
| Vectors/search/graph indexes | Derived projections over canonical records | Rebuildable, versioned, and owner scoped |
| Plugin install/grants/applied state | Primary plugin-management repositories after explicit migration | Package bytes remain filesystem artifacts |

### 12.3 Subagent unification gate

Before mounting the standalone SubagentRuntime as the default child executor:

1. Inventory records in canonical run history and standalone subagent tables without dumping private content into reports.
2. Export/backup and checksum both sources.
3. Define deterministic ID, parent, owner, lifecycle, result, and timestamp mappings.
4. Retain one run/event authority plus keyed subagent-only details.
5. Backfill idempotently with resume checkpoints and conflict diagnostics.
6. Test atomic create/admit, state transition, completion, cancellation, and recovery.
7. Keep the old history readable through a compatibility adapter for a migration window.

Do not write both stores as independent lifecycle authorities. Switching executor composition before this gate would create duplicate or inconsistent histories.

### 12.4 Migration protocol

Version every schema/config change with ID, checksum, supported engine/API version, preconditions, postconditions, and rollback/restore procedure. `IF NOT EXISTS` is not sufficient for altering existing definitions.

The host migration coordinator, not arbitrary plugin activation code, controls schema writes. Apply migrations under a bounded lock/lease, with a verified backup for destructive changes. Plugins request migration units; they cannot receive unrestricted arbitrary-query access merely to register tools.

SQLite imports are explicit, source-read-only, dry-runnable, resumable, idempotent, and verified by counts, canonical digests, references, and owner isolation. Retain original files and journals until restore drills pass. Runtime disable/uninstall does not delete plugin or user data.

## 13. API, frontend, and integrations

### 13.1 API service resolution

Keep current method/path/payload/error/auth/pagination/SSE contracts. Replace feature-specific construction inside AppState/Extras with host-selected service handles one family at a time. Compatibility constructors remain explicit legacy entry paths, not a way for an inactive plugin to come back secretly.

Introduce versioned endpoint descriptors containing owner plugin, path pattern, method, request/response schema, auth scope, resource identity, and limits. The Host constructs the Axum routes from these descriptors so namespace conformance and collisions can be verified before serving.

Today's opaque `PluginApiRoutes` must retain its compatibility adapter while migrating. A declared namespace alone does not prove every route is inside it. Preserve `/api/durable` as an explicit legacy exception and keep the Swarm operator/worker credential contract intact.

All future contributions pass through the Host's access/admission boundary. Protocol-specific authentication can further restrict a request; it cannot bypass the Host's owner and resource checks. Do not claim this is already true of the current independently authenticated contributed routers.

The existing `GET /api/plugins` response keeps `data`, `health`, and `health_available`. Add desired/applied generations, runtime kind, compatibility, selected bindings, blocked dependencies, and reload state as versioned/additive fields. Expose no credentials or private settings.

### 13.2 Frontend changes

Preserve `apps/frontend`, its Next catch-all relay, `src/lib/phoenix/` translations, shared HTTP client, and typed stream handling. The framework is not being migrated to Rust; the backend logic and plugin system are Rust-owned.

Extend the existing Integration view rather than creating a disconnected second plugin inventory. It should show:

- Installed versus configured versus applied versus healthy.
- Runtime kind, source/version, dependencies, capabilities, and permission requests/grants.
- Failure root cause and restart/reload requirement.
- Unknown health and missing capability distinctly from empty/success.
- Pending operation receipts until the server confirms application.

Any settings/management UI uses authenticated Host endpoints only when that capability is genuinely implemented. After mutation, re-read authoritative state. A failed refresh does not erase earlier measured data or turn a pending operation green.

UI contributions initially use declarative metadata: stable panel IDs, labels, descriptions, categories, settings schemas, and bounded data references. A compiled, allowlisted React renderer registry can render these. Arbitrary plugin JS, HTML handlers, and scripts are not loaded into the authenticated application origin.

Follow the existing frontend source guidance: stable view IDs, explicit wiring tests, unknown enum preservation, owner/thread/run isolation, and truthful tool/subagent receipts. The normal frontend test glob does not include all relay/extra tests; run those explicitly.

### 13.3 Protocol and external-service plugins

- **MCP:** keep tools/resources and server namespaces; route tools through governed dispatch. Server instructions and resource text are untrusted input. Do not claim unsupported prompt/task features from metadata alone.
- **ACP/A2A:** preserve their protocol roles, capabilities, disconnect/cancellation semantics, and authentication. A transport is not an alternate authorization system.
- **Channels:** register adapters with scoped identity, credentials, egress, backpressure, and lifecycle.
- **Python/other workers:** remain optional isolated capabilities. Their failure must not prevent an otherwise valid core profile from starting.
- **Browser/computer use:** retain URL restrictions, scoped browser instances, window/clipboard controls, and platform-specific limitations.
- **Execution environments:** filesystem, process, terminal, and language tools must agree on one execution world. Swapping a remote environment should not leave file tools operating locally by accident.

Each provider describes what it actually supports. Do not silently emulate streaming, continuation, image input, or cancellation when the backend lacks it.

### 13.4 Process host hardening

Preserve v1 handshake/tool contracts through adapters, then add a versioned richer interface when needed. Retain current frame/tool/output bounds and privileged classification until real OS enforcement justifies another classification.

Required additions:

1. Discovery/inspect never executes unapproved packages.
2. Verify selected package identity/digest before every launch; do not imply a pin protects the legacy non-verified path.
3. Clear ambient environment and use a reviewed allowlist plus explicit secret references. Share the existing execution environment helpers where suitable.
4. Prefer pinned absolute executables over uncontrolled PATH lookup; handle Windows path/quoting and working-directory validation.
5. Apply an actual OS/container sandbox when requested; reject unsupported confinement rather than calling a process sandboxed because it is separate.
6. Validate complete call/result envelopes and supported content types. Missing or malformed result fields must not become empty successful operations.
7. Propagate cancellation/deadlines, terminate descendants, reap children, and bound queued requests and stderr diagnostics.
8. Shut down in reverse dependency order and test restart, crashes, protocol errors, and catalog changes.

Windows job objects provide process-tree cleanup, not deny-read or deny-network enforcement. Preserve the existing fail-closed behavior for unsupported policies.

## 14. Safe plugin authoring and future Wasm

### 14.1 Current linked Rust example

This example follows the existing API shape. It is illustrative and was not compiled in this documentation-only task. It becomes available only after a reviewed build/composition registers it; dropping this source into a directory does not load it.

```rust
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugins::{
    PhoenixPlugin, PhoenixTool, PluginCategory, PluginContext, PluginManifest,
};
use serde_json::{json, Value};

const ID: &str = "phoenix.tools.hello";

pub struct HelloPlugin;
struct HelloTool;

#[async_trait]
impl PhoenixPlugin for HelloPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "example"));
        manifest.capabilities.push("tool.hello".into());
        manifest.requested_permissions.insert("tools.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_tool(Arc::new(HelloTool))
            .map_err(|error| error.to_string())
    }
}

#[async_trait]
impl PhoenixTool for HelloTool {
    fn plugin_id(&self) -> &str {
        ID
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec::new(
            "hello",
            "Return a greeting without filesystem or network access.",
            json!({
                "type": "object",
                "properties": {"name": {"type": "string", "maxLength": 256}},
                "required": ["name"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_source(ToolSource::Plugin { plugin: ID.into() })
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(name) = arguments.get("name").and_then(Value::as_str) else {
            return ToolOutput::error("name must be a string");
        };
        if name.len() > 256 {
            return ToolOutput::error("name exceeds the example's byte limit");
        }
        ToolOutput::ok(format!("Hello, {name}!"))
    }
}
```

For a catalog-registered linked implementation, existing activation syntax is:

```toml
[plugins."phoenix.tools.hello"]
enabled = true
grants = ["tools.register"]
```

An unknown linked ID is currently rejected. Configuration does not compile/register a plugin automatically. Stateful tools should override the context-aware execution method and consume the trusted invocation identity through supported Host capabilities.

### 14.2 Author workflow target

```text
choose domain contract
  -> scaffold Rust plugin and descriptor
  -> validate settings/dependencies/permissions
  -> local conformance and policy tests
  -> isolated reproducible build/evaluation
  -> operator review of code, package, and requested authority
  -> install inactive package or reviewed linked build
  -> explicit grants and enablement
  -> safe generation publication or rebuild/restart
```

An agent/Creator interface may propose or author code/configuration, but cannot promote itself to trusted native code, approve its own grants, modify the kernel, or deploy a new binary without explicit operator authorization. Keep evidence and package provenance attached to every proposal.

### 14.3 Recommended optional Wasm direction

Use **Wasmtime's Component Model with versioned WIT contracts** as the default research direction for independently loadable Rust plugins. It is not currently implemented in Phoenix. Compare alternatives only against concrete ABI, MSRV, platform, resource, and maintenance requirements; do not add two competing guest runtimes.

Start with pure bounded tools/transforms. Do not begin by exposing arbitrary databases, shell execution, or a whole unrestricted agent loop to guest code.

An initial proposed contract can be deliberately small:

```wit
package phoenix:plugin@0.1.0;

world tool-plugin {
    export describe: func() -> string;
    export invoke: func(tool-name: string, arguments-json: string)
        -> result<string, string>;
}
```

Descriptions and JSON values still need Host validation and size/schema limits. Future imports use opaque scoped Host resources; the guest never receives a raw Rust pointer, repository connection, owner override, or secret store.

Required runtime controls:

- No inherited WASI filesystem, environment, network, or process authority by default.
- Per-instance memory/table/stack limits; execution fuel and wall-clock interruption.
- Bounded async host calls, cancellation, output bytes, queue length, and concurrent instances.
- Host-mediated egress/secret use with owner, origin, grant, and budget checks per call.
- Schema/version compatibility, artifact digest, reproducible builds, and platform/MSRV validation.
- Safe terminal/log output and a redacted diagnostic channel.
- Compile/validate approved Wasm bytes; never deserialize untrusted native compiled-cache artifacts.
- Cleanup of guest stores/resources on timeout, cancellation, failed activation, replacement, and shutdown.

Wasm isolates guest memory and capabilities; it does not make unsafe Host imports safe. Test both guest denial and Host mediation. Preserve a minimal build without Wasmtime; third-party Wasm loading is not a prerequisite for completing linked built-in composition.

## 15. Phased implementation roadmap

Use small vertical PRs with explicit source, runtime, data, and test evidence. The sizes below are relative planning categories, not calendar promises. The build baseline and remaining Store call-site inventory can dominate effort.

| Phase | Deliverable | Dependency | Size |
|---|---|---|---|
| P0 | Verified baseline and active capability inventory | None | M |
| P1 | Lightweight SDK/contracts and compatibility adapters | P0 | M |
| P2 | Owned resources, versioned dependency plan, runtime generations | P1 | L |
| P3 | Profiles/bundles and one composition path | P2 | M/L |
| P4 | Model/provider/router plugin factories | P3 | M/L |
| P5 | Complete tool/provider bundle migration | P3 | L |
| P6 | Replaceable default driver, prompt/context, canonical history seam | P4, P5 | L |
| P7 | Memory/cognition/knowledge lifecycle completion | P6 | L |
| P8 | Canonical subagent/orchestration composition | P6, data-unification gate | L/XL |
| P9 | Full primary-storage path and migration/recovery | P3 onward, per-domain parity | XL |
| P10 | API/protocol/frontend composition integration | Relevant P6-P9 services | L |
| P11 | Safe live recomposition and scoped presets | Stable P2-P10 boundaries | L |
| P12 | Optional independent Rust/Wasm plugin distribution | Stable SDK/security boundary | L |
| P13 | Release hardening, performance, author documentation | Applicable phases complete | M/L |

P4/P5 and domain-specific work can proceed independently only after shared contracts stabilize. This is dependency-aware engineering work, not permission to bypass the phase gates.

### P0: baseline and inventory

**Work:**

1. Capture revision/worktree state and preserve any local changes and databases.
2. Fix/verify workspace membership and direct storage dependencies in the implementation branch; do not assume metadata parsing proves compileability.
3. Establish supported compiler/MSRV/platform dependencies and compile the smallest affected targets first.
4. Inventory source crates, linked factories/plugins, installed package types, live registrations, tools, routes, repository adapters, migrations, and current configuration precedence.
5. Record every capability separately as source-present, build-available, configured, activated, consumed, healthy, persistent, and tested.
6. Run focused baseline tests in disposable fixtures and record pre-existing failures rather than attributing them to later work.

**Owners:** root Cargo manifest; CLI/storage manifests; `phoenix-arch-tests`; existing architecture/status documents.

**Gate:** the selected baseline builds or has explicit isolated blockers; Surreal adapter membership is resolved; a capability ledger identifies each real entry path and compatibility dependency. No private conversation/database/credential contents are included in reports.

### P1: SDK and contracts

**Work:**

1. Add the lightweight SDK and compatibility re-exports for current imports.
2. Define versioned descriptors, typed scoped service keys, registration ownership, factory descriptors, invocation context, and error vocabulary.
3. Add required/optional dependencies and explicit compatibility rules without changing API v1 silently.
4. Move Config's plugin activation type dependency to the lightweight boundary where appropriate; verify the full dependency graph.
5. Define family traits close to existing domain contracts, not one giant untyped universal interface.

**Owners:** proposed `phoenix-plugin-sdk`; `phoenix-plugins/src/lib.rs`; configuration and domain contract modules; architecture declarations.

**Gate:** old plugin/tool fixtures still compile and pass; incompatible versions/unknown fields/invalid IDs fail; SDK imports no concrete business service, HTTP client, database engine, CLI, or process loader.

### P2: lifecycle kernel and generations

**Work:**

1. Add one owner-scoped registry/effect model for every contribution type.
2. Implement deterministic version/service dependency preflight, explicit provider binding, and optional-branch failure reporting.
3. Add staged activation, bounded readiness, generation publication, operation leases, quiescence, and reverse teardown.
4. Adapt linked/declarative/process inventory to one shape while retaining their different trust/runtime semantics.
5. Remove implicit duplicate-provider replacement from the new interface; retain explicitly labeled legacy behavior where required.
6. Add cancellation/task supervision and exact-instance unregister semantics.

**Owners:** `phoenix-plugins` kernel/registry modules; SDK lifecycle/effects; process host adapters.

**Gate:** failing plugin activation leaves no contributed tools/services/tasks; required failure prevents readiness; optional failure blocks only affected branches; stale handles cannot initiate new supported operations after revocation; independent scopes remain isolated.

### P3: profiles and bundles

**Work:**

1. Implement the TOML profile/bundle schema and deterministic compiler.
2. Build a reviewed linked factory catalog with descriptors that do not execute code during inspection.
3. Convert existing phoenix.toml/tooling composition through a compatibility adapter with unchanged defaults.
4. Replace scattered boot construction with one profile execution path; keep the CLI as the application composition root.
5. Add inspect/validate/dump commands and desired-versus-applied diagnostics.
6. Add atomic file writing, mutation serialization, lockfile/provenance, and crash reconciliation.

**Owners:** `phoenix-plugins/composition`; `phoenix-cli/src/setup.rs`, `serve.rs`, and proposed composition modules; `phoenix-config`.

**Gate:** existing configuration produces the same enabled tools/providers and routes; an unrelated toggle changes only its intended capability; unknown/unavailable factories fail clearly; inspection launches no model, process plugin, or database migration.

### P4: model and router plugins

**Work:**

1. Adapt ChatProvider/ProviderAdapter creation into configured provider factories.
2. Build ModelRouter from selected provider contributions and the existing model catalog.
3. Preserve retries, breakers, capability preflight, streaming errors, usage sinks, redacted capture, owner-scoped credentials, and explicit fallbacks.
4. Expose a typed router service to driver/API/tool consumers rather than reconstructing it per subsystem.
5. Retain request-scoped credential views without mutating the shared process router.

**Owners:** `phoenix-models/src/provider.rs`, `router.rs`, adapter/registry modules; composition catalog.

**Gate:** scripted provider fixtures produce equivalent requests/results/usage; disabled and explicitly unavailable providers fail correctly; no silent model substitution or shared-owner credential leakage; a second test provider can be selected without editing the agent loop.

### P5: all tool families through plugins

**Work:**

1. Inventory every built-in tool branch and existing bundle, preserving exact public specs/names.
2. Move remaining feature registration into cohesive ToolBundlePlugin/factory contributions.
3. Register filesystem/process/environment/browser/web/office/research/skill/MCP capabilities through typed seams.
4. Ensure normal, search-bridge, Code Mode, external process, and future guest calls use one invocation pipeline.
5. Add generation-aware dispatch, lifecycle removal, canonical output handling, and existing receipt/approval/cancellation integration.
6. Make privileged features remain opt-in; do not turn on computer use, code execution, shell, or new external tools as a side effect of migration.

**Owners:** `phoenix-tools` registry/handlers/lifecycle; execution/environment/sandbox crates; `setup.rs`.

**Gate:** catalog differential tests show no lost or duplicated default tool; deny/approval/timeout/cancel/output rules match or explicitly strengthen the reviewed contract; disabling a bundle prevents execution, not just discovery; every result retains provenance.

### P6: replaceable driver and context history

**Work:**

1. Wrap AgentRunner as the default driver and redirect API/task execution through its interface.
2. Extract prompt sections, scoped context, compaction, model preparation, tool batching, and turn continuation incrementally.
3. Bind canonical conversation/run/context repositories and generation selection to the host-issued run context.
4. Version request/context/assistant-attempt details needed for reconstructable history.
5. Preserve approval-resume, attachments, cancellation, budget ceilings, auxiliary completion semantics, and existing SSE frames.
6. Add an alternate scripted driver proving that the driver is a true seam; do not switch to Prime Agent or the durable engine by name alone.

**Owners:** `phoenix-agent/src/lib.rs`, context/archive/compaction/middleware/approval modules; model/tool/journal contracts; API execution facade.

**Gate:** default transcripts, tool calls, requests, usage, terminal states, and recovery match baseline fixtures; alternate driver selection needs no CLI/API source edits; role/preset plugins cannot increase authority; durable context can be reconstructed without secret-bearing diagnostics.

### P7: memory, cognition, and knowledge plugins

**Work:** move service creation into factories; preserve existing memory IDs/aliases, kinds, owner-scoped bindings, retrieval/reranking, consolidation, preference, grounding, repair, backup, and failure-recovery behavior. Use one selected repository and the same primary handle for cognition, Letta, and graph. Audit remaining direct constructors and make unavailable facets fail explicitly.

**Owners:** `phoenix-memory`, `phoenix-cognition`, `phoenix-letta`, `phoenix-graphrag`, memory tools/API, composition.

**Gate:** disable/replace tests prove actual callers respect the host; memory/graph/Letta use shared canonical storage; alias and scoped retrieval tests preserve semantics; no taxonomy-only folder is reported as an implemented plugin.

### P8: subagents, bots, and orchestration

**Work:**

1. Complete the canonical-run plus keyed-subagent-detail migration before default executor replacement.
2. Adapt existing delegation providers and role/preset catalogs into the common scoped lifecycle.
3. Register planner/executor/verifier/recovery/collector strategies with deterministic selection and explicit continuation capabilities.
4. Move scheduler/cron/automation/workflow/swarm worker creation and shutdown under the same host supervision.
5. Preserve leases, ancestry, owner scope, inherited budget ceilings, task admission, completion evidence, and parent result attribution.
6. Keep bot behavior modes, specialist roles, bot lifecycle, agent presets, and session permissions separate.

**Owners:** agent delegation, `phoenix-subagents`, orchestrator/scheduler/cron/automations/recipes/swarm, canonical run/task repositories.

**Gate:** one durable child lifecycle; no duplicate run results or double-counted budgets; fan-out cancellation/shutdown is bounded; restart collection works; unauthorized messaging/delegation is denied; external one-shot providers do not falsely advertise local continuation.

### P9: primary storage completion and recovery

**Work:** remove mandatory Store construction from the Surreal path one feature family at a time. Port remaining routes, tools, CLI commands, workers, approvals, artifact/history reads, and recovery to repository contracts. Introduce operational checksummed migrations, dry-run/resumable imports, and backup/restore drills. Keep compatibility selectors explicit and never auto-fallback on primary failure.

**Owners:** CLI serve/setup, storage contracts/Surreal adapters, AgentRunner/API facades, every inventoried Store-dependent consumer.

**Gate:** a Surreal profile starts and completes core workflows with no writable SQLite compatibility database; all required durable facts survive restart; owner scope and transactional transitions are tested; import sources remain unchanged; a real restore drill passes. P8's executor cutover cannot be promoted without its data-unification evidence.

This phase is independently large and may continue alongside per-domain plugin work. Do not promise full platform completion merely because the first storage provider plugin exists.

### P10: application, protocol, and frontend integration

**Work:** migrate API service resolution and contributed routes to validated descriptors. Adapt real TUI/headless/ACP/channel/worker surfaces into profiles. Extend the existing frontend Integration/settings surfaces with measured capability and operation state. Preserve Next relay contracts and independently report unavailable capabilities.

**Owners:** `phoenix-api`, CLI application surfaces, protocol/channel crates, `apps/frontend/src/lib/phoenix`, integration client/view/tests.

**Gate:** browser -> Next relay -> Axum -> selected plugin -> primary repository -> SSE/UI works for real user paths, including authentication, owner isolation, approval, cancellation, reload/restart, and errors. No unimplemented UI control displays a successful operation.

### P11: safe live recomposition

**Work:** classify each setting/plugin as live-reconfigure, boundary-replace, or restart-required. Start with stateless context/observer/tool registrations, then provider clients after lease/drain tests. Add candidate-generation preflight, quiescence, atomic publication, independent scope updates, and desired/applied diagnostics.

Database engine/namespace changes, schema migrations, binary changes, and unsupported stateful replacement remain restart-required. Linked Rust source changes require rebuilding/deploying the binary, not a source watcher pretending to hot-load it.

**Owners:** kernel generations/effects, composition writer, config watcher, domain factories, UI operation receipts.

**Gate:** failed candidate validation leaves the old generation serving; replacement does not mix tool schemas/results/providers within one admitted step; old leases drain; credential revocation blocks new calls; no orphan tasks/sockets/processes; stateful restart requirements are visible.

### P12: optional independently loadable Rust plugins

**Work:** implement one reviewed Wasm adapter behind an optional feature, versioned WIT/schema contracts, Rust author templates, artifact validation, resource limits, and a host-mediated capability bridge. Harden process-plugin install/launch identity, environment, cancellation, and sandbox controls. Begin with pure tools, not raw repository/shell imports.

**Owners:** proposed `phoenix-plugin-wasm`, SDK/WIT contracts, package management, process host, examples/security tests.

**Gate:** malicious/oversized/infinite-loop guests cannot access ungranted filesystem/network/secrets or exceed budgets; cancellation and replacement release instances; unsafe Host imports are refused; the minimal linked build remains independent of Wasmtime; actual compiler/MSRV/platform compatibility is recorded.

### P13: release hardening and documentation

**Work:** run the full applicable test matrix, fault injection, Windows/native platform smokes, restore drills, and measured performance comparisons. Publish generated catalogs, dependency graphs, author instructions, supported schemas/interfaces, actual reload limits, and migration status. Convert obsolete runtime paths to explicit compatibility facades only after parity evidence.

**Gate:** release inventory names remaining gaps; every advertised plugin is activated and consumed in its real profile; defaults and data compatibility are demonstrated; performance is measured; no security/production-ready claim is made without supporting review.

### Milestone interpretation

- **M1: composable Rust foundation:** P0-P3; no claim that every feature is migrated.
- **M2: plugin-driven core agent:** P4-P6; real replaceable loop/models/tools/history.
- **M3: plugin-first Phoenix platform:** P7-P10 plus full primary-data gates.
- **M4: live and independent ecosystem:** P11-P13; optional Wasm distribution does not delay a verified linked-plugin release.

## 16. Verification and release gates

### Test matrix

All rows below are required verification work, not a statement that tests already pass.

| Boundary | Essential cases |
|---|---|
| Manifest/config | Legacy compatibility, unknown fields, malformed IDs, unsupported API/schema version, settings defaults/bounds |
| Dependencies | Version mismatch, missing/disabled provider, true cycle versus blocked dependent, deterministic order, cross-runtime rules |
| Registrations | Duplicate tools/services/providers/routes, alias identity, partial registration rollback, exact-instance unregister |
| Grants | Requested versus granted, package upgrade needing review, undeclared service access, owner isolation, no preset widening |
| Lifecycle | Failed construction/activate/health/deactivate, cancellation, readiness, reverse teardown, cleanup failure reporting |
| Generations | Stale handles, racing calls/reload, pinned model/tool schemas, old generation drain, failed candidate rollback |
| Model adapters | Wire/capability compatibility, honest streaming refusal, retry/error classification, usage, explicit fallback, credential isolation |
| Tools | Schema/byte/depth validation, deny wins, exact-call approval, output bounds, timeout/cancel, indeterminate effects, provenance |
| Code Mode/MCP | Nested dispatch cannot bypass policy, malformed result handling, namespace collisions, disconnect/reconnect semantics |
| Context/history | Stable prefixes, exact admitted context, attempt settlement, compaction lineage, missing-content replay gaps, privacy |
| Persistence | Selected backend, no unintended SQLite writes, atomic transitions/cursors, concurrent append/replay, idempotency |
| Child work | Canonical identity, inherited budgets, capacity admission, parent-child owner checks, cancellation, restart-safe collection |
| Processes | Pin verification, env scrubbing, path/quoting, protocol bounds/IDs, stderr drainage, process-tree death, readiness versus liveness |
| Guest runtime | No ungranted imports, fuel/memory/time/output caps, Host-function authorization, unsafe cache refusal |
| API | Namespace/path/method collisions, owner/resource auth, legacy credentials/routes, correct errors/pagination/SSE |
| Frontend | Pending/failed/applied distinction, unknown health/enums, relay mapping, view wiring, independent refresh errors |
| Recovery | Interrupted migration/install/reload/run/tool, restore, configuration drift, plugin disabled across restart |
| Architecture | No SDK/kernel-to-concrete implementation cycle; no feature reconstruction bypass; explicit build/runtime inventory |

### Suggested implementation checks

Run only in the relevant implementation phase, with disposable test homes/databases and provider/process fixtures. These commands were not executed as part of writing this plan.

```powershell
# From the repository root, after P0 resolves manifest membership/dependencies:
cargo metadata --no-deps --format-version 1 --locked
cargo fmt --all -- --check
cargo check --workspace --locked
cargo test -p phoenix-plugins --locked
cargo test -p phoenix-arch-tests --locked
cargo test -p phoenix-models --locked
cargo test -p phoenix-tools --locked
cargo test -p phoenix-agent --locked
cargo test -p phoenix-subagents --locked
cargo test --workspace --locked
```

Add SDK/Wasm/Surreal adapter tests only after their actual workspace targets are available. Preserve unrelated formatting/user changes; `fmt --check` is not permission to reformat the whole repository.

From `apps/frontend`:

```powershell
pnpm typecheck
pnpm test
pnpm test:phoenix
pnpm test:extra
pnpm test:branding
```

The normal `test` script only runs `src/lib/*.test.mjs`; `test:phoenix` covers the relay directory and must be explicit. Add browser E2E against a real disposable Rust/Surreal runtime, not just mocked HTTP helpers.

### Completion checklist for every migrated capability

- [ ] Descriptor/API/configuration are validated and versioned.
- [ ] The factory is available in the build and selected by a real profile.
- [ ] The Host activates it and readiness measures the actual capability.
- [ ] The actual tool/API/worker/driver consumer invokes the selected instance.
- [ ] Disabled/unavailable state cannot trigger a hidden direct constructor.
- [ ] Owner, policy, approvals, cancellation, resource limits, and secrets are preserved.
- [ ] Durable state uses the intended canonical repository and survives restart.
- [ ] Registration/resource cleanup and failure recovery are tested.
- [ ] Existing tool/API/data/configuration compatibility is demonstrated.
- [ ] Applicable unit, contract, integration, E2E, and platform checks pass with recorded commands/results.

A manifest, crate, adapter, or passing compile alone does not satisfy this checklist.

## 17. Operations, rollback, and risk register

### Safe change procedure

1. Inspect the current desired revision, applied generation, package digests, active calls, and required capabilities.
2. Validate the candidate without invoking new plugin code.
3. Obtain explicit review for new code, permission requests, package upgrades, or data migrations.
4. Back up before schema/data changes; retain the current binary/package/configuration artifacts.
5. Stage candidate registrations and journal the operation.
6. Drain the affected generation; mark uncertain effects accurately.
7. Publish only a validated healthy composition and record its applied revision.
8. Verify real requests, persistence, resource counts, and errors.
9. On failure, report which stages completed, restore the appropriate runtime/configuration generation where safe, and reconcile retained disk/database state.

For embedded SurrealKV, one process owns the datastore. Online CLI management must use an approved authenticated Host control channel when implemented; otherwise require offline operation with the server stopped. Never open a competing embedded engine or silently write a SQLite side database because the primary is locked.

### Rollback categories

| Change | Safe rollback model | What it cannot promise |
|---|---|---|
| Settings/registration change | Reapply last good validated generation after draining | Undo already-executed external effects |
| Linked implementation/binary | Restore reviewed prior binary/configuration with compatible stored formats | Hot-unload arbitrary native code |
| Process/Wasm package | Restore pinned prior artifact and compatible state; restart instance | Recover state never durably committed |
| Schema/data migration | Tested reverse migration only when valid, otherwise verified backup restore | Generic inverse SQL or dropping tables without data loss |
| Interrupted tool/run | Existing ledger reconciliation and explicit resume/approval | Automatic exactly-once execution of uncertain external actions |

Disable/remove stops runtime behavior; data retention/deletion is a separate explicit operation. Preserve old migration sources and subagent journals through compatibility windows. Keep identity/signing/encryption material stable and protected where restoring prior records requires it; never put those secrets in this document or package exports.

### Risk register

| Risk | Mitigation and gate |
|---|---|
| Metadata success mistaken for compiling runtime | P0 direct-dependency/workspace repair and actual focused builds |
| New SDK creates dependency cycles | Minimal contracts, compatibility re-exports, architecture graph tests |
| Plugin wrappers only decorate preconstructed services | Move construction into validated factories; prove actual consumers use selected instances |
| Disabled plugin still executes through cached/direct paths | Generation leases, no hidden reconstruction, tool/API disable tests |
| Same provider name silently replaces another owner | Explicit binding/replacement, exact owner/generation tokens, collision tests |
| Partial reload mixes model/tools/context versions | Per-step frozen generation and transactional registration publication |
| Linked plugin timeout mistaken for hostile-code isolation | Reviewed native code only; process/Wasm for enforceable interruption/isolation |
| External child inherits provider credentials | Clear environment, explicit reference resolution, leakage tests |
| Process containment confused with OS sandboxing | Distinct runtime/enforcement metadata and unsupported-policy refusal |
| Guest host function leaks raw repository/secret authority | Narrow per-call capability checks and malicious-guest conformance |
| Plugin route bypasses authentication or namespace | Host-constructed route descriptors, resource checks, legacy adapter audit |
| Surreal and SQLite both become mutable authority | Per-domain cutover, write sentinel tests, no silent backend fallback |
| Standalone subagent runtime duplicates canonical runs | Run/detail unification before executor composition switch |
| Configuration files and DB state drift | Single authority per fact, revision hashes, operation journal/reconciliation |
| Unbounded callbacks/tasks/queues/stderr | Explicit budgets, supervised resources, lag/error reporting, cleanup tests |
| Private content enters logs/telemetry/market metadata | Local content/diagnostic separation, redaction, opt-in export, provenance review |
| A cosmetic plugin UI claims readiness | Server receipts and actual consumer/restart E2E evidence |

### Performance work

Measure before setting numeric budgets. Compare baseline and migrated profiles using deterministic fixtures: boot/compile time, memory, registered task/socket/process count, lease/dispatch overhead, tool catalog/prompt size, streaming latency, database write contention, reload pause, and shutdown duration.

Separate network/provider latency from kernel overhead. Test minimal and full profiles, plugin disabled/active states, large catalogs, concurrent owners, and repeated reloads. Publish actual results and environment details, not invented throughput or completion-time improvements.

## 18. First implementation slice and decisions

### Recommended first four PRs

**PR 1: build baseline and truth ledger.** Resolve the observed storage manifest/workspace inconsistency, run focused builds/tests, and generate build/runtime capability inventory. No agent-loop rewrite, schema migration, new plugin runtime, or mass file movement.

**PR 2: minimal SDK compatibility extraction.** Move/re-export only the agreed public plugin/configuration contracts. Add compatibility fixtures and dependency gates. Do not simultaneously redesign every provider.

**PR 3: owned registrations/resources.** Add a minimal effect scope and exact registration token using a pure test plugin plus an owned timer/task. Prove failure rollback, cancellation, reverse cleanup, duplicate refusal, and stale-operation handling. Preserve current default behavior.

**PR 4: one inspected composition path.** Implement the initial profile/bundle compiler and legacy adapter over known linked factories, using the existing filesystem bundle as a real consumer. Prove default catalog parity, explicit disable, unknown factory failure, and side-effect-free inspection. Then expand into P4-P6's models/tools/default-driver seam.

This delivers a real composable foundation before broad feature migration. It does not claim all 93 packages become independent loadable plugins in four PRs.

### Decisions to carry into implementation

| Decision | Recommendation |
|---|---|
| Core language/runtime | Rust; do not embed Cordis/Node as the platform core |
| Plugin scope | Every configurable runtime capability, not every utility function |
| Existing host | Extend PhoenixPlugin/PluginContext/PluginHost/PluginSet |
| Primary storage | SurrealDB, honoring ADR-012 and explicit compatibility paths |
| Linked code | Reviewed built-ins, compiled together; no arbitrary native library loader |
| Independent Rust code | Process adapters now; optional Wasmtime/WIT milestone later |
| Public contract extraction | One lightweight SDK, compatibility re-exports, no giant untyped interface |
| Runtime dependency selection | Versioned explicit bindings; unknown/unavailable selections fail |
| Configuration | Ordered versioned composition with explicit whole-settings replacement |
| Permissions | Host-enforced intersection; plugin metadata cannot grant authority |
| History | Canonical run/conversation/context repositories, no second session database |
| UI | Keep Next.js/React and relay; bounded declarative contributions first |
| Reload | Supported generation replacement only; stateful/binary changes can require restart |
| Creator/self-evolution | Proposals/build/evaluation with separate operator deployment/grant approval |
| Telemetry | No new default external upload; secrets never in manifests/transcripts/logs |

Finalize new descriptor/SDK major version and dependency pins through an ADR after baseline compatibility checks. Wasmtime version/MSRV/platform selection belongs to P12, not an untested dependency bump in P1. Decide supported guest contribution families from conformance evidence rather than promising arbitrary native-equivalent plugins.

### Explicit definition of done for the user's request

For the requested future implementation, Phoenix is plugin-first when the **real** default loop, model/router, tools/execution providers, context/memory strategies, primary repositories, orchestration, integrations, and surfaces are selected through validated lifecycle composition; compatibility and security remain enforced; and disable/replace/restart tests demonstrate this behavior.

For this planning task, the deliverable is this Markdown plan. No Rust source, runtime configuration, database, installed plugin, or application behavior is intentionally changed.

## 19. Sources and verification record

### Phoenix source references

- [Workspace manifest](../../Cargo.toml) and [toolchain selection](../../rust-toolchain.toml).
- [CLI manifest](../../crates/hosts/phoenix-cli/Cargo.toml), [server assembly](../../crates/hosts/phoenix-cli/src/serve.rs), [tooling composition](../../crates/hosts/phoenix-cli/src/setup.rs), [configuration watcher](../../crates/hosts/phoenix-cli/src/config_watch.rs).
- [Linked plugin API/kernel](../../crates/kernel/phoenix-plugins/src/lib.rs), [provider registry](../../crates/kernel/phoenix-plugins/src/capability_registry.rs).
- [Process host](../../crates/kernel/phoenix-plugins/src/host.rs), [external manifests](../../crates/kernel/phoenix-plugins/src/manifest.rs), [catalog verification](../../crates/kernel/phoenix-plugins/src/catalog.rs).
- [Declarative registry](../../crates/kernel/phoenix-plugins/src/registry.rs), [declarative adapter](../../crates/kernel/phoenix-plugins/src/declarative.rs).
- [Current agent](../../crates/plugins/agents/phoenix-agent/src/lib.rs), [separate Prime Agent runtime](../../crates/plugins/agents/phoenix-agent-runtime/src/lib.rs), [lifecycle helpers](../../crates/platform/runtime/phoenix-runtime/src/lib.rs).
- [Model provider contract](../../crates/plugins/models/phoenix-models/src/provider.rs), [router construction](../../crates/plugins/models/phoenix-models/src/router.rs).
- [Tool registry/bundles](../../crates/plugins/tools/phoenix-tools/src/lib.rs), [typed invocation/outcome](../../crates/plugins/tools/phoenix-tools/src/lifecycle.rs).
- [Memory plugin family](../../crates/plugins/memory/phoenix-memory/src/plugins/plugin.rs), [subagent plugin adapters](../../crates/plugins/delegation/phoenix-subagents/src/plugin.rs).
- [Event-log implementation](../../crates/kernel/phoenix-events/src/log.rs), [event exports](../../crates/kernel/phoenix-events/src/lib.rs).
- [API state, route contributions, and plugin inventory](../../crates/hosts/phoenix-api/src/lib.rs).
- [Frontend integration client](../../apps/frontend/src/lib/integration.ts), [actual frontend scripts](../../apps/frontend/package.json), [frontend source guidance](../AGENTS.md).
- [Surreal adapter manifest](../../crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml), [accepted primary database ADR](../adr/ADR-012-surrealdb-primary-database.md).
- [Existing plugin-first architecture ledger](PLUGIN_FIRST_PLATFORM.md), [modular implementation plan](../PHOENIX_MODULAR_PLATFORM_IMPLEMENTATION_PLAN.md), [earlier plugin research](../PLUGIN_SYSTEM_RESEARCH.md).

### External architecture references

- [DeepSeek Harness official repository](https://github.com/deepseek-ai/deepseek-harness).
- [DeepSeek architecture](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/architecture.md).
- [Cordis primer](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/cordis-primer.md).
- [DeepSeek tool execution pipeline](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/tool-execution-pipeline.md).
- [DeepSeek profiles/bundle packaging](https://deepseek-harness.github.io/deepseek-harness/en/develop/basic/publish).
- [Rust function/ABI reference](https://doc.rust-lang.org/reference/items/functions.html).
- [Wasmtime security model](https://docs.wasmtime.dev/security.html).
- [Wasmtime component-plugin example](https://docs.wasmtime.dev/wasip2-plugins.html).

DeepSeek APIs are preview interfaces and can change. This plan adopts design principles, not compatibility with its JavaScript plugin ABI.

### Checks performed for this document

| Check | Result |
|---|---|
| Initial `git status --short` | Clean working tree |
| `git rev-parse HEAD` | `620e04d6e9a789d6dc99f3df7ad696720819f280` |
| Offline locked Cargo metadata | Succeeded; 93 workspace members |
| Targeted source/manifest/document inspection | Performed; observed boundaries and gaps recorded above |
| Document validation | Passed: fenced blocks, heading targets, 35 relative source links, whitespace, and all 93 workspace package classifications |
| Rust compilation/tests | Not run in this documentation-only task |
| Real database, migration, restore, or plugin activation | Not performed |
| Browser/frontend E2E | Not run |

**Final recommendation:** preserve Rust and the existing plugin investment, build a small trustworthy composition kernel, migrate real capability boundaries in verified slices, and treat independent Wasm loading and safe live replacement as explicit later milestones rather than prerequisites or already-implemented features.
