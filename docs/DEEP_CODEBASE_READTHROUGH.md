# Phoenix codebase read-through

Date: 2026-10-27

This document records a source-level architecture review of the Phoenix workspace. It is a navigation and risk map for subsequent work, not a claim that every source line has been individually audited or that the system has been verified by running it. No implementation files were changed and no build or tests were run for this read-through.

## Scope inspected

- Root Cargo workspace, README, configuration and database selection path.
- Rust crate and source-file inventory, workspace membership, and the largest/highest-coupling modules.
- Server construction, API router/authentication/owner scoping, tool and plugin composition, agent runner, model router, execution/sandbox boundary, storage repositories, SurrealDB schema and SQLite-to-SurrealDB migration.
- Frontend app instructions, Next.js API relay, relay contract rules, and chat stream consumer.
- Active Phoenix memory crate and the separate `crates/plugins/memory/phoenix-memory/advanced-source` package, including its manifest, crate root, plan, SurrealDB adapter and plugin registry.
- Migration registration and selected plugin registry/host code paths.

Inventory at review time: 73 crate directories, 74 Cargo manifests including the workspace manifest, 64 workspace-member entries, and 1,253 Rust source files under `crates/`. `crates/plugins/proactive/phoenix-proactive` is the one crate directory not listed as a workspace member. The nested memory source adds 252 Rust files that are not part of the active `phoenix-memory` crate's `src/` tree.

## Architecture map

```text
apps/frontend (Next.js / React / TypeScript)
  browser -> same-origin /api relay -> Rust Axum API
                                      |
                                      +-> AgentRunner -> ModelRouter -> provider adapters
                                      |               -> ToolRegistry -> tools / MCP / exec
                                      |               -> plugin-hosted memory and services
                                      +-> repository traits
                                             |                 |
                                  SQLite Store          SurrealRepositories
                                  (rusqlite)             (SurrealDB 3.3.4)
```

The frontend does not connect to storage. `apps/frontend/src/app/api/[...path]/route.ts` forwards requests through `src/lib/phoenix/proxy.ts`, which applies path and payload translation rules and translates the run stream. The Rust API is assembled by `phoenix-cli::serve`; `phoenix-api` owns the Axum route composition and request state.

The Rust workspace is a feature-rich multi-crate application rather than a small plugin kernel. Its main clusters are:

- **Runtime and API:** `phoenix-cli`, `phoenix-runtime`, `phoenix-api`, `phoenix-supervisor`, `phoenix-config`.
- **Agent and orchestration:** `phoenix-agent`, `phoenix-orchestrator`, `phoenix-subagents`, `phoenix-swarm`, `phoenix-scheduler`, `phoenix-automations`, `phoenix-durable-*`.
- **Capabilities:** `phoenix-tools`, `phoenix-mcp`, `phoenix-browser`, `phoenix-code-mode`, `phoenix-skills`, `phoenix-hooks`, `phoenix-channels`, `phoenix-a2a`, `phoenix-acp`, `phoenix-python`, `phoenix-office`, `phoenix-voice`, `phoenix-documents`.
- **Models and policy:** `phoenix-models`, `phoenix-trust`, `phoenix-security`, `phoenix-execpolicy`, `phoenix-sandbox`, `phoenix-unified-exec`.
- **Memory and knowledge:** `phoenix-memory`, `phoenix-cognition`, `phoenix-letta`, `phoenix-graphrag`, `phoenix-codegraph`, `phoenix-learning`, `phoenix-evolution`.
- **Persistence and observability:** `phoenix-storage`, `phoenix-storage-surrealdb`, `phoenix-events`, `phoenix-observability`, `phoenix-vitals`, `phoenix-checkpoint`.

The persistence interface is intentionally backend-neutral in many domains: `phoenix-storage` defines repository contracts and SQLite implementations; `phoenix-storage-surrealdb` adapts a shared SurrealDB engine to a growing subset of those contracts. The server composes whichever repositories it has and injects them into the agent and API.

## Plugin and extension model

There are four related mechanisms, which should not be confused:

1. **Linked Rust lifecycle plugins** implement `PhoenixPlugin`. `PluginHost` validates manifests, dependencies, grants and settings before activation, orders dependencies, tracks health/status, and rolls registrations back on failure. `PluginContext` controls typed service access and tool registration. This is the strongest lifecycle boundary in the current system.
2. **Declarative packages** use `phoenix-plugin.json` and can contribute bounded HTTP or allowlisted-command tools. The registry installs, enables and disables packages; activation happens at Phoenix startup.
3. **External process plugins** run over line-delimited JSON-RPC on stdio. The host validates frames and bounds calls/output. Their tools receive a privileged risk floor. The process tree is terminable, but process separation is not an OS security sandbox; the child otherwise has the Phoenix account's filesystem and network rights. Catalog SHA-256 verification is available as an explicit verification path, not imposed by ordinary manifest discovery.
4. **Feature crates and service adapters** are often registered as plugins, but their actual implementation remains a normal compiled Rust crate. The plugin registry does not mean every subsystem is independently installable or unloadable.

