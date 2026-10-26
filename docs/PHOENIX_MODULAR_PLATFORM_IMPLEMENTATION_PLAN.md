# Phoenix modular platform: architecture audit and implementation plan

**Status:** initial source audit complete; integration and implementation pending  
**Audit baseline:** `main` at `1e795cf` (`2026-10-26`) with pre-existing staged changes in the working tree  
**Purpose:** establish the reviewed baseline and safe delivery sequence before code changes.

## 1. Executive summary

Phoenix already has a substantial Rust-first agent runtime, a Next.js/TypeScript operator UI, a linked Rust plugin kernel, many domain crates, a SQLite compatibility store, and a large SurrealDB repository layer. It is not a greenfield plugin system. The main work is to make composition and contracts consistent across these existing parts, finish the primary-database cutover safely, and separate stable reusable capabilities from product-specific route and runtime wiring.

The clearest gap is runtime composition: `phoenix serve` has historically been constructed around `phoenix_storage::Store`; repository interfaces and Surreal adapters cover many domains, but direct Store calls and worker constructors remain. `docs/SURREALDB_RUNTIME_GAP_INVENTORY.md` records this divergence. The accepted ADR-012 says SurrealDB is primary and describes a staged port, so the served code, config defaults, migration behavior, and docs must be checked against one another before claiming a cutover. The frontend remains intentionally React/Next.js; `apps/frontend` is the operator product and `apps/web` is a smaller fallback console. The `apps/backend` tree documents that its Python files are source pins, not a live service.

The existing plugin kernel in `crates/phoenix-plugins` provides typed services, dependency ordering, permission grants, lifecycle status, rollback, declarative packages, and an external process protocol. The kernel is not yet the composition mechanism for all providers, stores, schedulers, memory, APIs, and UI contributions. Native linked plugins are trusted in-process code; untrusted extensions need the existing process protocol or a future capability-limited WASM ABI. Plugin declarations must never bypass Phoenix policy, storage ownership, approvals, or tool execution controls.

## 2. Current architecture and inventory

### Runtime and frontend

- Rust workspace (`Cargo.toml`, resolver 2, Rust 1.82) contains roughly 60 focused crates.
- `phoenix-core` owns cross-layer domain types and errors. `phoenix-config`, `phoenix-identity`, `phoenix-security`, `phoenix-secrets`, and `phoenix-trust` hold configuration and trust foundations.
- `phoenix-models` owns model descriptors, provider routing, retries, capability checks, and provider adapters. `phoenix-agent` owns the shared agent loop, context, tools, memory injection, approvals, and delegation. `phoenix-runtime` currently covers selected runtime operations; `phoenix-orchestrator`, `phoenix-scheduler`, `phoenix-automations`, and `phoenix-cron` own work and time-based execution.
- `phoenix-api` is a large Axum surface split by route family. It contains API state/composition and route modules; repository-aware paths coexist with legacy direct `Store` paths.
- `phoenix-cli` is the local composition root for serve, migration, auth, tools, automations, recovery, and operator commands.
- `apps/frontend` is Next.js 15, React 19, TypeScript, and Tailwind. Its catch-all API route proxies to Rust; `src/lib/phoenix/{rules,transform,sse}.ts` maps legacy UI contracts and event streams to runtime contracts. `apps/web` is a small built-in fallback UI. Keep both until usage and compatibility evidence supports a change.
- `apps/backend` is explicitly documented as non-running Alpha gateway source retained for route contract pins. It must not be treated as a second backend.

### Rust module and domain inventory

The crate names below are the current module inventory grouped by responsibility; this is a navigation map, not a claim that every crate is a plugin or production-complete.

