> Supporting material from the previous Phoenix handbook. Apply SKILL.md and current repository rules first. Treat examples, paths, commands and historical findings as leads to verify.

# Part B — Engineering & Optimization

## B1. Phoenix target architecture

Phoenix is plugin-first, but the plugin system must not become a distributed
ball of mud. The kernel provides platform services; plugins own feature
behavior.

### B1.1 Recommended logical layers

Use these boundaries (adapt names to the repository rather than forcing a mass
rename):

1. **Kernel / Host:** application lifecycle, configuration, plugin registry,
   capability broker, permissions, event routing, task supervision, health,
   metrics, tracing, and shutdown.
2. **Contracts / SDK:** versioned plugin interfaces, request/response DTOs,
   event envelopes, capability traits, error types, manifest schema, and
   compatibility helpers. Keep this small and stable.
3. **Domain capabilities:** reusable platform primitives such as agents, model
   routing, memory, tool execution, scheduler, policy, secrets, storage,
   messaging, and workflow orchestration. A capability is not automatically a
   plugin; keep stable cross-cutting primitives in the platform layer.
4. **Feature plugins:** own a cohesive vertical feature and its orchestration.
   A plugin calls host capabilities through declared interfaces, not by
   reaching into another plugin's private implementation.
5. **Adapters / Infrastructure:** SurrealDB, filesystem, process execution,
   HTTP clients, model providers, MCP/A2A transports, telemetry exporters, and
   OS integration.
6. **Frontend shell:** navigation, layout, plugin discovery/activation UI,
   shared design system, accessibility, and typed API/IPC adapters.
7. **Frontend plugin views:** independently loaded views/extensions that use a
   documented UI extension contract and cannot bypass host authorization.

### B1.2 Dependency direction

- Domain logic must not depend on React, UI frameworks, HTTP frameworks,
  SurrealDB SDK concrete clients, or provider SDKs.
- Plugin contract crates must not depend on plugin implementations.
- Plugins may depend on the stable SDK and explicitly declared capabilities;
  they must not import another plugin's private modules.
- Infrastructure implements domain-facing ports/interfaces; it must not define
  domain policy.
- Frontend components call typed application services/hooks, not raw database or
  privileged host APIs.
- Keep dependency graphs acyclic. Detect cycles rather than working around them
  with global registries or circular imports.
- Use dependency inversion at genuine boundaries. Do not create abstractions for
  every function or wrap a concrete type without a clear
  replacement/testing/security benefit.

### B1.3 Plugin ownership

A feature belongs to exactly one owning plugin or kernel capability. Define:

- Who owns its domain types and validation rules.
- Who owns its tables/records and migrations.
- Which APIs/events it exports.
- Which host capabilities it consumes.
- Which permissions it requires.
- How it is configured, observed, tested, upgraded, disabled, and removed.

Do not duplicate business logic in the kernel, a backend service, a frontend
hook, and a plugin. Keep authoritative policy in the backend/domain layer; keep
frontend validation as UX assistance, not security enforcement.

## B2. Plugin-first architecture: mandatory engineering standard

### B2.1 Plugin contract and manifest

Every installable or dynamically enabled plugin must have a validated manifest
containing at least:

- Stable plugin ID (machine-safe, globally unique within the host).
- Human-readable name and description.
- Plugin version and supported Phoenix plugin API/contract version range.
- Runtime kind (compiled-in Rust, sandboxed Wasm component, or explicitly
  approved UI extension).
- Entry point/artifact identifier and integrity digest.
- Declared capabilities and permission scopes.
- Configuration schema and defaults (secrets must be references, not embedded
  values).
- Required and optional dependencies with version constraints.
- Resource policy: execution timeout, memory ceiling, concurrency, queue depth,
  maximum input/output size, and retry budget.
- Health, lifecycle, and compatibility metadata.

Validate manifests before registration. Reject unknown required
fields/versions, invalid IDs, duplicate IDs, cyclic dependencies, unsupported
runtimes, invalid permissions, oversized metadata, and incompatible API ranges.
Never silently reinterpret a manifest as a broader permission request.

### B2.2 Stable interfaces

- Define narrow capability interfaces such as `ModelInference`, `MemoryStore`,
  `ToolExecution`, `EventPublish`, `SecretRead`, `FilesystemRead`, and
  `DatabaseAccess` only where needed.
- Keep request/response types serializable, explicit, versioned, and independent
  of private implementation types.
- Validate all untrusted input at the host boundary. TypeScript types and Rust
  compile-time types do not validate JSON received at runtime.
- Prefer explicit request/response structures over untyped maps or arbitrary
  JSON blobs. Use a JSON value only when the extension point genuinely needs an
  open schema.
- Add contract tests and compatibility tests for every plugin API change.
- Use semantic versioning consistently. A breaking contract change requires a
  major API version or an explicit migration adapter.