The plugin kernel has dependencies, settings, grants, service/tool contribution, health and shutdown. Categories are inventory metadata. Runtime construction is still centrally wired in `phoenix-cli/src/serve.rs` and `setup.rs`; not every API route, provider, scheduler, storage adapter, or feature is contributed through a uniform plugin contract. Plugin package loading also has a noteworthy error path: `setup::load_registry_packages` returns an empty list if registry enumeration fails, so a corrupt/unreadable package registry can look like no packages were installed.

## Database and migration findings

SurrealDB is selected as the primary database when `[database].engine = "surreal"`, and the Surreal adapter covers substantial core data including conversations, runs, tasks/goals, memory, approvals, identity, usage, audit and automation. The implementation uses local SurrealKV or remote WebSocket endpoints, a shared engine handle, schema-defined tables/indexes, typed record IDs, owner-bound repository adapters, full-text/vector retrieval and graph structures.

The current server is not SurrealDB-only. `phoenix-cli/src/serve.rs` constructs `phoenix_storage::Store` before branching on the configured engine. That opens/migrates SQLite even for SurrealDB mode, and the router, agent, workers and feature code still retain concrete `Store` dependencies or direct SQLite paths. The SurrealDB crate's own module documentation identifies unported routes and compatibility dependencies. This is an explicit staged state, not a completed single-database cutover.

SQLite schema migrations are embedded and recorded by stable migration name; the runner intentionally uses a monotonic recorded version rather than treating numeric filename prefixes as identity. Several SQL files share old numeric prefixes because late-discovered migrations were appended under new stable identities. The SQLite-to-SurrealDB copier opens the source read-only, maps known tables, archives otherwise-unmapped rows in `legacy_row`, and reports mapped/archive/skipped counts. That is protective against data loss but archived rows are not usable through domain APIs.

Surreal schema application is currently idempotent and startup-driven. Existing definitions use `IF NOT EXISTS`; the schema comments correctly explain that changed definitions need explicit migrations. `SCHEMA_REVISION` is included in backup manifests and checked by backup verification, but the inspected engine marker records only `surrealdb`, and the revision is not used by the database open path to select/apply migrations. Only a narrow special-case migration for the old `memory_fact` schema was found. A general versioned SurrealDB migration ledger and reversible migration framework remain an important gap.

## Memory findings

The active `crates/plugins/memory/phoenix-memory/src` implementation contains 24 `MemoryType` values in a shared record model, policies for retention/provenance/sensitivity/consent, context assembly, hybrid retrieval, consolidation, decay, preferences, epistemic beliefs/experiences, failure recovery, grounding, consequence simulation, health, backup and benchmark support. It exposes several capabilities through the plugin host while keeping one service and record store. SurrealDB memory repositories add full-text/vector/graph-oriented storage and search.

Memory is broader than that crate: `phoenix-cognition` adds a separate set of cognition algorithms and tables on the same SurrealDB engine (bi-temporal graph, HippoRAG-style retrieval, memory-stream scoring, forgetting schedules, reflection, bandit selection, affect, prospective cues, blackboard, profiles, working buffers and handoff); `phoenix-letta` adds editable memory blocks, MemFS/history and its own dreaming/subagent concepts; `phoenix-graphrag` adds document/entity/chunk graph ingestion and retrieval. These are potentially complementary layers, but their concepts overlap (retrieval, graph, consolidation/dreaming, profiles and shared memory). Their storage sharing does not make their schemas or lifecycle rules one canonical memory API. Before changing memory, trace which layer captures, reads, mutates, owns, and exposes each record class; avoid treating the 24-value enum as the complete inventory.

The default `HashingEmbedder` is a local hashed word/character-feature representation. Its own documentation says it captures lexical overlap and paraphrases poorly; it is not equivalent to a semantic language embedding. A configured embedding provider is needed for high-quality semantic similarity. Provider-construction errors warn and fall back to the local hashing implementation.

`crates/plugins/memory/phoenix-memory/advanced-source` is a separate, non-workspace crate named `phoenix-memory-system`, not a module of the active Phoenix memory crate. Its plan explicitly describes a new standalone framework and says existing crates are references rather than rewritten implementations. It has 252 Rust files and a broad one-folder-per-memory-kind layout, but it is not referenced by the active workspace. Its manifest uses SurrealDB 2 with the RocksDB feature, while Phoenix's active adapter uses SurrealDB 3.3.4 with SurrealKV. The inspected adapter uses `Handle::current().block_on` in synchronous constructors, does not check per-statement query errors when applying its schema, and maps unrecognized tier/kind/state values to defaults. Treat this tree as unintegrated prototype/reference code, not as Phoenix's live memory implementation or a ready drop-in.

