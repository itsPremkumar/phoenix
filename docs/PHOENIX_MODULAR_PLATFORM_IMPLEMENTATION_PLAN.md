# Phoenix modular platform: architecture audit and implementation plan

**Status:** architecture audit documented; additive plugin-contract, tool-bundle, bot-mode, bot-directory, delegation-provider routing, subagent-catalog, and repository-backed detached child-run lifecycle slices implemented in source; broader composition work remains uncompiled and unverified
**Audit date:** 2026-10-26
**Primary database:** SurrealDB (accepted in ADR-012 and selected by the root `phoenix.toml`)
**Scope:** the current checkout at `C:\Users\PREM KUMAR\Videos\phoenix`. This is a source-based map, not a claim that every feature is currently integrated or production-ready.

## 1. Executive summary

Phoenix is already a large Rust-first agent platform rather than a greenfield app. It has a multi-crate Rust workspace, a Next.js/React frontend, an Axum API, a SurrealDB backend with extensive repository adapters and schema, SQLite compatibility/migration code, a native plugin lifecycle host, declarative packages, external process plugins, MCP and other protocol integrations, and a large body of feature-specific modules and tests.

The requested direction is to make Phoenix a cohesive plugin-first platform. The core gap is composition: many capabilities have plugin or repository abstractions, but the live service does not uniformly construct every capability through those abstractions. `phoenix-cli/src/serve.rs` branches on `database.engine`, opens `SurrealRepositories` for SurrealDB, and also creates a SQLite `Store` that remains an input to legacy tooling/API paths. Thus SurrealDB is the primary target and configured engine, while complete Surreal-only runtime parity still requires inventory and end-to-end verification. This plan does not describe SQLite as primary.

The work should proceed from an audited baseline into shared contracts and lifecycle composition, then remove direct persistence coupling feature family by feature family. Existing UI, routes, protocol support, data, and extension trust boundaries stay intact. A module is not considered complete merely because its crate, adapter, plugin manifest, route, or test exists: it must be configured, activated, reachable in the real serving path, and verified.

## 2. Current architecture map

### Runtime and request flow

```text
Next.js / React operator UI (apps/frontend)
  -> Next catch-all API relay + explicit route/payload/SSE bridge
  -> Rust phoenix-cli composition root (`phoenix serve`)
  -> Axum API (`phoenix-api`)
  -> agent/runtime and domain services
  -> repository traits (`phoenix-storage`)
  -> SurrealDB engine/schema/repositories (`phoenix-storage-surrealdb`)
  -> provider, tool, protocol and external-service adapters
```

- **Composition and executable:** `crates/hosts/phoenix-cli` owns CLI commands and service assembly. `src/serve.rs` checks loopback binding/auth constraints, selects database engine from config, performs startup recovery, constructs model/tool/agent/API services and workers, and serves HTTP.
- **HTTP/API:** `crates/hosts/phoenix-api` uses Axum. `src/routes/` contains feature route families (auth, threads, sessions, memory, graph, projects, workflows, workforce, plugins, skills, automation, cron, protocols and many others). `AppState` and `Extras` carry shared services and optional repository interfaces. Some feature handlers still use the compatibility `Store` directly.
- **Agent and execution:** `phoenix-agent` owns the primary agent loop and tool/model/memory interaction. Supporting crates include `phoenix-runtime`, `phoenix-orchestrator`, `phoenix-supervisor`, `phoenix-pipeline`, `phoenix-harness`, `phoenix-swarm`, `phoenix-scheduler`, `phoenix-automations`, `phoenix-cron`, `phoenix-checkpoint` and workflow/recipe crates.
- **Models and tools:** `phoenix-models` owns descriptors, provider routing, retries, capability checks and provider adapters. `phoenix-tools` supplies a large tool catalog and handlers; execution, policy, patching, sandbox, browser, document, code graph and web behavior live in focused crates.
- **Persistence:** `phoenix-storage-surrealdb` owns the embedded/server SurrealDB engine, schema, repositories, migration/import and backup surfaces. `phoenix-storage` owns repository contracts and a SQLite compatibility `Store`. New durable application data should use SurrealDB. SQLite remains for compatibility/import/fixtures/transition paths, not a peer primary database.
- **Frontend:** `apps/frontend` is Next.js 15, React 19, TypeScript and Tailwind. Its relay at `src/app/api/[...path]/route.ts` is the browser-to-Rust boundary; `src/lib/phoenix/` contains explicit route, payload and SSE translations. `apps/web` is a smaller fallback UI and must remain until an evidence-based retirement decision. `apps/backend` README says its Alpha Python route sources are contract pins, not a running backend.
- **Other integration surfaces:** `phoenix-mcp`, `phoenix-a2a`, `phoenix-acp`, `phoenix-channels`, `phoenix-gateway`, `phoenix-web`, `phoenix-browser` and `phoenix-python` serve distinct protocol/runtime boundaries. Preserve their existing contracts.