| Category | Current crates / modules |
| --- | --- |
| Contracts and foundations | `phoenix-core`, `phoenix-contracts`, `phoenix-config`, `phoenix-identity`, `phoenix-trust`, `phoenix-security`, `phoenix-secrets`, `phoenix-observability`, `phoenix-events`, `phoenix-vitals`, `phoenix-arch-tests` |
| Runtime and harness | `phoenix-agent`, `phoenix-runtime`, `phoenix-harness`, `phoenix-pipeline`, `phoenix-checkpoint`, `phoenix-orchestrator`, `phoenix-supervisor`, `phoenix-evals`, `phoenix-learning`, `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-decisions`, `phoenix-epistemic`, `phoenix-brain`, `phoenix-cognition` (branch-only at audit time) |
| Models and tools | `phoenix-models`, `phoenix-tools`, `phoenix-plugins`, `phoenix-extensions`, `phoenix-hooks`, `phoenix-skills`, `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-execpolicy`, `phoenix-unified-exec`, `phoenix-sandbox`, `phoenix-environments`, `phoenix-python` |
| Persistence and data | `phoenix-storage` (SQLite compatibility and repository contracts), `phoenix-storage-surrealdb`, `phoenix-memory`, `phoenix-codegraph`, `phoenix-research`, `phoenix-turso-bench` |
| APIs and protocols | `phoenix-api`, `phoenix-gateway`, `phoenix-mcp`, `phoenix-a2a`, `phoenix-acp`, `phoenix-channels`, `phoenix-web` |
| Product capabilities | `phoenix-automations`, `phoenix-scheduler`, `phoenix-cron`, `phoenix-recipes`, `phoenix-documents`, `phoenix-office`, `phoenix-browser`, `phoenix-voice`, `phoenix-letta` |
| Executables | `phoenix-cli`; `apps/frontend`; `apps/web` fallback |

The API has dozens of route modules, including threads, sessions, projects, workforce, memory, learning, skills, evolution, workflows, cron, channels, auth, approvals, audit, usage, and operator diagnostics. The storage crates have per-domain repositories and numerous table modules. The SQLite compatibility store still aggregates a large set of methods. Migrations are currently split between sequential-looking SQLite SQL files (with duplicated numeric prefixes) and the SurrealDB schema setup; a single checksummed migration ledger and explicit per-engine upgrade contract need review.

### Persistence and API contracts

- SQLite remains in the workspace for compatibility, fixtures, benchmarks, and source migration; the user-requested architecture makes SurrealDB the primary application database.
- `phoenix-storage-surrealdb` owns the Surreal engine, schema definitions, repository adapters, and SQLite import path. `SurrealRepositories` composes adapters over a shared engine.
- Repository traits in `phoenix-storage` are the compatibility boundary. Some API/runtime paths still accept them; other paths call `Store` directly. AppState/AgentRunner/worker constructor requirements are key seams to remove from normal Surreal operation without deleting SQLite compatibility.
- Surreal schema uses domain tables, indexes, graph relations, owner scoping, full-text/vector indexes, and transaction-oriented repositories where required. Derived indexes and embeddings should be rebuildable. Surreal schema changes must be versioned migrations, not silent edits to `IF NOT EXISTS` definitions.
- Frontend API paths and payload transformations live in the relay and its route rules; the runtime API is the authoritative implementation. Document method/path/body/response/error/auth/SSE contracts and generate or validate a typed contract where practical.

## 3. Issues and risks identified in the baseline

1. **Composition gap:** repository implementations do not equal live runtime support. Direct `Store` use remains in API routes, agent/runtime constructors, scheduler/workers, recovery, and CLI setup.
2. **Conflicting status sources:** ADR-012, README, `serve.rs`, `phoenix.toml`, and the Surreal gap inventory need one verified, dated status. No Surreal cutover claim is accepted without a real served-path test and a SQLite sentinel.
3. **Large central modules:** `phoenix-api` and the SQLite `Store` combine composition with many domains. New features should be implemented behind domain services/repository interfaces and assembled centrally, rather than adding more cross-domain branches.
4. **Plugin coverage gap:** the kernel is real, but most model, storage, memory, scheduler, API, observability, and frontend capabilities are statically wired outside it. A plugin boundary needs stable typed contribution interfaces, config validation, lifecycle cleanup, health, versioning, and compatibility policy.
5. **Multiple extension concepts:** `phoenix-plugins`, `phoenix-extensions`, hooks, skills, MCP, declarative registry, and external process plugins serve related but distinct lifecycles. Define their relationships and avoid duplicating registries, permissions, or install states.
6. **Migration integrity:** SQLite migration filenames have colliding numeric prefixes. Surreal's idempotent schema application alone cannot update existing definitions. Migration state, checksums, backup-before-upgrade, preflight, resumability, and rollback/restore must be explicit.
7. **Worktree integration risk:** at audit time, four local branches are not ancestors of main: `codex/jcode-feature-adoption`, `feature/cognition-memory`, `feature/harness2-advanced`, and `feature/hermes-v0.22-parity`. The cognition, advanced-harness, and Hermes worktrees have uncommitted edits/untracked files beyond their branch tips. The JCode branch is a very large adoption candidate (527 files in its branch diff); do not treat it as a safe blind merge. Ten other worktrees also have dirty work (Agensh swarm, proactive-agent-advanced, parity/auth `.cargo`, goal-driven autopilot, graph engineering, Phoenix durable, proactive, plus the three branch worktrees just named); their tracked and untracked deltas are not in the branch commit. Several remaining worktrees point to commits already in main's history; their local dirty state still must be checked. The main worktree also contains staged changes, including deletions of Surreal swarm repository wiring and Surreal-aware paths. Those changes are part of the starting evidence and must be reconciled, not discarded.
8. **Security and operational claims:** native in-process plugins are trusted; local `trusted_local` process execution is not OS isolation; auth/ownership and resource scoping are incomplete across some families. Avoid turning on remote binds or describing a capability as sandboxed without evidence.
9. **Docs and inventory drift:** there are overlapping plans/parity documents and reference source trees. Mark authoritative documents, generated inventories, historical research, and test pins distinctly; do not remove reference material as cleanup.