- Keep old plugin contracts supported only for a defined migration window; do
  not accumulate indefinite compatibility branches.

### B2.3 Runtime execution policy

**Trusted, first-party built-ins / in-process plugins:** compiled as workspace
crates with static linking and safe Rust. They are trusted and share the host
process; there is no sandbox around them.

**Untrusted or third-party executable plugins:** Phoenix runs them as contained
OS child processes speaking JSON-line/JSON-RPC over stdio (`StdioTransport` in
`crates/kernel/phoenix-plugins/src/host.rs`, host protocol version 1). Containment
is defense in depth:

- 60 s call timeout; 1 MiB frame cap; bounded tool count (256) and tool output
  (64 KiB); stderr chunked and redacted through `phoenix_security::Redactor`.
- Manifests (`plugin.toml`) are SHA-256 pinned against a catalog (`check_pin`,
  `hash_directory`); declared permissions are validated against a known list.
- Process-tree containment and teardown.
- Never load arbitrary native `.dll`, `.so`, or `.dylib` plugin binaries into the
  Phoenix process. Native code shares the host's authority and crash/security
  domain.

There is no Wasm runtime in the workspace today (no Wasmtime dependency). Do not
add one without an approved architecture change. If one is adopted later, apply
the same defense in depth: explicit host imports only (deny ambient
filesystem/network/process/env/clock/secrets), narrowly scoped revocable
capabilities, memory/table/instance limits, CPU fuel or epoch interruption plus
wall-clock deadlines and cancellation, bounded I/O and queue depth, separate
worker processes for high-risk work, a pinned and updated runtime, and
adversarial tests for escape, resource exhaustion, malformed payloads, and
host-call abuse.

A plugin must never receive the full database client, arbitrary shell access,
all environment variables, or unrestricted secrets merely for convenience.

**Permission names are not enforcement.** In Phoenix only `services.register`,
`tools.register`, `routes.register`, and `tasks.spawn` (plus
`accessible_services`) are actually enforced; other permission strings are
declarative. Never infer that a capability is checked because a permission name
exists - verify the enforcement path.

### B2.4 Lifecycle and failure isolation

Implement explicit states such as
`Discovered -> Validated -> Registered -> Starting -> Ready -> Draining -> Stopped/Failed`.
Names may vary, but transitions must be observable and tested.

- Startup is bounded and cancellable. A plugin that does not become ready must
  fail without hanging host startup indefinitely.
- Shutdown drains in-flight work within a deadline, cancels remaining tasks,
  releases resources, and reports incomplete cleanup.
- Hot reload is generation-based: stop accepting new work on the old
  generation, drain it, start and health-check the new generation, then switch
  traffic; preserve rollback ability.
- A plugin crash must not crash the kernel or unrelated plugins.
- Circuit-break repeatedly failing dependencies; do not retry indefinitely.
- Decide per operation whether failure is closed or degraded. Authorization,
  secret access, and policy checks must fail closed. Optional UI decoration may
  degrade gracefully.
- Do not swallow plugin errors. Return structured failure categories and attach
  correlation IDs.

### B2.5 Events, tools, and dynamic registration

- Events use a versioned envelope with event ID, schema version,
  producer/plugin ID, timestamp, correlation/trace ID, and payload.
- Assume delivery may be duplicated or delayed. Consumers that perform side
  effects must be idempotent or use deduplication keys.
- Use bounded queues and backpressure. Never use an unbounded queue as a
  substitute for a capacity plan.
- Define ordering guarantees only where necessary and implement them
  explicitly.
- Tool registration must be namespaced and deterministic. Validate schema,
  permission scopes, idempotency, timeout, output size, and cancellation before
  exposing a tool to agents.
- Runtime-loaded MCP/A2A tools must pass the same validation, authorization,
  audit, and resource-budget path as built-in tools.
- Never let prompt text or model output grant capabilities. Model-generated tool
  calls are requests; the host independently authorizes them.
- Do not execute generated code in the Phoenix process. Use a dedicated
  sandbox, resource budget, filesystem workspace, and explicit network policy.

### B2.6 Plugin storage and SurrealDB ownership

- Each plugin owns its schema/migrations and logical records. Use an explicit
  table/record namespace convention or database namespace strategy appropriate
  to the deployment.
- A plugin may only access records through its declared data capability and
  authorization scope.
- Do not hand out a root/admin SurrealDB client to plugins.
- Keep query construction and schema mapping in a repository/adapter owned by
  the feature or shared data capability; do not scatter raw SurrealQL strings
  through agents, handlers, and React components.
- Migrations are versioned, reviewed, repeatable where possible, and have a
  rollback/forward-recovery plan.
- Cross-plugin joins/workflows should use explicit host services or well-defined
  read models, not reach through another plugin's tables without a contract.