### Crate/module inventory by category

This groups every current workspace crate into navigation families. “Module” here means a Rust crate or frontend app; not every crate is a plugin or independently deployable service.

| Category | Current crates/apps |
|---|---|
| Contracts and foundations | `phoenix-core`, `phoenix-contracts`, `phoenix-config`, `phoenix-identity`, `phoenix-trust`, `phoenix-security`, `phoenix-secrets`, `phoenix-events`, `phoenix-observability`, `phoenix-vitals`, `phoenix-arch-tests` |
| Agent, cognition and harness | `phoenix-agent`, `phoenix-subagents`, `phoenix-runtime`, `phoenix-cognition`, `phoenix-harness`, `phoenix-pipeline`, `phoenix-checkpoint`, `phoenix-orchestrator`, `phoenix-supervisor`, `phoenix-brain`, `phoenix-epistemic`, `phoenix-decisions`, `phoenix-learning`, `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-evals`, `phoenix-proactive` |
| Models, tools and extensibility | `phoenix-models`, `phoenix-tools`, `phoenix-plugins`, `phoenix-extensions`, `phoenix-hooks`, `phoenix-skills`, `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-execpolicy`, `phoenix-unified-exec`, `phoenix-sandbox`, `phoenix-environments`, `phoenix-python`, `phoenix-durable-core`, `phoenix-durable-agent`, `phoenix-durable-api`, `phoenix-durable-env`, `phoenix-durable-ext`, `phoenix-durable-plugin`, `phoenix-durable-storage` |
| Storage, memory and knowledge | `phoenix-storage`, `phoenix-storage-surrealdb`, `phoenix-memory`, `phoenix-codegraph`, `phoenix-graphrag`, `phoenix-research`, `phoenix-turso-bench`; top-level `memory/` contains a separate extensive typed memory/retrieval implementation and needs explicit ownership/reuse audit |
| Work and orchestration | `phoenix-swarm`, `phoenix-scheduler`, `phoenix-cron`, `phoenix-automations`, `phoenix-recipes`, `phoenix-supervisor`, `phoenix-checkpoint`, `phoenix-orchestrator` |
| API and protocol adapters | `phoenix-api`, `phoenix-gateway`, `phoenix-mcp`, `phoenix-a2a`, `phoenix-acp`, `phoenix-channels`, `phoenix-web`, `phoenix-browser`, `phoenix-voice` |
| Product capabilities | `phoenix-documents`, `phoenix-office`, `phoenix-letta`, `phoenix-codegraph`, `phoenix-graphrag` |
| Executable / user interfaces | `phoenix-cli`, `apps/frontend`, `apps/web`; `apps/backend` is documented as non-running source pins |

The `crates/hosts/phoenix-api/src/routes/` list is the authoritative route-module index. The plugin and feature inventory should eventually be generated from workspace manifests plus runtime registrations so that source presence is not confused with activated functionality.

## 3. Existing plugin and extension architecture

`crates/kernel/phoenix-plugins` currently contains several related but distinct mechanisms:

| Mechanism | Current purpose and trust boundary |
|---|---|
| Linked `PhoenixPlugin` / `PluginHost` | Trusted Rust code compiled into Phoenix; manifest/API version, dependencies, explicit grants/settings, deterministic activation, typed plugin-scoped services/tools, status and rollback/shutdown. Does not load arbitrary native libraries. |
| Declarative package registry | Install/enable/upgrade/remove bounded JSON packages that contribute HTTP/allowlisted-command tools. Manifests validate IDs, versions, schema/risk, dependencies and size. Execution remains inside host tool policy. |
| External process host | `plugin.toml` discovery, catalog hash pinning, stdio transport and tool proxy; separate process trust boundary. Needs lifecycle/deadline/crash/resource hardening to be assessed before broad production claims. |
| Capability registry | Generic named provider registry with explicit named selection errors and deterministic first-available selection when no name is configured. It should not silently switch an explicitly chosen unavailable provider. |
| `phoenix-extensions` | Typed manifests and extension/channel surface declarations, including trust/runtime identity and manifest admission. Distinct from a plugin code loader. |
| Hooks, skills, MCP, channels | User/operator-defined workflow/policy, skill content, protocol tools, and message adapters respectively. They may be managed/integrated by plugins but retain their semantics and existing controls. |