## Execution, safety and security boundaries

- Tool calls travel through a typed registry with schema/risk metadata, permission decisions, approval states, hooks, bounded output and run/usage accounting. Shell execution has a distinct exec policy, process manager and sandbox wrapper.
- `phoenix-sandbox` selects a real platform backend and is designed to fail closed when `os_enforced` cannot be satisfied. Linux requires Bubblewrap. macOS uses seatbelt. Windows uses a restricted-token/helper model, but its own capability report states that network traffic is not filtered; deny-read is refused on the unelevated backend. Therefore the policy fields are not equally enforceable across platforms.
- The plugin host separately documents that external plugin processes are not sandboxed. They are treated as privileged tools and still run with the host OS account's rights outside the tool RPC boundary.
- Server bind is restricted to loopback pending a threat-reviewed remote deployment profile. The API contains authentication, sessions/PATs, RBAC and ownership code, but the README contains contradictory claims about whether HTTP auth and owner isolation are implemented. Security claims in the README need a single verified statement.
- Some agent helpers intentionally degrade optional context reads to empty values (for example, a failed project-instruction read). This keeps a turn available but can hide a storage failure from operators unless the caller logs or exposes it.

## Frontend and API contract

The Next.js app is a real operator UI, not a static mock. Its server-side relay owns the runtime URL and optional bearer token; route rules translate API contract differences; the chat stream reducer handles SSE frames, replay gaps, reconnects, tool/task/todo events and explicit failures. Frontend local history uses IndexedDB and has substantial guardrails against partial pages or transient errors being mistaken for empty server state.

The frontend is extensive (the `src/` inventory is 504 files at the time of review) and includes its own `AGENTS.md` constraints. The package is still named `alpha-frontend`, and much of the UI retains Alpha naming/contracts behind the bridge. This is an integration/branding fact, not proof of a broken runtime. The API contract surface is large: `phoenix-api/src/lib.rs` is a 314 KB central router/state module plus route modules. Route-to-UI mapping tests and `scripts/phoenix-coverage.mjs` exist, but no frontend or E2E checks were run during this read-through.

## Highest-priority architecture issues to resolve before refactoring

1. **Close the dual-database seam before claiming SurrealDB-only operation.** Inventory each API route, worker, CLI command and recovery path that still calls `Store` directly; move it behind a repository and test restart/recovery/backup/restore on SurrealDB before removing the SQLite facade.
2. **Choose the status of `advanced-source` and reconcile the live memory layers.** Either treat it as reference-only and label/exclude it clearly, or plan a deliberate port into the active memory crate using the current SurrealDB version and Phoenix repository/plugin contracts. Map `phoenix-memory`, `phoenix-cognition`, `phoenix-letta` and `phoenix-graphrag` before consolidating overlapping APIs. Do not wire competing record stores or lifecycle paths.
3. **Create versioned SurrealDB schema migrations.** Track applied revisions, validate the engine/schema marker on startup, and define backup/recovery steps for any destructive or shape-changing migration.
4. **Make plugin trust explicit.** Separate inventory permissions from OS enforcement, state whether a plugin requires hash verification, and sandbox or clearly trust external process plugins. Keep plugin tool policy and plugin process OS access as distinct controls.
5. **Document platform sandbox limits and API security consistently.** Align README/configuration docs with source behavior, especially Windows network/read restrictions, optional API-token behavior, identity mode and loopback-only serving.
6. **Reduce central wiring and oversized modules safely.** `phoenix-agent/src/lib.rs` is ~624 KB, `phoenix-tools/src/lib.rs` ~439 KB, `phoenix-storage/src/store.rs` ~347 KB, and `phoenix-api/src/lib.rs` ~314 KB. These are significant review/debugging bottlenecks. Extract behind stable interfaces only after current behavior and tests are mapped.
7. **Decide whether `phoenix-proactive` is live or archived.** It has a Cargo manifest but is not a workspace member and no runtime dependency was found; related proactive APIs/storage exist elsewhere, so clarify whether it is intended implementation, duplicate, or reference.

## Verification status

This pass was read-only apart from adding this review document. It did not run `cargo check`, `cargo test`, frontend typechecking, Playwright, SurrealDB, or end-to-end flows. No implementation is certified complete by this document. The evidence here is source inspection and inventory only.

For the next code-reading pass, continue by tracing each route/worker's repository selection and each plugin contribution from manifest/config through activation, tool exposure, policy, persistence, shutdown and recovery. The most valuable automated verification after that map is built is repository conformance across SQLite/SurrealDB, Surreal migration/restart recovery, tool-policy/sandbox integration, and frontend-to-Rust streaming/API workflows.