- Test plugin uninstall/disable behavior: data retention, data export, cleanup,
  and dependencies must be explicit. Never silently delete user data when
  disabling a plugin.

### B2.7 Plugin frontend extensions

- Frontend extensions receive a constrained UI context and typed, authorized
  host APIs; do not expose raw privileged IPC or backend internals.
- Keep plugin UI isolated by route/feature boundary and lazy-load it.
- Validate messages crossing iframe/worker/host boundaries; verify origin and
  message schema where relevant.
- Avoid arbitrary `eval`, `new Function`, remotely injected scripts, or
  untrusted HTML rendering.
- Do not let plugin CSS or global state corrupt the host shell. Prefer scoped
  styles and versioned design tokens/components.
- Every UI extension has loading, empty, permission-denied, error, and
  unavailable states.
- Current implementation note: Phoenix has no runtime plugin-UI extension
  mechanism today. Frontend views are statically registered (single source of
  view IDs) and lazy-loaded, and plugin management is backend API panels. Treat
  this section as the contract for any future UI extension, not as a
  description of current behavior.

## B3. Rust backend: safety, architecture, correctness

### B3.1 Unsafe code prohibition

The policy is **zero new first-party unsafe**. Every first-party crate that
needs no FFI must declare:

```rust
#![forbid(unsafe_code)]
```

Current reality is a ratchet, not a finished fact: OS/FFI-boundary crates are
the only permitted exceptions, a handful of zero-unsafe crates still lack the
attribute, and not every member inherits workspace lints. The authority for
current counts is `scripts/integrity/integrity-baseline.json` and
`scripts/qa/rust-strictness-baseline.json` - never quote prose counts from
AGENTS.md or other documents. No new unsafe site and no new suppression is ever
acceptable; when touching an existing one, reduce it or justify it in review. Do not use
`#[allow(unsafe_code)]`, `#[expect(unsafe_code)]`, unsafe blocks, unsafe traits,
unsafe impls, unsafe extern blocks, or unsafe attributes as an escape hatch. Do
not replace explicit unsafe with an unreviewed FFI wrapper or native plugin
loader.

Important distinction: this policy forbids unsafe in **Phoenix's first-party
code**. A third-party crate may internally use unsafe Rust. Do not claim that
the entire dependency graph is unsafe-free unless it has actually been audited.
Prefer safe, maintained dependencies; review security advisories, provenance,
maintenance, and dependency necessity. For high-assurance builds, add a
deliberate transitive unsafe-code audit and document its limits.

### B3.2 Workspace lint baseline

Use a workspace-wide policy equivalent to the following, adjusted only for the
actual stable Cargo/Rust version and lint compatibility:

```toml
[workspace]
resolver = "2"

[workspace.lints.rust]
unsafe_code = "forbid"
warnings = "deny"
unused_must_use = "deny"

[workspace.lints.clippy]
all = "deny"
pedantic = "warn"
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
unimplemented = "deny"
```

Each first-party package should inherit workspace lints:

```toml
[lints]
workspace = true
```

Phoenix's actual `Cargo.toml` currently differs from this target: `all` and
`pedantic` are `warn` at the table (escalated only by the final `-D warnings`
gate), `unsafe_code` is not set in `[workspace.lints]` (crate-level
`#![forbid]` plus the strictness ratchet covers it), and only some members
inherit lints via `[lints] workspace = true`. Never silence a warning in a
non-inheriting crate; fix it or make it inherit deliberately.

Retain the crate-root `#![forbid(unsafe_code)]` as an explicit, hard-to-weaken
guard. Lint groups evolve; verify each configured lint against the pinned
toolchain. Do not add blanket `allow` attributes to silence new warnings. Fix
the cause or deliberately redesign the code.

### B3.3 Strict Rust coding rules

- Prefer explicit domain types and enums over stringly typed states or boolean
  parameter combinations.
- Use newtypes for identifiers, validated paths, resource quantities,
  model/provider IDs, and security-sensitive values.
- Keep public APIs small; document behavior, errors, invariants, and lifecycle.
- Prefer exhaustive `match` handling for domain states. Do not add catch-all
  branches that hide newly introduced variants unless forward compatibility
  explicitly requires it.
- Use `Result` for expected failures. Define domain errors with a structured
  error type (for example `thiserror`) and attach context at application
  boundaries.
- Avoid `unwrap()`, `expect()`, `panic!()`, `todo!()`, and `unimplemented!()` on
  production paths. Tests may use clear assertions; production code must handle
  failure explicitly.
- Do not silently convert errors into defaults, empty results, success values,
  or `None` unless that is the documented domain behavior.
- Avoid boolean flags that create ambiguous behavior; use
  enums/options/config structures.
- Do not expose internal mutable state. Keep invariants inside the owning
  module.