### Target plugin taxonomy and interfaces

Every capability should be cataloged with a stable category and subcategory. Only capabilities that need independent configuration/lifecycle/selection should become plugins; foundational domain contracts stay ordinary reusable modules.

| Category | Subcategories | Contribution boundary |
|---|---|---|
| `models` | provider, embedding, reranker, judge | model-provider/embedding traits, typed capabilities, streaming/cancel/usage/error semantics |
| `tools` | filesystem, shell, browser, code, office, web, MCP | typed tool spec and handler; host retains policy, approval, sandbox, timeout and output bounds |
| `memory` | storage, encoder, retrieval, consolidation, graph | `MemoryRepository`/service and retrieval contributions; one SurrealDB authority |
| `storage` | surreal primary, sqlite import/compat | domain repository contracts; migration and health capabilities; no engine types in domain crates |
| `orchestration` | planner, verifier, subagent role, swarm strategy, workflow | bounded plan/execute/verify contracts with run lineage, ownership, budget, cancellation |
| `integrations` | protocol, channel, web search, browser, external service | protocol adapters with explicit identity, egress, credentials and lifecycle |
| `observability` | metrics, tracing, audit observer, diagnostics | redacted bounded event/telemetry interfaces; no ability to mutate policy |
| `ui` | navigation, panel metadata, settings schema | versioned declarative metadata rendered by the host; no arbitrary scripts in the browser origin |
| `harness` | prompt packs, skills, hooks, context strategies | versioned, provenance-aware contributions within model/tool/data permissions |

### Dependency and lifecycle rules

- Stable ID format: lowercase namespaced IDs (`phoenix.models.openai_compatible`); category and subcategory are explicit manifest fields.
- Manifest includes plugin API compatibility, semantic version, required and optional dependencies with version constraints, capability declarations, config schema/version, requested permissions, resource limits, trust/runtime kind, and health metadata.
- Lifecycle: `discover -> validate -> resolve -> preflight -> prepare -> activate -> health -> quiesce -> deactivate`. Activation order is a deterministic topological sort. Failure rolls back partial registrations in reverse dependency order. Required plugin failure aborts startup; optional plugin failure is visible and cannot make dependents appear ready.
- Operator grants remain explicit and separate from requested permissions. Plugin config is schema-validated and versioned. Secret references resolve via Phoenix secret management and are not persisted in plugin manifests or logs.
- Extension calls cannot bypass run ownership, policy, approval, egress, sandbox, audit, rate/size limits or repository authorization.
- Trusted linked Rust, declarative, process, MCP and future WASM runtimes remain distinct. Process isolation is not automatically OS sandboxing; arbitrary native dynamic loading is out of scope. WASM is future work until a real host ABI, resource caps, and security review exist.
- Stable shared contracts live below adapters. Avoid cycles: `phoenix-core/contracts -> domain services -> adapters`; plugin host composes implementations; `phoenix-cli` (or a later dedicated composition crate) is the sole process composition root; API and frontend consume contracts.

## 4. Findings, issues and risks