## 4. Target architecture and plugin boundaries

Keep the current Rust and frontend technologies. Organize the runtime into contracts, capability modules, adapters, plugin contributions, and a composition root. Plugins are selectable and independently diagnosable units; not every crate needs to become a separately loadable plugin.

### Layer rules

1. `phoenix-core` / `phoenix-contracts`: stable domain IDs, DTOs, events, errors, versioned API and plugin interfaces; no HTTP, SurrealQL, provider SDK, or CLI dependencies.
2. Domain services: agent loop, memory, model routing, task orchestration, workflows, identity, skills, and tool governance. Depend on contracts and repository/service traits, never concrete engines.
3. Adapters: SurrealDB repositories, SQLite compatibility/import adapters, provider implementations, MCP/A2A/channel bridges, OS integrations, and UI relay mappings.
4. Plugin host: validates manifests and API versions, resolves dependency graph, applies explicit configuration and grants, activates deterministically, tracks health, and compensates/cleans up on partial failure. It exposes only narrow typed service/capability contracts.
5. Composition root (`phoenix-cli` or a dedicated composition crate): parse config, open one Surreal engine, run migrations, construct adapters and services, mount plugins, build API, start workers, and shut down in reverse order.
6. API and frontend: versioned JSON/SSE contracts, auth/ownership at the edge and repository scope, one relay map, runtime errors kept explicit, no silent success defaults.

### Plugin families and contribution interfaces

| Category | Example subcategories | Contribution boundary |
| --- | --- | --- |
| Model providers | OpenAI-compatible, Anthropic, Ollama, Gemini/local | `ModelProvider` with descriptors, streaming, usage, cancellation, retry/error classification |
| Tools and execution | filesystem, shell, browser, patch, office, MCP | typed tool specs/handlers through the policy-owned ToolRegistry; permissions, approvals, timeout and output limits remain host-controlled |
| Memory and knowledge | record types, embedders, retrieval strategies, graph enrichers | `MemoryService` / `MemoryRepository` and versioned retrieval contributions; SurrealDB is authoritative, derived embeddings/indexes are rebuildable |
| Persistence | SurrealDB primary, SQLite import/compatibility | domain repository traits; adapters cannot leak database-specific types into domain contracts |
| Orchestration | task planners, verifiers, subagent roles, swarm strategies | bounded planner/executor/verifier contracts; one shared run lifecycle, budgets, ownership and cancellation lineage |
| Events and observability | event sinks, metrics, tracing exporters, audit observers | append-only event contract and bounded/redacted observer APIs; durable facts are distinct from process-local stream events |
| Protocol and channel bridges | MCP, A2A, ACP, webhooks, chat channels | protocol adapters to internal contracts; external identity/egress is explicit |
| UI contributions | navigation, panels, settings schemas (future) | versioned metadata/schema and host-rendered UI; never arbitrary script execution in the operator origin |

Each manifest identifies ID, semantic version, host API range, category, capabilities, required/optional dependencies, config schema/version, requested permissions, resource limits, and lifecycle hooks. Define `validate -> plan -> prepare -> activate -> health -> quiesce -> deactivate`, with reverse-order cleanup and persisted install/config/grant state. Keep enablement and permission grants operator-owned. An optional plugin failure may be isolated only when its dependents and required services are not made falsely available; required plugin failure must stop startup with diagnostics.

## 5. Incremental implementation and integration stages

### Stage 0 — preserve and inventory