- Prefer immutable data and pure functions for policy and transformation logic.
- Keep functions cohesive. Split functions when responsibilities, error paths,
  or state transitions become difficult to reason about; do not split
  mechanically to satisfy arbitrary line counts.
- Use `pub(crate)` or private visibility by default. Expand visibility only when
  a real cross-module contract requires it.
- Avoid global mutable state, static registries, and hidden initialization
  order. Inject dependencies through explicit constructors or host context.
- Do not use `transmute`, raw pointer tricks, custom allocators, manual SIMD,
  unchecked indexing, or low-level shortcuts. A safe, measured design is the
  default.

### B3.4 Ownership, allocation, and data layout

- Borrow when a value is only read; move when ownership should transfer; clone
  only when semantics or lifetime require it.
- Before replacing clones, identify whether the clone is expensive. Cloning a
  small `Copy`/cheap value is often clearer than complex lifetime plumbing.
- Use `Arc` for genuinely shared immutable ownership; add `Mutex`/`RwLock` only
  when shared mutation is required.
- Prefer message passing and single-owner state for highly concurrent
  components where it simplifies synchronization.
- Keep critical sections short. Never hold a synchronous lock across `.await`.
- Avoid nested locks and establish a global lock order if multiple locks are
  unavoidable.
- Reuse buffers or use `Bytes`/shared immutable buffers when profiling
  demonstrates large payload-copy costs.
- Reserve collection capacity when the size is known or cheaply estimated; do
  not reserve arbitrary huge capacities.
- Use iterators and slices where they improve clarity; do not contort code to
  eliminate every allocation.
- Avoid repeated serialization/deserialization between internal layers. Convert
  at real process/network/plugin boundaries.
- Avoid storing large duplicated JSON blobs when a typed, normalized
  representation or reference is appropriate.

### B3.5 Async, Tokio, and concurrency

- Use one intentionally configured Tokio runtime per process boundary. Do not
  nest runtimes or call `block_on` inside async request paths.
- Never block an async worker with synchronous file, process, CPU-heavy, or
  blocking network operations. Use async APIs where available; otherwise use
  bounded `spawn_blocking` or a dedicated worker pool.
- Bound `spawn_blocking` concurrency with a semaphore or an explicit worker
  pool. `spawn_blocking` is not an unlimited CPU scheduler.
- Do not create detached tasks without lifecycle ownership. Track task handles,
  cancellation, deadlines, and shutdown behavior.
- Bound every channel, queue, worklist, batch, and in-flight request. Define
  what happens when capacity is reached.
- Apply timeouts and cancellation to outbound calls, plugin execution, model
  inference, tool execution, database operations, and shutdown.
- Use semaphores to protect scarce resources such as GPU/model slots, database
  capacity, subprocess slots, and provider rate limits.
- Avoid unbounded `select!`/retry loops, busy polling, and immediate hot
  retries. Use backoff with jitter and a total retry/deadline budget.
- Make retry policy operation-aware. Do not retry non-idempotent side effects
  unless an idempotency key or deduplication mechanism makes it safe.
- Avoid holding a lock across `.await`; do not run arbitrary plugin callbacks
  while holding host locks.
- Use structured cancellation. A cancelled parent operation should not leave
  orphan tool calls or subprocesses running indefinitely.
- Ensure backpressure propagates to producers. Do not hide overload by spawning
  more tasks.

### B3.6 CPU, process, and I/O boundaries

- CPU-heavy work (embedding transforms, parsing, image/audio processing,
  compression, large graph traversal) must run on a bounded CPU execution path,
  not the async reactor.
- Process execution must use argument arrays rather than shell string
  concatenation. Validate executable identity, arguments, working directory,
  environment, timeout, output cap, and termination behavior.
- Use allowlisted executables and subcommands for agent tools. A model-generated
  command is untrusted input.
- Limit stdout/stderr capture and kill child processes on timeout/cancellation.
- Use streaming for large files/responses instead of loading unlimited data into
  memory.
- Avoid repeated filesystem scans and expensive metadata checks in hot request
  paths; cache only with explicit invalidation and permission checks.

### B3.7 Error handling and resilience

- Separate user errors, validation failures, authorization failures, retryable
  infrastructure failures, permanent provider errors, cancellation, and
  internal bugs.
- Keep a single authoritative error mapping at each boundary (domain ->
  API/IPC/plugin protocol).
- Include context and correlation IDs without logging secrets or full sensitive
  payloads.
- Retry only known transient failures and only within a bounded budget.
- Use circuit breakers and bulkheads for unstable external providers and
  plugins.
- Add idempotency keys for operations that can be retried after timeouts.
- Do not expose raw database/stack traces to the UI. Preserve details in
  protected logs.
- Gracefully degrade optional capabilities, but fail closed on permissions and
  policy enforcement.