1. **Primary DB versus runtime parity:** ADR-012 is accepted, root `phoenix.toml` selects `engine = "surreal"`, and `serve.rs` has a Surreal branch. Yet `serve.rs` also opens SQLite `Store` and passes it into legacy composition/tooling, and the Surreal storage crate documents incomplete runtime parity. This is the highest-priority integration gap.
2. **Plugin coverage:** `PluginHost` is real but not universal. Models, most storage, memory, schedulers, API route contributions and UI metadata are not all composed as plugin contributions. Existing abstractions should be extended, not replaced wholesale.
3. **Storage duplication:** root `memory/`, `crates/plugins/memory/phoenix-memory`, `phoenix-letta`, graph/memory repositories and SQLite compatibility have overlapping concepts. Build a call-site/data ownership map before consolidation; only consolidate after semantic parity and migration evidence.
4. **Large composition modules:** CLI serve/setup, `phoenix-api/src/lib.rs`, route modules, tool catalog and compatibility `Store` carry broad wiring/domain responsibilities. Extract domain services incrementally behind the existing traits; preserve route and DTO behavior.
5. **Migration management:** `migrations/` contains SQLite SQL history with repeated numeric prefixes. Surreal schema is extensive and uses `IF NOT EXISTS`, which is not a substitute for versioned changes to already-defined fields/indexes. Establish checksummed per-engine migration history and restore procedures before schema changes.
6. **Configuration drift:** root local config selects Surreal, while `phoenix.toml.example` currently selects SQLite. Reconcile examples/defaults with explicit compatibility/import instructions; never silently select an alternate engine on connection failure.
7. **Docs drift:** multiple architecture, parity and implementation plans overlap. Declare one current architecture/implementation ledger and mark other files as feature specs, ADRs, research, or historical reports; do not delete them as cleanup.
8. **Security/operations:** loopback binding guard is present. Plugin trust, egress, secret handling, owner scoping, process isolation, error visibility, retention, and shutdown/recovery must be tested at the integrated runtime boundary.
9. **Working tree state:** there are pre-existing local changes. Preserve them; do not reset, clean, reorder the index, delete worktrees, or assume dirty work is disposable. This audit has not performed a full worktree/branch integration audit.

## 5. Target platform structure

Do not move all files into a new tree as a first step. The target is a logical structure expressed through stable crates and feature directories:

```text
contracts/                 versioned plugin, API, event and domain contracts
crates/kernel/phoenix-core/        shared IDs, errors and policy-neutral domain types
crates/phoenix-*/           focused domain services and adapters
  plugin-sdk/               (future only if justified) stable author-facing helpers
  plugins/                  host, manifests, catalog and runtime adapters
  storage-surrealdb/        primary DB connection/schema/migrations/repositories
  storage/                  repository traits + SQLite transition/import adapter
  api/routes/<category>/    versioned route contracts by feature family
apps/frontend/              existing Next.js user-facing client and relay
config/plugins/<category>/  schemas/default metadata only; secrets via references
docs/architecture/          current architecture, inventories, dependency map, ADRs
migrations/surrealdb/       ordered, checksummed, reversible/restore-documented changes
```

Naming: plugin IDs use `phoenix.<category>.<name>`; Rust crate names remain `phoenix-<domain>`; Rust module identifiers remain `snake_case`; external API/plugin fields remain explicit `snake_case`; routes preserve current paths unless a versioned migration is approved and bridged.

## 6. Incremental implementation strategy

### Stage 0 — preserve baseline and establish truth

- Record commit, staged/unstaged/untracked state, worktree refs and local data locations without changing them.
- Inventory active binaries, workspace membership, runtime plugin registrations, route modules, repository traits/adapters, config defaults and generated/reference material.
- Run baseline checks only where environment/time allow and record exact commands/results; do not attribute existing failures to later changes.
- Identify sensitive local state before publishing diagnostics; never copy `.env`, database contents, tokens or user conversation data into docs.

### Stage 1 — contracts and architecture ledger

- Create a generated or source-backed module/plugin inventory and dependency map (crate edges, plugin dependencies, API/data dependencies).
- Define one plugin contribution envelope and stable lifecycle/error/health contract while retaining current `PhoenixPlugin`, package, process and extension APIs through adapters.
- Add clear API contract inventory for methods, paths, DTOs, auth/ownership, errors, pagination and SSE. Preserve the frontend relay as the only compatibility mapping layer.
- Add duplication map for memory/retrieval, scheduler/cron, workforce/subagents and overlapping plugin/extension mechanisms; mark canonical owner per behavior before edits.

### Stage 2 — plugin-first composition in safe vertical slices

- Keep the CLI as the only process composition root. Introduce a typed `PlatformBuilder`/composition service in a focused crate only if it removes duplication without cycles.
- First migrate already-proven surfaces (tool/provider selection or observers) into host-registered contributions with typed handles, validation, health and metrics; keep all currently available implementations mounted by default.
- Add integration boundaries for API route families as host-owned route contributions with collision checks and immutable base security middleware. Preserve every route and response.
- Add catalog lifecycle management for install/config/grant/enable/upgrade/disable and safe activation. Do not dynamically load native libraries or execute package install scripts.
- Consolidate duplicates by forwarding wrappers to one canonical service; maintain compatibility facades and data for at least one migration window.

### Stage 3 — SurrealDB primary-path completion