- Record baseline commit, staged/unstaged/untracked files, all worktree paths, branch tips, detached tips, and dirty changes in an integration manifest.
- Create a recoverable backup ref/snapshot and separate patch snapshots for existing staged and dirty changes before altering the index or merging.
- Identify main ancestors, unique commits, detached commits not reachable from main, and uncommitted worktree deltas. Do not delete/reference-clean worktrees.
- Review candidate branches by feature ownership and dependency. Merge with `--no-ff` into a temporary integration branch based on main; preserve every original branch/ref. JCode's 527-file integration, cognition, harness, and Hermes branches require focused conflict and behavior review. Capture dirty additions as commits on their source branches or as patch bundles before integration.
- Resolve conflicts by preserving API behavior, data, permissions, and active code paths. Do not accept deletions that remove an existing behavior or repository integration without a verified equivalent.

### Stage 1 — baseline map and acceptance ledger

- Keep this document as the plan and create/maintain an architecture map, plugin inventory, dependency map, feature status, route contract index, and known-limitations ledger.
- Build from a clean integration snapshot and record existing test/build failures before code refactors, so inherited failures are distinguishable.
- Define acceptance gates for each feature family and map routes, UI consumers, config, persistence, migrations, permissions, and tests.

### Stage 2 — contracts and modular seams

- Audit direct Store references and dependency graph. Introduce/finish backend-neutral repository traits for domains with concrete coupling; use adapters for both Surreal and SQLite compatibility.
- Extract API state composition, domain application services, and workers from the giant route/store modules without route or DTO changes.
- Establish common error, pagination, ownership, transaction, tracing, and cancellation contracts. Remove duplicate implementations only after call sites/tests prove equivalent behavior.
- Add plugin contribution traits incrementally, starting with existing proven extensions (models/tools/storage/observers), then memory, schedulers/orchestrators, protocol bridges, and declarative UI metadata. Keep legacy constructors/adapters during transition.

### Stage 3 — SurrealDB primary runtime

- One configured Surreal engine and connection pool per process; explicit embedded SurrealKV vs loopback server mode, namespace/database selection, credentials, TLS/endpoint validation, bounded retries, health/readiness, and shutdown.
- Complete repository parity and API/runtime injection by feature family. Replace hidden concrete Store dependencies with injected traits; SQLite remains migration/import and compatibility only until parity is measured.
- Use Surreal transactions for coupled changes (run/event, task lease/event, approval/run checkpoint, memory item/edge, identity/ownership); enforce stable record IDs, uniqueness, owner filters, indexes, retention, and FK/reference behavior in schema.
- Add ordered, versioned, checksummed migrations with preflight, backup, idempotency, lock/lease, progress, post-checks, and a documented restore-based rollback. Never edit an applied schema definition without a migration.
- SQLite-to-Surreal migration is read-only on source, deterministic/idempotent, checkpointable, relation-aware, validates counts/digests/ownership, and supports dry-run plus repeatable verification. Preserve export/backup before changing source data.

### Stage 4 — plugin lifecycle and catalog

- Unify the relationship between linked plugins, declarative packages, process plugins, skills, hooks, MCP tools, and extension crates. Do not unify distinct trust boundaries into one unsafe loader.
- Add config/schema validation, version constraints, capability negotiation, health/status diagnostics, dependency install plans, explicit grants, activation rollback, restart persistence, and local operator management.
- External plugin calls use a versioned bounded protocol with handshake, request IDs, deadlines, cancellation, output limits, crash supervision, executable/hash pinning, and explicit OS permissions. WASM is separate future work with fuel/memory/host-call limits and a security review; do not imply process plugins are sandboxed.

### Stage 5 — frontend/API compatibility

- Freeze existing route and payload behavior in contract tests/fixtures. Document auth and owner semantics, SSE framing/replay IDs, cancellation, error envelopes, and pagination.
- Preserve the existing frontend, relay transformations, and fallback console. Generate typed clients/schemas from the Rust contract where feasible and flag unmapped/unimplemented routes truthfully.
- E2E test browser -> Next relay -> Rust API -> SurrealDB -> streamed response/UI; verify bearer/session auth and user ownership across thread/run/memory/task/project data.

### Stage 6 — hardening and completion claims