- One configured Surreal engine/client lifecycle per Phoenix process, injected into all repositories/services. Establish connection timeout, bounded retry, health/readiness, shutdown, local KV/server endpoint validation, credentials and namespace/database rules.
- Remove mandatory SQLite `Store` construction from the Surreal serving path as each direct Store-dependent feature receives an equivalent repository contract and Surreal adapter. SQLite compatibility/import remains an explicit mode, never a fallback.
- Feature parity order: identity/ownership/auth; threads/conversations/transcripts/context; runs/events/checkpoints/approvals/tool ledger; tasks/goals/workflows; memory and graph; plugins/config/install/execution history; projects/workforce/subagents/swarms; scheduling/automation; audit/usage/operations/artifacts/skills; remaining feature families.
- Use Surreal transactions for coupled updates (run/event, task lease/event, approval/checkpoint, memory item/edge, identity/ownership). Enforce owner scoping, unique keys, record links, indexes, schema constraints, retention and idempotency at the repository/schema boundary.
- Maintain derived indexes/embeddings as rebuildable data. Store plugin config/install/grants and execution provenance in SurrealDB where their authority is durable runtime state; filesystem assets remain files with checksummed metadata where appropriate.

### Stage 4 — migrations, backup and recovery

- Add ordered Surreal migration IDs, checksums, applied ledger, preflight, backup-before-upgrade, bounded lock/lease, resumable progress and postconditions. Fail on checksum drift.
- SQLite import is read-only on source, dry-runnable, deterministic/idempotent, checkpointable, relationship-aware, owner-aware, and verified with source/destination counts plus canonical digests. Preserve original files and export until a restore drill passes.
- Rollback for destructive schema/data changes is restore-based and documented with exact commands. Avoid pretending every schema change can be transactionally reversed.
- Test crash/restart, partial import, duplicate re-run, conflicting versions, failed transaction rollback, backup integrity, restore and post-restore health.

### Stage 5 — API/frontend and runtime integration

- Preserve frontend technology and functionality. Define typed API contracts and compatibility bridges; retain unknown-route `501` behavior and explicit errors.
- Wire every route family to plugin/domain services through stable state interfaces, not plugin-owned HTTP handlers that bypass middleware.
- Real local end-to-end: browser -> Next relay -> Axum -> agent/plugin -> SurrealDB -> SSE/UI. Verify cancellation, auth, ownership, persistence across restart, plugin state and visible failure behavior.

### Stage 6 — hardening and maintainability

- Add dependency rules/architecture tests, plugin manifest and graph validation, deterministic registration tests, lifecycle rollback and shutdown tests, permission-denial tests, failure injection, concurrency tests and diagnostics.
- Add structured tracing with run/plugin/repository correlation IDs, redaction, health/readiness and bounded telemetry; durable execution history goes to SurrealDB, ephemeral metrics/log streams do not duplicate domain state.
- Document plugin author workflow, config schema, migrations, local debug steps, known limitations and feature-level implementation status. Claim completion only for wired, tested paths.

## 7. Test and verification approach

The user requested verification, so tests are part of implementation. Run focused checks after each stage, then broader gates. Do not use mocks as the sole evidence for production wiring.

1. **Baseline/static:** `cargo fmt --check`; `cargo metadata --no-deps`; architecture/dependency checks; frontend typecheck and lint; record pre-existing errors.
2. **Plugin unit/contract:** manifest/schema validation, API compatibility, dependency/version resolution, grants, deterministic activation, service visibility, duplicate contribution rejection, rollback, shutdown, health, external host deadline/protocol/crash behavior.
3. **Surreal integration:** real embedded SurrealKV tests for schema/migrations, owner isolation, uniqueness, graph relations, FTS/vector, transaction atomicity, repository parity, restart durability and backup/restore. Verify configured engine uses Surreal as authority and no silent SQLite writes occur.
4. **SQLite compatibility/import:** retain existing compatibility tests; test dry-run/repeat/resume/counts/digests and unchanged source database.
5. **API contracts:** route method/path/body/response/error/auth/ownership/pagination/SSE and plugin contribution collision tests.
6. **Frontend:** existing TypeScript, unit/contract tests for relay transformations and SSE, then browser E2E against a real local server/database for primary user paths.
7. **Failure/recovery/security:** startup with missing DB/config/provider, transaction failure, interrupted run/tool/task, concurrent claims, plugin activation failure, permission/egress denial, secret redaction, graceful shutdown/restart and restore drill.
8. **Windows operator smoke:** clean build/config from example, launch embedded DB, health/readiness, UI/API action, plugin inspection, stop/restart, logs, backup/restore, and debug instructions.

Every result records command, environment, date, exit status and coverage boundary. A compile passing is not proof that an integration works.

## 8. Local Windows workflow (existing project baseline)

These are orientation instructions; verify against the current CLI help as implementation proceeds.

```powershell
# From the repository root
cargo fmt --check
cargo check --workspace
cargo test -p phoenix-plugins
cargo test -p phoenix-storage-surrealdb
cargo run -p phoenix-cli -- --help
cargo run -p phoenix-cli -- serve --help

# Frontend
Set-Location apps\frontend
npm ci
npm run typecheck
npm run build
```

Use a copied `phoenix.toml` derived from `phoenix.toml.example`; explicitly set `[database] engine = "surreal"` and a local Surreal path. Set provider credentials through environment variables/secret references, not committed TOML. Start the Rust server and frontend according to CLI/package scripts; check `/api/health` and `/api/ready`. Debug with `RUST_LOG=phoenix=debug,tower_http=info` and inspect structured logs. Use the documented Phoenix backup/restore commands before migration work. Exact command syntax and required environment are not yet verified in this audit and must be checked with the CLI's live `--help` before this section is marked final.

The native Swarm plugin API is exposed only when SurrealDB is selected, the plugin is active, and both secrets below are present. Generate them once and keep them stable across restarts; changing the identity secret invalidates signatures on existing Swarm credentials. Keep these as per-user Windows environment variables rather than committing them:

```powershell
$operatorToken = [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
$identitySecret = [Convert]::ToBase64String([Security.Cryptography.RandomNumberGenerator]::GetBytes(32))
[Environment]::SetEnvironmentVariable("PHOENIX_SWARM_OPERATOR_TOKEN", $operatorToken, "User")
[Environment]::SetEnvironmentVariable("PHOENIX_SWARM_IDENTITY_SECRET", $identitySecret, "User")
```

Open a new PowerShell session after setting them. The operator token is sent in `X-Operator-Token`; worker credentials use the Swarm API's worker authentication contract. The plugin-owned routes use `/api/plugins/phoenix.swarm/v1/swarms/{swarm_id}/...`, separate from Phoenix workforce routes at `/api/swarms/{swarm_id}/...`. If either secret is missing, the server logs that the native Swarm API contribution was not mounted; the existing workforce API remains separate.

Configure operational limits through the plugin settings in `phoenix.toml`; the fields below are examples, and omitted values retain the existing defaults:

```toml
[plugins."phoenix.swarm.core"]
enabled = true

[plugins."phoenix.swarm.core".settings]
worker_capacity = 32
provider_concurrency = 12
task_limit = 512
lease_ttl_secs = 1800
credential_ttl_secs = 3600
session_heartbeat_secs = 30
session_timeout_secs = 120
max_payload_bytes = 262144
message_ttl_secs = 86400
replay_batch = 256
operator_activation_required = true
```

External catalog-backed plugin verification is available as `phoenix plugins verify <id>`. By default it reads `catalog.toml` from the external plugin root; override with `--root <directory>` and `--catalog <file>` when using a separate source tree or catalog. This verifies the installed source tree and manifest but does not change the existing automatic manifest-discovery path.

## 9. Implementation status and limitations at audit