- Add unit, contract, real SurrealKV integration, migration/recovery, security/permission, concurrency/failure-injection, frontend, and Windows smoke tests, gated by subsystem; avoid mock-only production path evidence.
- Verify graceful stop, process restart, in-flight reconciliation, backup/restore, stale migration, transaction rollback, duplicate delivery, concurrent claims, plugin failure cleanup, external process death, and diagnostics.
- Publish implementation status per feature, exact build/run/config/debug/extend instructions for Windows, test results with command and date, known limitations, backup/restore drill, and release gates.

## 6. Branch and worktree integration rules

- The integration target is the current `main` line. Do not force-push, delete branches/worktrees, reset feature branches, or overwrite dirty files.
- First snapshot all state; use a temporary integration branch and merge commits so provenance is visible and rollback is a ref move/revert, not history reconstruction.
- Four branches were unique to main at audit time: `codex/jcode-feature-adoption`, `feature/cognition-memory`, `feature/harness2-advanced`, and `feature/hermes-v0.22-parity`. Their feature commits and any dirty worktree changes both require review. The JCode branch contains an expansive parallel swarm/memory/plugin implementation and should be split/reconciled against Phoenix's existing APIs rather than blindly accepted.
- Ten other dirty worktrees were found, including Agensh swarm changes, proactive agent work, an untracked `.cargo` addition in parity/auth, goal-driven autopilot, graph engineering, Phoenix durable crate sets, and additional phase/surface work. The prior merge-work and prime-integration worktrees are clean. A full path-by-path manifest and preservation snapshot is required before integration.
- For other worktrees whose commit is already reachable from main, inspect dirty tracked/untracked changes separately. Do not report them merged merely because the branch tip is an ancestor.
- Integrate logical groups in dependency order; after each group run relevant checks and update the manifest. If a branch cannot be safely integrated without deleting behavior, preserve it intact and record a specific blocker rather than losing it.

## 7. Verification strategy

Testing is explicitly required for this task. Run checks in layers and report exact results; do not equate compilation with feature completion.

1. **Static baseline:** `cargo fmt --check`, workspace metadata/dependency inspection, frontend typecheck/lint, and repository architecture gates.
2. **Crate unit tests:** changed domain/service/adapters, including permission denial, lifecycle cleanup, error mapping, and boundary tests.
3. **Repository integration:** SQLite compatibility and real embedded SurrealKV tests for CRUD, owner isolation, transactions, graph relations, indexes/search, migrations, and empty-SQLite sentinel behavior.
4. **API contract integration:** Axum route tests for method/path/body/response/auth/error/pagination/SSE and per-owner isolation.
5. **Migration/recovery:** old SQLite fixtures, dry-run/import/resume/repeat, row/relation counts and canonical digests, backup/restore, failed transaction and restart recovery.
6. **Frontend:** TypeScript checks and unit/contract tests for relay rules/transforms/SSE; browser E2E for thread create/stream/cancel/history, memory, tasks/workforce, auth, and error display against a real runtime/database.
7. **Windows operator smoke:** clean build, configure from example, embedded/local database launch, health/readiness, auth, plugin inspection, API/UI call, shutdown/restart, logs, backup/restore, and documented debug procedures.

Run narrow checks after each stage, then workspace gates. Where execution is blocked by environment, report the exact command and cause and leave the item unverified.

## 8. Initial completion criteria

- All worktree/branch commits and dirty work are inventoried and preserved; relevant work is merged with traceable commits or explicitly isolated with reasons.
- Existing user-facing features, integrations, stored data, API routes, and frontend behavior remain available through verified implementations.
- SurrealDB is the real selected primary runtime, and critical persistence/runtime domains do not silently fall back to SQLite.
- Every live plugin category has stable contracts, settings/grants, lifecycle/error behavior, tests, and docs; unsupported loading modes remain explicitly unavailable.
- Architecture, module/plugin inventory, dependency map, migration/recovery procedure, implementation status, known limitations, and exact Windows instructions are current.
- No completion claim is made for an untested or unwired subsystem.

## 9. Open evidence to resolve during execution

- Confirm the actual `database.engine` default and reachable `phoenix serve` branch at the integration commit; reconcile with ADR-012 and README.
- Determine whether branch-only cognition and JCode modules duplicate existing epistemic/memory/workforce functionality or provide distinct, tested behavior before adoption.
- Inventory every dirty worktree, including untracked files in detached worktrees, before declaring all work integrated.
- Confirm SurrealDB 3.3.4 behavior, license notices, backup/export format, multi-process locking, and Windows build/run requirements against the pinned code and local runtime.
- Establish exactly which SQLite files/tables and reference trees are production data versus fixtures/research before any data movement or cleanup.