| Area | Evidence in checkout | Status |
|---|---|---|
| Rust-first workspace and focused crates | Root `Cargo.toml`, `crates/` | Present; cohesion and dependency constraints need generated inventory |
| Next.js/React frontend | `apps/frontend/package.json`, route relay, source guidance | Present; preserve |
| Axum API and route modules | `phoenix-api` with broad `routes/` inventory | Present; direct Store coupling remains in some features |
| SurrealDB primary decision | ADR-012 accepted; root `phoenix.toml` selects Surreal; Surreal repositories and schema exist | Primary target/configured engine; full serving-path parity is not verified |
| SQLite compatibility | `phoenix-storage` Store, SQL migrations, import code | Retain for transition/compat; not primary |
| Plugin lifecycle kernel | `PhoenixPlugin`, `PluginHost`, manifests, dependency order, grants, service/tool registration and rollback; `PluginSet` composition; optional validated category/subcategory metadata in linked, declarative and external-process manifest models; structured plugin taxonomy in plugin and operations APIs while preserving the operations endpoint's legacy flattened field; external discovery reports filesystem inspection failures; catalog parsing rejects duplicate/path-like IDs, enforces key/ID consistency and source presence, validates relative subdirectories, and hashing fails closed on unreadable trees and symbolic links; verified catalog mounting checks the pinned source tree and manifest before process launch; discovered process plugins start from their own package directory; external child processes use the shared process-tree containment utility; duplicate external plugin IDs are rejected; plugin stdout remains the JSON-RPC channel and stderr is now concurrently drained into capped debug diagnostics | Implemented as a kernel and used by selected CLI feature bundles; not universal composition. Manifest inventory unification, OS-level process sandboxing and current source verification remain outstanding. |
| Bot and subagent plugin contributions | Bot directory/mode registries, routed delegation-provider parameters, subagent lifecycle/budget/lineage primitives, host-injected extension catalog, `deep-research` preset API contribution, canonical role prompt contributions, and extension inventory endpoint | Partially wired in source. Preset discovery and role focus are runtime-consumed. Standalone `SubagentRuntime` calls its plugin-selected planner, executor, recovery policy and durable result collector; verifier contributions append to its active chain. These adapters have not been mounted in standard CLI composition, and the existing `AgentRunner` child execution path remains authoritative. CLI composition uses an isolated delegation-provider registry per plugin host; compatibility constructors retain the process-global registry. Latest source is uncompiled/unverified. |
| Subagent primary storage lifecycle | `phoenix-subagents::SurrealSubagentStorePlugin` initializes and registers a run store plus append-only event sink on the server's already-selected primary SurrealDB handle. Event sequence cursors and events use separate `phoenix_subagent_event_cursor` and `phoenix_subagent_event` tables; run-record serialization is unchanged. | Wired in source; the separate store is not yet the existing `AgentRunner` delegation persistence backend. Transactional append, concurrent sequence, replay, owner-scope and plugin-service regression tests are authored but unrun. Uncompiled/unverified. |
| Memory plugin lifecycle | `phoenix-memory::MemoryPlugin` preserves its record service, hybrid retriever, context assembler, consolidation and preference service IDs. `MemoryPlugin::builtin_plugins` composes the actual epistemic, multi-agent consensus, consequence simulation, claim grounding, integrity repair, summarization, health, backup/restore and retrieval benchmark implementations as dependency-managed plugins over the same repository. CLI server and standalone memory command composition mount the family; agent tools, API memory routes and specialist CLI operations resolve active services through the host-owned runtime registry, with explicit unavailable errors when an inventoried plugin is disabled or miswired. Legacy API routers with no linked-plugin inventory retain compatibility constructors. The explicit Surreal memory command publishes its concrete repository through a short-lived storage plugin. Standard memory CLI commands open a `SurrealMemoryStore` when SurrealDB is selected. | Plugin registrations, CLI shared-repository/disabled-plugin tests, and an API 503 regression test are present in source; not compiled or run. Thread summarization still uses SQLite-only transcript access; SurrealDB end-to-end use remains unverified. |
| Cognition plugin lifecycle | `phoenix.memory.cognition` is created over the already-open `SurrealRepositories.engine`, mounted by `PluginHost`, and resolved by the scheduled agent; the plugin activation switch is honored in Surreal mode and the SQLite compatibility path retains its existing config-based engine open. | Wired in source for Surreal; lifecycle test added but unrun. Uncompiled/unverified. |
| Swarm plugin/API lifecycle | `phoenix-swarm::SwarmPlugin` migrates the selected store, registers typed store/config services, and health-checks event-cursor readability. On SurrealDB, the server injects the selected primary database handle and uses prefixed tables. The native API contributes under `/api/plugins/phoenix.swarm/v1/swarms/...`, requires separate operator and identity secrets, and accepts validated operational settings via plugin activation config. Worker scopes, swarm binding, target-record validation, scoped task reassignment, loopback policy for standalone serving, terminal-lease protection, and event journaling are implemented in source. | Wired in source; event queries filter in storage before pagination with global sequence cursors and composite indexes. Auth, scope, route, migration and store-health cases are authored but unrun; uncompiled/unverified. Operator message inventory remains global because message rows lack source-swarm ownership; changing that requires an additive migration and producer update. |
| Swarm schema migration status | Both SQLite and SurrealDB record the current schema revision (8) after their idempotent DDL/index setup succeeds; SurrealDB stores the marker in its prefixed `schema_version:current` record, and the inspection catalog also records the additive event-scope index. The catalog is not yet the operational source of truth. | Reversible upgrade/downgrade procedures, transactionally applied multi-step migrations, and recovery behavior remain incomplete and must be resolved before claiming production-grade database migrations. |
| Plugin-owned API surfaces | `phoenix-api::Extras` accepts uniquely named router contributions with validated, non-overlapping static namespaces; the durable API and native Swarm API use this boundary. The Swarm contribution uses `/api/plugins/phoenix.swarm/v1/swarms/...`, resolves active store/config services, and requires separate operator and identity HMAC secrets. Plugin routers own auth and remain inside shared CORS/panic handling. | Source-wired, uncompiled and untested; route path conformance inside declared namespaces, collisions with core routes, and end-to-end coverage remain outstanding. |
| SQLite persisted enum validation | SQLite row decoders now recognize every declared lease, session, event, trust and proposal status and return a data-conversion error for unknown values instead of silently mapping them to a valid state. Regression test source covers known/unknown values and idempotent schema revision/index setup. | Source-authored, uncompiled and unrun; SurrealDB schema-level and cross-backend enum validation still needs parity. |
| Declarative plugin packages | JSON package registry and bounded tools | Implemented; broader contribution types are not present |
| External process plugins | manifest/catalog/hash pin/stdio host; pre-launch manifest validation, protocol negotiation, bounded JSON-RPC framing and tool count, response ID/version validation, fail-fast tool discovery, full-call deadline and child termination, transport-drop cleanup, capped stderr draining into debug logs, minimum `privileged` risk for unsandboxed process tools, and async-tool dispatch via blocking worker | Source updated; process-tree termination, risk-policy regression, current-tree tests and runtime behavior remain unverified. Manifest filesystem/network labels are not OS sandbox grants, and native OS-level isolation remains open |
| WASM plugin runtime | No verified host ABI/runtime found in this audit | Not implemented; do not claim support |
| Plugin contributions for all capability families | Existing crates and provider registries vary | Partial; inventory and staged adoption required |
| Database migrations/recovery | SQLite SQL history, Surreal schema/import/backup components | Components exist; unified checksummed reversible/recovery workflow needs verification |
| Frontend-to-backend-to-Surreal E2E | E2E and repository tests exist in tree | Not run for this audit; full real-path result unknown |
| Prior plugin kernel test status | `cargo test -p phoenix-plugins` on 2026-10-26, before the latest CLI/agent/subagent edits | Passed at that earlier revision: 61 tests, 0 failures; it is not evidence for the current working tree. |
| Prior plugin consumer compile status | `cargo check -p phoenix-tools -p phoenix-durable-plugin` on 2026-10-26, before the latest edits | Blocked at that earlier revision by compile errors in `phoenix-config` and `phoenix-storage/src/proactive.rs`; current consumers remain unverified. |
| Workspace format status | `cargo fmt --all -- --check` on 2026-10-26 | Reported formatting differences across numerous unrelated files; workspace-wide formatting was not applied. Current edits have not been formatted or compiled. |
| Build prerequisite repair | Root `Cargo.toml` lacked the workspace dependency referenced by `phoenix-agent`; added `phoenix-cognition = { path = "crates/compat/utilities/phoenix-cognition" }` so workspace manifests parse. |

Known limitations include legacy Store dependencies in Surreal mode, incomplete feature-wide plugin composition, duplicate/overlapping memory implementations, migration history differences between engines, compile blockers recorded above, and lack of a completed full Windows E2E/recovery run. The current implementation is a set of additive source slices for lifecycle composition, selected tool bundles, bot services/modes, delegation routing, and live preset/role contributions. It does not complete platform-wide pluginification or prove runtime compatibility until the current tree is built and exercised.

## 10. Completion gates

- Current architecture, plugin/module inventory and dependency map are source-backed and dated.
- Every existing feature and integration has a compatibility owner and remains reachable or has a documented, versioned migration.
- SurrealDB is the sole primary application database on the Surreal path; SQLite transition/compatibility work is explicit and never silently selected.
- Plugin contracts include configuration, category, dependencies, lifecycle, grants, health, errors, resource bounds and security boundary; each live contribution is integrated and tested.
- Migrations, backups, restore/recovery and data integrity are exercised against local SurrealDB and SQLite import fixtures.
- Frontend-to-Rust-to-Surreal E2E and Windows local run/debug procedures are verified.
- Final inventory reports feature-level status and known limitations without overstating completeness.
