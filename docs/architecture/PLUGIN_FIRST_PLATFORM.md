# Phoenix plugin-first platform architecture

**Status:** target architecture and migration plan  
**Date:** 2026-10-27
**Primary database:** SurrealDB, per accepted ADR-012  
**Implementation status:** partial; this document distinguishes current code from proposed contributions.

## 1. Purpose

Phoenix already contains a Rust plugin host, declarative plugin packages, external process plugins, tool/provider registries, feature crates, and many repository interfaces. The objective is to make these parts one coherent extension architecture that can describe and compose the major systems without replacing existing behavior or pretending every source directory is already a live plugin.

This is a platform plan, not a claim that every listed contribution is implemented. Each item in the inventory below is marked **existing**, **partial**, or **target**. Only runtime-wired and tested contributions may be promoted to implemented status.

## 2. Design rules

1. **Pluginize capability boundaries, not every function.** A plugin owns a cohesive capability with a public contract, config, dependencies, lifecycle, health, and tests. Pure domain types and small helpers remain reusable modules.
2. **One authority per durable fact.** SurrealDB is the primary application database. Memory types, bot profiles, subagent runs, tasks, swarms, plugin state, and execution history are domains in that database, not separate databases per plugin. Files remain files only when the data is inherently an asset or workspace artifact.
3. **Share implementations.** Memory strategies share `MemoryRepository`, `MemoryService`, a record vocabulary, and SurrealDB adapters. Plugin selection composes behavior; it does not clone persistence code.
4. **No silent replacement.** Unknown, unavailable, incompatible, or explicitly selected but unavailable plugins return a diagnostic. Optional failure is visible, dependent capabilities become unavailable, and required plugin failure stops startup.
5. **Security belongs to the host.** Plugin metadata cannot grant itself permissions. Tool policy, approvals, resource ownership, egress checks, budgets, cancellation, redaction, and execution limits remain host-enforced.
6. **Trust runtimes stay distinct.** Linked Rust is trusted in-process. Declarative packages are host-interpreted. Process plugins use a bounded protocol. MCP and protocol bridges keep their own identity and network boundaries. No arbitrary native dynamic loading is implied.
7. **Compatibility comes first.** Existing API paths, tool names, serialized data, frontend behavior, and config keep working through adapters during migration.

## 3. Current architecture and evidence

| Area | Current source-backed state | Status |
|---|---|---|
| Plugin kernel | `crates/kernel/phoenix-plugins`: `PhoenixPlugin`, versioned manifests, dependency order, grants, typed services/tools, activation rollback, shutdown status, and per-plugin category/dependency/requested-vs-granted permission/failure metadata | Existing kernel; not yet the universal composition root |
| Plugin taxonomy | Optional category/subcategory metadata is additive for linked, declarative, and external-process manifest models; category is propagated from declarative package manifests, and all three validate the same lowercase `snake_case` labels. Runtime `PluginStatus` currently represents linked plugins; `GET /api/plugins` exposes the structured category and `/api/ops/integration-health` preserves its legacy flattened category while adding `category_detail`. | Source and API regression coverage updated; uncompiled/unrun |
| External plugin process diagnostics and permissions | Process stderr is drained concurrently and emitted to debug tracing in bounded 4 KiB chunks so a verbose child cannot block on its pipe. External tool specs carry the owning plugin as `ToolSource::Plugin`, use the same 60-second host call deadline and 64 KiB output bound as execution, and carry a host-enforced `privileged` risk because the process runtime has no OS sandbox. Calls require approval under the default auto-risk ceiling; operators can explicitly widen that ceiling. | Provenance/limit and host-policy regression source added but uncompiled/unrun; OS-level filesystem/network isolation and a configured permission-grant workflow remain open |
| Plugin API route contributions | `phoenix-api::Extras::register_plugin_routes` provides one named, preconfigured Axum router contribution per plugin identity, with a declared static namespace under `/api/plugins/`. IDs use the same lowercase dotted grammar and 128-byte limit as plugin manifests. Namespace format is validated, `/api/durable` and descendants are reserved, and overlapping plugin namespaces are rejected. Requiring the plugin prefix prevents contributions from claiming core `/api/...` paths. The existing durable API and native Swarm API use this boundary. Contributions are composed after core API auth middleware so an extension owns its authentication and authorization contract; they remain inside shared CORS and panic handling. | Source-wired for durable and Swarm APIs; tests cover ID/namespace validation and overlap refusal but are unrun. Plugins must keep their route paths inside the declared namespace and enforce their own authentication/authorization; route-path conformance inside each contributed router is not introspected. |
| Declarative packages | JSON manifest registry; bounded HTTP/allowlisted-command tool contributions; optional inventory taxonomy | Existing; tool-only contribution contract |
| External plugins | `plugin.toml` discovery, catalog pins, stdio process host; optional inventory taxonomy and manifest dependencies | Source validates manifest IDs and dependencies with the shared plugin identity grammar before launch, requires a matching protocol handshake, bounds JSON-RPC frames and tool count, checks response ID/version, validates all advertised tools without dropping malformed declarations, enforces call deadlines with child termination, cleans up on transport drop, and dispatches synchronous IPC through `spawn_blocking`. Optional `dependencies = ["plugin.id"]` is backward compatible and controls external-process mount order. The host topologically orders manifests, distinguishes missing prerequisites from a prerequisite that failed startup, identifies actual cycle members separately from plugins blocked by that cycle, blocks only affected plugins, and retains independent plugins; discovery failures with an identifiable directory ID enter the same failure inventory so dependents receive the original parse/read error. A plugin that fails process startup is likewise retained as failed and prevents dependents from launching, with the original startup diagnostic propagated. Duplicate IDs in one discovery set refuse every candidate for that ID before launch and publish a failed inventory entry; duplicates against an already-active ID do not disturb the active instance. Cycle analysis is iterative and avoids recursion on large plugin inventories. Dependencies resolve only within this external-process host and do not yet express cross-runtime linked-plugin dependencies. The host reuses `phoenix-unified-exec::process::ProcessTree`: Unix children start in a process group, and Windows children are assigned to a kill-on-close job; failed containment refuses startup. Shutdown terminates the process tree and then reaps the direct child. Discovery reports non-NotFound root/entry/manifest I/O errors; optional absent roots remain empty. CLI startup mounts each discovered manifest with its own directory as the process working directory, so relative commands/assets resolve with the plugin package. Catalog parsing rejects duplicate IDs and path-like IDs, map keys must match entry IDs, pin validation requires a source, and declared subdirectories must remain inside the source tree. Catalog hashing fails on unreadable trees and refuses root or nested symlinks. `Catalog::verify_installed` checks the source-tree pin and manifest; `ExternalPluginHost::mount_verified` runs that check before process launch and uses the plugin directory as its working directory. Existing direct manifest mounting remains available. `phoenix plugins verify <id>` exposes explicit catalog verification. Regression coverage includes ID grammar, dependency ordering, discovery-failure propagation, missing/transitive dependency handling, runtime startup-failure propagation, single- and multi-cycle classification, blocked dependents, duplicate-set rejection and independent activation alongside process-tree shutdown, matching pins, modified trees, subdirectories, refusal before launch and duplicate mount refusal; source remains uncompiled and unrun, so runtime behavior is unverified. |
| Tool categories | Large policy-controlled registry in `phoenix-tools`; built-in filesystem plugin plus workforce messaging/inbox, skills, Kanban and automation bundles using existing tool implementations | Selected bundles now enter through `ToolBundlePlugin`; default availability is preserved and explicit plugin disables are respected. More bundles still need lifecycle migration. Source tests added but unrun. |
| Runtime service plugins | `phoenix.memory.core` preserves the existing record, hybrid retrieval, context, consolidation and preference service names. `MemoryPlugin::builtin_plugins` adds lifecycle-managed epistemic, consensus, consequence, grounding, repair, summarization, health, backup/recovery and benchmark plugins, each with a hard dependency on core and a named memory subcategory. `phoenix-cli` composes them over the same repository and injects active specialist services into `ToolRegistry`; agent tools, API memory routes and standalone `phoenix memory` commands resolve those host services. API routers with no plugin inventory keep the direct-construction compatibility path, while an inventoried inactive/miswired plugin produces HTTP 503 and tool calls expose its unavailable reason instead of silently constructing a second service. API requests rebind host service prototypes to the request owner's scoped memory repository through `MemoryServiceBinding`. The `memory surreal` command also exposes its concrete Surreal repository through a short-lived storage plugin. | Source-wired in core, tools, API and standalone CLI with lifecycle, shared-repository, disabled-plugin unit, and API 503 regression tests added; none are compiled or run. Some unrelated CLI memory operations such as thread summarization still depend on SQLite-only transcript APIs and report that limitation rather than falling back |
| Bot profile repository | Server exposes the selected `BotRepository` through `phoenix.bots.directory`; agent delegation, scheduled work and goal autopilot consume the host-resolved repository handle | Wired in source; latest changes not verified |
| Bot preset assignment | Rust API `GET/PUT /api/bots/{bot_id}/subagent-preset` reads and writes `metadata.subagent_preset`, preserves unrelated profile metadata, and validates non-null IDs against active `SubagentExtensionKind::Preset` contributions. The runtime still performs authoritative validation before child execution. Legacy API compositions without a plugin inventory retain the existing static preset compatibility catalog. The existing bot editor reads the server catalog and selection and writes through this endpoint. | Backend route, shared-HTTP client, editor control, and regression test source are wired; compilation, route coverage, and frontend-to-runtime behavior remain unverified. |
| Agent middleware plugins | `phoenix.agent.middleware.registry` is a host-owned runtime service. Input sanitization, system-message coalescing, loop detection, token budget and subagent concurrency are individual `agent` category plugins with validated settings and deterministic order. `AgentRunner` builds a new stack from active factories; an RAII run guard invokes cleanup hooks on normal return, errors and cancellation. These plugins default disabled because the legacy runner did not install middleware by default. | Wired to standard CLI composition and `AgentRunner` in source; lifecycle, ordering, run cleanup and isolation tests are authored but unrun |
| Expert routing catalog | `phoenix.experts.panel` exposes the existing expert routing behavior through one host-managed `ExpertPanelService`; API add, remove, list and route calls resolve the same installation-level `ExpertRepository`. SurrealDB is used by server composition and SQLite is retained by compatibility CLI composition. Defaults seed the catalog once using an initialization marker, so operator changes and an intentionally empty catalog survive restarts. | SQLite migration `0068_expert_catalog` and idempotent Surreal schema are source-wired; Surreal round-trip and catalog lifecycle regression tests are authored but unrun |
| Composition, configuration and health | `PluginSet` validates a named composition; `SharedServicePlugin<T>` exposes existing service instances; plugin-owned settings validate before activation; active plugins expose diagnostic health checks through the host | Implemented in kernel; adoption by each subsystem remains partial |
| Audit recorder plugin | `phoenix.observability.audit` publishes the process audit recorder as `phoenix.audit.recorder`; `AgentRunner` resolves it from the runtime services and retains direct Store construction only for standalone compatibility callers. `phoenix serve` constructs the recorder over the selected `AuditReadRepository`, so SurrealDB server runs no longer append agent audit events to the compatibility SQLite facade. The default tooling composition installs the same plugin over SQLite when no repository-specific instance is supplied. The recorder is required and explicit disable is a startup configuration error. Audit persistence remains best-effort so it cannot interrupt an agent action, but failures now emit a structured warning without prompt or tool payload content. | Source-wired in host setup, server composition and runner resolution; backend selection regression source is authored but not compiled or run. Existing audit API contracts are unchanged. |
| Agent/subagents | `phoenix-agent`, `phoenix-orchestrator`, bot repositories, persisted child runs, delegation config, named presets and runtime controls | Existing functionality; preset, role, provider and extension catalogs have plugin contributions, but the child execution path is not yet fully composed from plugin lifecycle contributions |
| Subagent domain crate | `phoenix-subagents` exports shared budgets, lifecycle states, errors, lineage tracking and a typed extension registry; CLI composition injects the separate `phoenix-agent::SubagentExtensionRegistry` into `AgentRunner`; the `deep-research` preset is registered through the host and the preset API consumes active definitions. The delegation-provider registry is per plugin host. The Surreal storage plugin uses the shared primary handle for `phoenix_subagent_run`, an append-only `phoenix_subagent_event` journal and a separate per-run cursor table. Runtime and strategy fan-out execute concurrently, preserve request order, isolate per-child refusals and remain bounded by the platform semaphore (the batch strategy adds its own bound). Run admission obtains capacity before durable creation; a lifecycle gate and closed semaphore make shutdown reject queued starts without orphan records. | The Surreal store plugin is mounted by `phoenix serve`, but `SubagentRuntimePlugin` and an `AgentRunner` executor adapter are not mounted in standard CLI composition. Planner and recovery plugin adapters are consumed by the standalone runtime; strategy contributions enter its strategy registry; verifier contributions append to its active chain. Existing child execution and durable `RunRepository` history remain in `phoenix-agent`; preset catalog and provider/extension registries are still separate extension mechanisms. Regression coverage is authored but uncompiled/unverified. A runtime migration must link rather than duplicate existing run and transcript history. |
| Swarm plugin adapter | `phoenix-swarm::SwarmPlugin` owns the existing `SwarmStore` lifecycle; on the Surreal server path it receives the already-selected primary database handle and registers typed store and validated runtime-config services. Plugin settings can tune worker capacity, concurrency, task limits, TTLs, payload bounds, replay batches and operator activation without selecting a second database. Shared tables use the `phoenix_swarm_` prefix; legacy standalone constructors keep their existing names. The standard server resolves the active services and mounts the native router under `/api/plugins/phoenix.swarm/v1/swarms/...`, avoiding workforce route collisions. Mounting requires both Swarm secrets from the environment. Event replay filters by swarm before pagination while preserving global cursors; both durable stores have composite swarm/sequence indexes. | Source-wired for Surreal server composition; the API contribution remains unmounted with an explicit warning when secrets are absent. Operational TOML example is in the implementation plan. Operations also consume the existing owner-scoped `phoenix-storage::SwarmRepository`. Auth and storage regression cases are authored but unrun; uncompiled/unverified. Message inventory remains operator-global because current message records lack source-swarm ownership. |
| Swarm schema revision tracking | SQLite and SurrealDB share `CURRENT_SCHEMA_VERSION` and record revision 8 after successful idempotent setup. Both refuse to migrate a database marked with a newer revision; the shared-database Surreal marker uses the `phoenix_swarm_` prefix. | Guard source and SQLite regression case are authored but unverified; the schema catalog is not yet the operational migration runner and reversible migrations remain incomplete. |
| Bot lifecycle and role | `BotState` lifecycle; `SpecialistRole` canonical persisted vocabulary with lifecycle-managed role focus contributions; bot model/config/routines and profile persistence | Existing domain plus role plugin adapters; lifecycle/role are not session permission modes |
| Session permission modes | `phoenix-trust::SessionMode`: default, acceptEdits, plan, auto, dontAsk, bypassPermissions | Existing safety policy; widening modes require explicit opt-in and deny still wins |
| Memory | `phoenix-memory::MemoryType` has 24 variants; `MemoryService`, retrieval, consolidation, grounding, policy, health and backup | Existing unified service |
| Cognitive memory | Storage/API vocabulary includes episodic, semantic, procedural, working and prospective tiers | Existing typed records/API, exact coverage varies by repository |
| Cognition plugin | `phoenix.memory.cognition` wraps the existing `CognitionService`; on the Surreal server path it is constructed from `SurrealRepositories.engine`. Other local execution paths construct it once from configuration and pass it through the same linked plugin host. `AgentRunner` resolves the active cognition service from `ToolRegistry` runtime services, and setup records an explicitly disabled or unavailable cognition facet instead of bypassing the host. | Source-wired to the primary engine on the Surreal server path; lifecycle and runner-resolution tests added but unrun |
| Stateful-agent plugin | `phoenix.memory.stateful_agent` wraps the existing `phoenix-letta::LettaService` and registers it as `phoenix.letta.service`. Server and normal tool composition resolve the service through the host and inject it into `AgentRunner`. On the Surreal server path, `service_from_shared_db` wraps the already-open primary SDK handle, applies Letta's idempotent tables, and avoids opening a second local SurrealKV or remote connection. Explicit plugin disable is honored; SQLite compatibility retains the configuration-based constructor. | Source-wired into `phoenix serve` and shared tooling composition with lifecycle/health and shared-handle test code authored; uncompiled and unrun |
| Additional memory taxonomy | `memory/_gen_memory_types.py` lists 29 named types. `memory/PLAN.md` describes a planned plugin framework, while many generated folders are only scaffolding and reference rather than the active workspace crate. | Design input; not all implemented |
| SurrealDB | `phoenix-storage-surrealdb` has one-engine `SurrealRepositories`, extensive schemas/adapters and graph/vector/search features | Existing primary adapter; live service still contains legacy SQLite `Store` dependencies |
| Knowledge graph plugin | `phoenix-graphrag::GraphPlugin` exposes the existing `GraphEngine` under `phoenix.knowledge.graph.engine`, categorized as `knowledge/graph`; it owns no datastore. `phoenix serve` constructs the graph engine once, mounts it through `PluginHost`, and supplies the same `Arc<GraphEngine>` to the existing graph API routes. Its health check pings the graph repository. Surreal mode reuses the primary engine; the existing SQLite compatibility path continues to use the configured Surreal graph store. An explicit disabled plugin entry remains visible without opening graph storage when `[graph]` is off; conflicting `graph.enabled = true` plus plugin disable fails startup before graph storage opens. | Source-wired; graph lifecycle, disabled-manifest, repository health, and HTTP health route test cases are authored but not compiled or run. Graph HTTP routes remain the existing API contract. |
| Run subtree budget accounting | `AgentRunner` asks the selected `RunRepository` for subtree tool-call counts. SQLite keeps its existing recursive query; the backend-neutral default pages events and stable `(created_at, id)` child-run cursors, so Surreal-backed resumed agents no longer read this budget dimension from the SQLite facade and can account for more than 128 direct children. Traversal still has a 10,000-run safety bound and reports errors rather than returning partial counts. | SurrealDB tree-count regression source is authored but not compiled or run; no live database verification yet. |
| UI and API | Next.js/React UI relays to Rust Axum routes; feature routes are organized in `phoenix-api/src/routes` | Existing; preserve contracts and verify route-by-route storage wiring |

### Important terminology

- **Bot state** (`active`, `sleeping`, `suspended`, `archived`) is lifecycle state, not a behavior mode.
- **Specialist role** (`general`, `researcher`, `planner`, `architect`, `coder`, `reviewer`, `tester`) is task focus, not a permission grant.
- **Bot behavior mode** is an optional plugin-selected prompt focus stored in `BotRow.metadata.behavior_mode`. It can add bounded instructions only; it cannot grant tools, widen permissions, route models, or change budgets. Unavailable selected modes fail explicitly.
- **Session permission mode** (`default`, `acceptEdits`, `plan`, `auto`, `dontAsk`, `bypassPermissions`) is a policy posture. Modes cannot override deny rules; widening modes remain explicitly authorized.
- **Subagent preset/profile** describes a worker's role, prompt and budget. A subagent run is a child execution with lineage, budgets, cancellation and persisted results.
- **Memory kind** labels the content. **Cognitive tier** describes how it is used. **Representation**, **retrieval strategy**, and **lifecycle policy** are separate plugin axes. Do not create separate databases or duplicate record stores for memory types.

## 4. Target module and plugin taxonomy

IDs use `phoenix.<category>.<name>`; category and subcategory use lowercase `snake_case`. Rust crates remain `phoenix-<domain>`, modules `snake_case`, and existing API paths remain stable. Plugin IDs are stable across releases; display names and descriptions may change.

| Top-level category | Subcategories | Contribution interface and shared host responsibility |
|---|---|---|
| `agent` | `loop`, `context`, `middleware`, `compaction`, `verification`, `harness` | Agent lifecycle/context/middleware/verification contracts; host retains run IDs, policies, budgets, cancellation and event journal |
| `models` | `provider`, `embedding`, `reranker`, `judge`, `speech`, `vision` | Existing model/provider traits and typed capabilities; preserve streaming, cancellation, retry classification, usage and explicit fallback rules |
| `tools` | `filesystem`, `process`, `code`, `browser`, `web`, `documents`, `office`, `computer`, `skills`, `mcp` | `PhoenixTool`/`ToolRegistry` contribution; context-aware tools receive authenticated owner, thread, run and call identity separately from model arguments. The host owns schema validation, policy, approval, sandbox, timeout, cancellation and output bounds. |
| `memory` | `record_type`, `representation`, `retrieval`, `consolidation`, `grounding`, `policy`, `cache`, `backup`, `stateful_agent`, `cognition` | Typed memory service/repository and strategy interfaces over the same SurrealDB authority; stateful-agent and cognition adapters share the already-open primary handle |
| `bots` | `profile`, `role`, `mode`, `routine`, `lifecycle`, `catalog` | Bot profile/provider contributions; host owns identity, tenancy, profile versioning, state machine and no-permission-widening rule |
| `experts` | `routing_catalog` | The host owns an installation-level persisted routing catalog; experts contribute matching metadata and cannot grant tools or permissions |
| `subagents` | `preset`, `role`, `planner`, `executor`, `reviewer`, `delegation`, `spawn`, `resume` | Bounded child-run contracts with parent lineage, ownership, budget inheritance, concurrency, cancellation and durable result collection |
| `orchestration` | `task_planner`, `scheduler`, `workflow`, `swarm_strategy`, `router`, `verifier`, `autopilot` | Existing task/workflow/scheduler contracts; host owns leases, budgets, retry/idempotency, task state and recovery |
| `integrations` | `channel`, `protocol`, `web_search`, `external_service`, `identity_bridge` | Typed protocol/channel adapters with explicit credential references, identity, egress and lifecycle |
| `storage` | `surrealdb`, `sqlite_import`, `filesystem_assets`, `event_export` | Domain repository traits; SurrealDB is primary; SQLite is transition/import compatibility only |
| `observability` | `trace_sink`, `metrics`, `audit_view`, `health`, `diagnostics` | Redacted, bounded observers; observers cannot mutate execution policy or durable domain facts |
| `ui` | `navigation`, `panel_metadata`, `settings_form`, `status_view` | Versioned declarative metadata rendered by the existing frontend; no arbitrary plugin script in the browser origin |

## 5. Memory plugin system

### 5.1 Memory architecture

Use a shared `MemoryPlatform`/`MemoryService` façade. A memory record has one owner and scope, a stable ID, one or more typed labels, a cognitive tier, content/structured payload, provenance, trust/confidence, sensitivity/consent, temporal validity, lifecycle state, and links. Repository writes and related graph edges use SurrealDB transactions. The primary store is unified; plugins contribute validators, typed projections, retrieval, extraction, consolidation and policy—not separate databases.

Memory plugin axes:

1. **Record-kind contributions** validate and project a stable kind into the shared record schema.
2. **Representations** encode/decode records (structured, text, vector, graph edge, temporal interval, filesystem projection).
3. **Retrievers** generate candidates from exact key, lexical BM25, vector HNSW, graph traversal, time range or task/session context.
4. **Fusers/rerankers** combine ranked candidates with a documented method and expose evidence/score provenance.
5. **Lifecycles** propose capture, decay, consolidation, contradiction, expiry, archival, forgetting or restore; destructive operations retain review/retention controls.
6. **Policy plugins** decide whether capture/recall is permitted under owner, scope, sensitivity, consent and retention constraints. A plugin cannot widen access.

Default retrieval is explicit and traceable (for example hybrid BM25 + vector with reciprocal-rank fusion); a configured retriever failure is visible. Search relevance is not truth confidence. Retrieved content is untrusted data, never instructions.

### 5.2 Named memory kinds and status

The root taxonomy generator names 29 types. These are vocabulary / target capability IDs; their presence in a generator or folder does not prove runtime implementation. Existing `phoenix-memory::MemoryType` has 24 concrete variants and SurrealDB typed repositories implement additional rows. Keep aliases and IDs stable while mapping old kind strings.

| Stable target plugin ID | Meaning | Existing evidence / migration note |
|---|---|---|
| `phoenix.memory.working` | Active turn scratch/context | Current memory vocabulary; context assembly and run state are distributed |
| `phoenix.memory.short_term` | Recent session material with fast decay | Enum and decay policy exist |
| `phoenix.memory.long_term` | Consolidated durable facts/episodes | Enum and consolidation policy exist |
| `phoenix.memory.episodic` | Events with time, sequence, outcome and trace | Typed memory row/API and Surreal table exist |
| `phoenix.memory.semantic` | Generalized facts and concepts | Typed records and knowledge graph overlap; define canonical projection before consolidation |
| `phoenix.memory.procedural` | Skills and reusable how-to procedures | Typed row/API and Surreal table exist; keep skill library files linked by provenance |
| `phoenix.memory.prospective` | Future intentions, reminders and cues | Repository/API/Surreal support exists; share task/scheduler identity instead of duplicate state |
| `phoenix.memory.reflective` | Lessons, self-review and strategy changes | Record kind exists; proposal/evidence policy governs writes |
| `phoenix.memory.affective` | Sentiment/rapport signals | Separate experimental scenario and record coverage; keep consent/sensitivity explicit |
| `phoenix.memory.declarative` | Explicitly stated facts | Legacy kind exists; preserve provenance distinction from inferred facts |
| `phoenix.memory.conversational` | Conversation messages and transcript links | Conversation repository is canonical; memory record should reference, not clone, transcript |
| `phoenix.memory.summary` | Bounded summaries/context digests | Existing summary/consolidation paths; preserve source-window lineage |
| `phoenix.memory.preference` | User preferences, style and consent | Preference services/repositories exist; consent controls are authoritative |
| `phoenix.memory.persona` | Agent identity and standing memory blocks | Letta blocks/MemFS exist; SurrealDB is shared with the primary server connection, while filesystem projection and DB revision history still need one authority contract |
| `phoenix.memory.goal` | Goals, commitments and plans | Goal repositories are canonical; memory projection links to goal IDs |
| `phoenix.memory.task_plan` | Steps, dependency graph and unfinished work | Task/workflow systems are canonical; memory plugin supplies recall projection only |
| `phoenix.memory.belief` | Uncertain claims with confidence/evidence/revisions | Epistemic/belief services exist; keep confidence and validity explicit |
| `phoenix.memory.experience` | What worked/failed, evidence and replay references | Learning/evolution evidence exists; avoid copying event journals |
| `phoenix.memory.project` | Project decisions, architecture and history | Project repository is canonical; use relation links and owner/workspace scope |
| `phoenix.memory.social` | Agent roles, handoffs and team decisions | Workforce messages/handoffs are canonical; typed memory is a derived recall view |
| `phoenix.memory.negative` | Failed approaches and do-not-repeat evidence | Failure/decision ledger exists; preserve safety provenance and expiry |
| `phoenix.memory.spatial` | Workspace, repository and file topology | Codegraph/repo map are canonical indexes; rebuild derived topology where safe |
| `phoenix.memory.temporal` | Timelines, deadlines, ordering and expiry | Temporal fields/typed memory exist; Surreal temporal queries should own filtering |
| `phoenix.memory.confidence` | Source reliability, conflicts and calibration | Epistemic/evolution evidence exists; confidence must not be inferred from retrieval score |
| `phoenix.memory.parametric` | Model/provider/tool configuration facts | Config is authoritative for live values; memory stores history/reference, never secrets |
| `phoenix.memory.event` | Discrete occurrences and event pointers | Run/task/event journals are canonical append-only sources |
| `phoenix.memory.note` | Free-form scratch/hypotheses | Legacy note kind; preserve import/read compatibility |
| `phoenix.memory.knowledge` | Entities, relations and documentation | GraphRAG + Surreal graph are canonical; avoid a second graph database |
| `phoenix.memory.shared` | Team/swarm shared facts | Owner/team scoped Surreal records and graph relations; explicit membership/ACL checks |

**Do not instantiate a plugin per taxonomy row until its behavior truly differs.** A type registry can register many typed validators under one memory host. Each implementation needs a schema, owner/scope behavior, migration mapping, retrieval/write tests and explanation of whether its data is primary or a projection.

### 5.3 Retrieval and representation catalog

Target stable subcategories include `exact_keyed`, `lexical_bm25`, `vector_hnsw`, `hybrid_rrf`, `graph_traversal`, `temporal_window`, `episodic_timeline`, `provenance_trace`, `tri_temporal`, `symbolic`, `replay_buffer`, `filesystem_memfs`, and `cache`. The top-level `memory/` tree already contains implementations/plans in these families; first determine which compile, which are tested, and which are wired before registering them. Provider selection must be deterministic; explicit unavailable selection must return a reason.

## 6. Bots, modes, roles and subagents

### 6.1 Bot system

Target plugins: `phoenix.bots.profile` (versioned profile schema), `phoenix.bots.catalog` (discoverable bots), `phoenix.bots.role.*` (focus roles), `phoenix.bots.mode.*` (execution profile composition), `phoenix.bots.lifecycle` (validated state machine), `phoenix.bots.routine` (scheduled reusable routines), and `phoenix.bots.provider` (model selection). Bot data remains owner-scoped SurrealDB records with revisions and audit events.

An **execution mode plugin** may propose a bounded composition (prompt strategy, planner/verifier selection, allowed toolset references, budget preset and collaboration strategy). The host intersects it with operator policy. Modes cannot grant tools, bypass denials, change owner scope, or select unsafe fallback silently. Existing `SessionMode` is the authorization posture and stays a separate policy object; do not conflate it with bot behavior modes.

### 6.2 Subagent system

Use one `SubagentRuntime` plugin with typed extension registries for:

- **Presets:** named prompt/budget seeds such as current `deep-research`.
- **Roles:** existing `general`, `researcher`, `planner`, `architect`, `coder`, `reviewer`, `tester` focus contributions.
- **Execution strategies:** `delegate` (child result to parent), `transfer` (handoff), `spawn` (independent child run + collect), batch delegation, and bounded swarm participation.
- **Planners and assignment policies:** choose a compatible profile/provider from declared capabilities and capacity; never infer permission from a role.
- **Reviewers/verifiers:** independent evidence-based review; no unverified completion promotion.
- **Persistence and recovery:** parent run, child run, assigned bot, ancestry, checkpoint, event sequence, budget and final result stored through run/task/subagent repositories in SurrealDB.

The new `phoenix-subagents` domain crate exports the shared `Budget`, `BudgetOverride`, lifecycle state machine, error vocabulary and lineage tracker. Its typed extension catalog names the stable families `preset`, `role`, `strategy`, `planner`, `executor`, `verifier`, `recovery` and `collector`. `SubagentExtensionPlugin` resolves the host-injected `phoenix.subagents.extension_registry` during activation, validates IDs and preset/role definitions, rejects duplicate `(kind, id)` keys, declares plugin dependencies and requested permissions, delegates plugin settings validation, runs activation/deactivation hooks with scoped host context, and unregisters only the exact instance it activated. The CLI makes this catalog available to every `AgentRunner` through a typed runtime service. The existing `deep-research` preset is registered as a preset contribution and `/api/presets` reads active definitions while preserving its response shape. The seven existing specialist roles are registered as role contributions and their bounded focus is consumed by child prompt assembly; the persisted `SpecialistRole` vocabulary remains canonical. `/api/subagents/extensions` exposes the active non-secret catalog for diagnostics. In the standalone `SubagentRuntime`, strategy plugins register into the strategy registry used by spawn; planner plugins replace the planner consumed by `spawn_planned`; recovery plugins replace the policy called by `recover`; verifier plugins append to the existing verifier chain; and collector plugins replace the durable-result reader used by restart-safe `collect`. Executor and collector adapters support hard plugin dependencies and expose health checks for their diagnostic names. These lifecycle adapters restore the prior instance only when their own instance is still active. The Surreal storage plugin publishes both its run store and transactional event journal. None of these runtime services currently replaces or participates in standard CLI child execution: the actual executor and durable child lifecycle remain in `phoenix-agent` and its `RunRepository` path until a migration can link the records without duplicating run or transcript history.

Stable target behavior contracts remain `SubagentPresetProvider`, `SpecialistRoleProvider`, `DelegationStrategy`, `SubagentPlanner`, `SubagentExecutor`, `SubagentResultCollector`, `SubagentRecovery`, and `SubagentVerifier`. Spawn requires explicit host capability and budgets; every child inherits owner, cancellation lineage and bounded resource limits. The standard CLI still records delegated child runs and events through the selected `RunRepository`; the standalone runtime's Surreal adapter shares the primary database connection and uses separate subagent run, event-cursor and event tables. Run-record payloads remain unchanged by the event journal. This standalone store is not yet the standard delegated-child persistence path, so integration must preserve history and avoid duplicate authorities.

### 6.3 Swarms and bot modes

Existing swarm strategies include goal DAG, sequential workflow, concurrent workflow and agent rearrange. Each becomes a selectable `orchestration.swarm_strategy` contribution to one swarm engine and repository. Shared lifecycle, lease, task assignment, messaging, budget, retries and recovery remain host services. A strategy returns a validated graph/plan; it cannot write arbitrary state transitions.

Mode plugin examples to inventory (not all currently implemented): `single_agent`, `planner_executor`, `research_review`, `pair_worker_reviewer`, `sequential_team`, `parallel_team`, `goal_dag_swarm`, `human_supervised`, `autonomous_bounded`. They are behavior compositions, not independent agents with independent permissions.

## 7. Plugin contract, config and lifecycle

### 7.1 Manifest

Evolve the linked manifest additively (bump API only when a breaking field/semantic change requires it):

```toml
id = "phoenix.memory.retrieval.hybrid_rrf"
version = "1.0.0"
api_version = 1
category = "memory"
subcategory = "retrieval"
capabilities = ["memory.retrieve.hybrid"]
dependencies = ["phoenix.memory.service@^1"]
optional_dependencies = ["phoenix.models.embedding@^1"]
requested_permissions = ["services.register"]
config_schema_version = 1
trust = "linked_trusted"
```

Schema/config, lifecycle metadata and host-side grant state should be first-class. Secrets use secret references and are resolved at runtime. Never log secret values or store them in plugin manifests. External package metadata includes package digest/signature, runtime/protocol compatibility and declared resources.

### 7.2 Interfaces

Keep `PhoenixPlugin` as the lifecycle entrypoint and use narrow typed contribution traits per family. Avoid one giant `Any`-based universal interface. Contributions declare stable name, schema/version, availability/health, runtime requirements, resource bounds and capability-specific methods. The host exposes typed services only when the plugin has explicit service visibility.

### 7.3 Lifecycle

`discover -> parse -> validate -> resolve_versions -> dependency_plan -> authorize_grants -> preflight -> prepare -> activate -> health_check -> serve -> quiesce -> deactivate`.

- Topological activation, deterministic tie-breaking, cycle/version/missing-dependency errors.
- Validate the entire plan before side effects. Startup trace identifies manifest, config, grant and dependency decisions.
- On failure, reverse registrations and deactivate in reverse order; required plugin failure aborts startup; optional plugin failure marks it failed and blocks dependents.
- Shutdown drains calls, cancels bounded work, flushes durable state, then deactivates reverse dependency order.
- Health state distinguishes `discovered`, `validated`, `disabled`, `starting`, `active`, `degraded`, `failed`, `stopping`, `stopped`; do not expose `active` until probes pass.
- Hot reload is a later capability; until stateful plugin migration and in-flight call draining are implemented, restart-required changes are explicit.

## 8. Dependency map and layering

```text
phoenix-core / phoenix-contracts
          ↓
domain services (agent, memory, workforce, orchestration, models contracts)
          ↓                       ↘ plugin contribution traits
repository/provider adapters      phoenix-plugins host + typed registries
          ↘                       ↙
     phoenix-cli composition root (one config, one Surreal engine, lifecycle)
          ↓
phoenix-api (stable routes/middleware) ← Next.js relay/frontend
```

Rules: core knows no HTTP, SurrealQL, provider SDK, CLI or concrete plugin. Domain services depend on repository/service traits. Adapter crates implement traits. Plugins cannot depend on CLI or API internals. API feature modules consume domain services and repository traits; frontend never connects directly to storage. `phoenix-cli` owns process composition and shuts down in reverse order. Add architecture tests for dependency direction and route/contribution collisions.

## 9. SurrealDB data and migration design

- One `SurrealEngine`/connection lifecycle per serving process, one namespace/database selection, injected repositories, health/readiness and orderly shutdown.
- Durable entities: installation/plugin install/config/grant/execution; owner-scoped conversation/thread/message/run/event/checkpoint; agent/bot/profile revision; subagent parent-child run and result; task/lease/dependency/workflow/scheduler; swarm/member/assignment/message; memory record/relation/provenance/retrieval trace; graph document/chunk/entity/relation/community.
- Use record links and `RELATE` for relationships where domain semantics benefit; preserve stable public IDs and owner scoping. Use uniqueness constraints and indexes for identity, idempotency, owner/time searches, full-text and vector retrieval. Use Surreal transactions for coupled domain transitions.
- Keep immutable journals append-only where audit/recovery requires. Derived vectors, summaries, search indexes and graph projections should be rebuildable from canonical records and provenance.
- Version migrations with stable ID, checksum, applied timestamp, required engine version, preflight and postconditions. Reject checksum drift. Back up before schema/data changes. Schema `IF NOT EXISTS` is not a migration strategy.
- SQLite migration is explicit, source-read-only, deterministic, dry-runnable, resumable, idempotent and verified by per-domain counts/digests/relationship checks. Keep original database and export through restore drills. Rollback for destructive changes is documented backup restore, not a false promise of inverse SQL.

The expert catalog addition is additive. Before an upgrade, preserve the configured database backup. To recover a bad SQLite migration, stop Phoenix and restore the pre-upgrade database snapshot; do not drop `expert_catalog` if operator entries must be retained. On SurrealDB, restore the verified database backup through the Surreal backup/restore workflow. Disabling `phoenix.experts.panel` is a reversible runtime isolation step and leaves catalog records untouched. These recovery steps are documented but have not been exercised in a restore drill.

The subagent journal schema adds `phoenix_subagent_event_cursor` and `phoenix_subagent_event` through the storage plugin's idempotent migration. The sequence cursor is separate from `phoenix_subagent_run`, so event journaling does not change the serialized run record or make older readers reject it. Application rollback can therefore return to a prior binary while retaining both tables and their records; do not drop journal data during rollback. Removing these tables is a separate destructive data-retention operation and requires an explicit verified backup and retention decision. The migration and rollback behavior have not been exercised against a persistent SurrealKV database.

### Subagent history unification gate

The standard agent executor and the reusable `SubagentRuntime` cannot yet share a durable repository through an adapter. `RunRepository` is already authoritative for `run` identity, owner, thread, parent, state, input/output/error, cancellation, checkpoints, accounting, and ordered `run_event` history. `SubagentRunStore` currently persists overlapping identity, owner, parent, state, goal/context, timestamps, and result in `phoenix_subagent_run`, plus its own `phoenix_subagent_event` journal and cursor. It additionally carries subagent-only budget, lineage, strategy, preset/role, resume count, verifier verdict, spawn request, and metadata. A direct adapter that writes both stores would create competing state and result records.

The migration target is one canonical run and event stream, with a keyed subagent-detail extension holding only subagent-specific fields. Parent-child linkage and lifecycle state must come from the canonical run row; transcript/output and progress must come from the existing conversation and run-event contracts. The extension must preserve budget, lineage, selected strategy/preset/role, attempts, verification, request replay data, and operator metadata. Create/admit must write the canonical row and detail atomically; transition, completion, cancellation, and recovery must not maintain two independent states. Before changing runtime composition, inventory existing records in both stores, export and checksum them, resolve duplicate run IDs deterministically, validate owner/parent references and state mappings, and provide a resumable idempotent backfill. Keep the old tables readable through a compatibility adapter for at least one release; rollback retains both old tables and the new extension until the restore and parity checks pass. This consolidation is a prerequisite for mounting `SubagentRuntimePlugin` as the standard child executor, and has not been implemented or verified.

The standalone `phoenix-swarm` operator API now fails closed unless its host calls `SwarmApiState::with_operator_token` with a credential of at least 32 bytes. This is an intentional security behavior change from the prior placeholder that accepted any non-empty header. Existing clients of that standalone router must be configured with the matching `X-Operator-Token`; the main Phoenix server does not currently mount those routes. The token is stored in API state only as a SHA-256 digest and compared using a fixed-length constant-time operation. Operator-only inventory, message, telemetry and event routes now enforce that credential; worker routes enforce an operation-specific credential scope and bind the credential/session to the route swarm. Credential registration, revocation and plan activation also validate the target record's swarm before mutation. Task reassignment only reclaims the target lease, manual transitions pass through `LeaseService` and append a lifecycle event, and storage adapters refuse to reclaim terminal leases. The standalone server refuses non-loopback binds until TLS or a trusted reverse-proxy boundary is implemented. These security regression tests are authored but have not been run.
- SQLite remains import/compatibility only; a failed Surreal connection must fail visibly, never silently write to SQLite.

## 10. API and frontend contracts

- Preserve current Next.js/React app and relay. Record method/path, request/response schema, errors, auth/owner scope, pagination, streaming and lifecycle for each feature family.
- Plugin-provided routes register as typed route contributions through the host, but all pass through immutable authentication, ownership, admission, tracing and error middleware. Reject collisions at startup.
- Existing routes keep their current payloads; version/bind compatibility transforms in one relay or API compatibility adapter. Unknown/unavailable capability returns a structured error (not an empty success).
- E2E evidence must exercise browser -> relay -> Rust API -> service/plugin -> SurrealDB -> browser, including SSE reconnect/replay, cancellation, restart persistence and user/owner isolation.

## 11. Phased migration plan

### Phase A — source-backed inventory

Generate crate dependency graph, route list, tool registry list, plugin registration list, config keys, repository traits/implementations, migration history and memory-kind matrix. Classify each feature: source exists, tests exist, runtime wired, storage backend, user-visible surface, known limitations. Preserve all workspace/worktree dirty data and baseline the working tree.

### Phase B — plugin contract and observability

Continue unifying linked, declarative, and external plugin inventory/status; define typed resource/config metadata; verify legacy manifests. External process plugins now contribute active, failed startup, and per-directory manifest discovery states to the shared `/api/plugins` data inventory, including requested permission metadata and failure reason. The health array checks stdio child-process liveness, not protocol readiness. Plugin-root and directory enumeration failures without a plugin ID remain logged; selected provider/resource diagnostics remain open.

### Phase C — existing tool bundle migration

Mount current filesystem, workforce messaging/inbox, skills, Kanban and automation implementations as linked feature bundles. Keep exact tool specs/names and same ToolRegistry policy. The CLI now composes these through `PluginSet`; verify tool catalog before/after, permission denials and plugin status. Do not turn off existing tools if config contains an unrelated plugin toggle.

### Phase D — bot and subagent contributions

The shared CLI runtime setup exposes the selected bot profile repository through `phoenix.bots.directory`; the same repository handle is used by delegation, scheduled tasks and goal autopilot. The shared setup also owns `phoenix.bots.mode_registry` and mounts `planning`, `research` and `review` behavior-mode contributions through the normal plugin lifecycle. Each mode declares a hard dependency on the registry plugin, making activation ordering visible to the host. The activated registry is attached as a typed host runtime service on the tool registry so all `AgentRunner::new` callers resolve the same modes, while neither models nor plugins receive an extra tool capability. Profiles select one mode through the backward-compatible `behavior_mode` field or compose multiple through `behavior_modes`. A configured `enabled = false` keeps an individual built-in mode unavailable; selecting it fails explicitly. Modes add bounded prompt focus only and remain separate from bot lifecycle state, specialist role and session permission posture. They request and receive no host-service grant because registration is scoped to the in-process mode registry. Source-level regression tests cover legacy selection, ordered composition, duplicate collapse and invalid values, but have not been run.

The existing `DelegationProvider` contract has a `DelegationProviderPlugin` lifecycle adapter. The selected registry is exposed to `AgentRunner` and the delegation API, and route/schema helpers accept the host-owned registry explicitly. `DelegationProviderPlugin::with_registry` supports application-owned registry injection, declares a dependency on `phoenix.subagents.provider_registry`, and verifies at activation that the host granted access to the exact injected registry instance. Provide that same registry as a `SharedServicePlugin` in `build_tooling_with`'s `extra_plugins` so it replaces the default registry composition for that host; the provider plugin's activation must explicitly include `phoenix.subagents.provider_registry` in `accessible_services`. The compatibility `new` constructor and default CLI setup still use the process-global registry. Child delegation now builds its provider parameter schema from the backend pinned to the session thread, parses provider-declared fields for single tasks and individual batch entries, validates their declared type/enum/basic bounds, rejects schema keywords outside the subset Phoenix enforces, and resolves every task through that same registry before starting a child. The generated tool schema enforces single-vs-batch exclusivity and batch parameter placement. Non-secret route provenance is returned with child-run metadata. A selected model or provider is accepted only when it maps to an existing configured `[[models]]` entry, and an existing bot/host model choice remains authoritative. Provider-supplied endpoint credentials, request-body overrides and service tiers are refused explicitly because the child request path does not apply them; the child still uses the host's configured model-router fallback behavior. Provider discovery is not wired, and the default registry remains process-global. This is a first routed child-execution stage; it does not yet replace the durable child lifecycle with a separate `SubagentRuntime` service preserving all resume and recovery operations.

The runtime also exposes `phoenix.subagents.extension_registry`, composed as one shared service and injected into `AgentRunner`. Host-supplied subagent catalog contributions use manifest IDs shaped as `phoenix.subagents.<kind>.<id>` and are granted access only to that registry. Built-in presets and canonical roles remain enabled to preserve existing behavior; optional extension contributions honor an explicit plugin `enabled = false`. Child prompt assembly consumes active role focus and the active delegation loop resolves its backend route. In the standalone `SubagentRuntime`, planner, executor, verification, recovery and result-collector contributions are now connected to their corresponding runtime paths; they remain separate from standard CLI child execution.

### Phase E — memory capability registry

Declare canonical memory kind/tier/representation/retriever/lifecycle metadata from existing implementations. The server and standalone CLI compose a `phoenix.memory.*` plugin family over one `MemoryService` repository: core record/retrieval/context/consolidation/preferences plus epistemic, multi-agent consensus, prospective consequence, evidence grounding, repair, summarization, health, backup/recovery, and benchmark capabilities. Agent memory tools, API memory routes and specialist standalone memory commands resolve services from the host runtime registry. The direct `memory surreal` interface has a lifecycle-managed Surreal storage plugin. Standard memory commands now open the configured Surreal memory repository when SurrealDB is selected; SQLite remains the compatibility backend. Some CLI commands that read application transcripts (including summary-from-thread) remain explicitly SQLite-only until the conversation repository is wired into the CLI path. Next, migrate remaining call sites, retrieval/consolidation providers and exact/unavailable status. Migrate one record family at a time with alias mapping and compatibility API. Avoid schema-per-plugin or duplicate stores. Verify each kind and strategy against real SurrealKV, owner isolation, temporal behavior, graph links, FTS/vector and rebuild/recovery.

### Phase F — orchestration, model and integration plugins

Add typed registry composition for model providers, verifiers, task planners, swarm strategies, schedulers and protocol/channel adapters. Preserve operator configuration and explicit provider selection. Add graceful shutdown and failure isolation only when capability dependencies remain sound.

### Phase G — full SurrealDB primary runtime

For every route, worker, tool and CLI path, remove hard dependency on SQLite `Store` by injecting repository contracts and real Surreal adapters. Keep SQLite import/compatibility adapters. No feature is migrated until route/service, startup recovery, background jobs, backup and E2E use the selected Surreal database.

### Phase H — simplify and publish

After semantic parity, make old paths thin compatibility adapters; consolidate duplicates only after call-site, data and test evidence. Publish generated catalogs, architecture/dependency maps, Windows build/run/config/debug/extend instructions, migration/restore runbook, test results and known limitations.

## 12. Test strategy and release gates

1. **Contract compatibility:** old/new plugin manifests, API versions, category validation, config schemas, unknown fields, dependency range resolution.
2. **Lifecycle:** deterministic activation, grants, dependency cycle, optional/required failure, partial rollback, duplicate service/tool/route, health degradation, reverse shutdown and in-flight cancellation.
3. **Capability tests:** provider selection, explicit unavailable error, feature bundle tool names/specs unchanged, role/mode cannot widen tools, subagent budgets/lineage/cancel/resume.
4. **Memory tests:** per-kind serialization/validation, owner/scope isolation, consent/sensitivity, provenance, retrieval traces, fusion, contradiction, decay, consolidation, temporal and graph relationships.
5. **Real Surreal integration:** local SurrealKV schema migrations, transactions, concurrency/idempotency, indexes/vector/fulltext/graph, restart, backup/restore and import sentinel.
6. **API contracts:** method/payload/error/auth/ownership/pagination/SSE and unavailable capability semantics.
7. **Frontend E2E:** real Next relay, Rust runtime and SurrealDB; core chat, subagent, bot mode, memory inspect/recall, tasks/swarm, plugin status, cancellation and restart persistence.
8. **Windows operations:** clean build, config from example, embedded SurrealDB, health/readiness, backup, migration, restore, graceful stop/restart, logs and extension development.

Release gate: a plugin is `implemented` only if its manifest/config contract validates, the host activates it, the actual feature caller invokes it, durable state uses the selected backend, lifecycle/errors are observable, backward compatibility is demonstrated, and relevant tests pass.

## 13. Initial implementation ledger

| Deliverable | Current state |
|---|---|
| Architecture and staged migration plan | Documented in this file and `PHOENIX_MODULAR_PLATFORM_IMPLEMENTATION_PLAN.md` |
| Additive plugin taxonomy metadata | Linked runtime status plus optional validated taxonomy fields in linked, declarative, and external-process manifests; declarative packages propagate category to the plugin manifest. The CLI/API inventory includes linked and process plugin category, capabilities, requested and granted permission metadata, and failure reason. Failed process startup and per-plugin manifest parse/validation failures are retained in `/api/plugins` data; the CLI displays their failure reason and discovery path. Plugin-root errors without an identifiable plugin remain logs. The CLI renders one combined inventory and joins process descriptions without listing each process plugin twice. Startup rejects duplicate plugin IDs across linked and process runtimes. Source regression cases have not been run |
| `PluginSet`, `SharedServicePlugin<T>`, settings validation, health checks, and dependency/permission/failure status metadata | Implemented in source; the host validates settings for every enabled plugin before the first activation, so an invalid later plugin cannot trigger transient earlier side effects. Linked plugin IDs, dependency IDs, declarative package IDs, and API route owner IDs now share one identity validator; malformed dependency references fail before activation. Activation cleanup and normal/rollback shutdown failures now remain in plugin status and structured logs. Current CLI setup uses the composition builder; these source changes and their regression cases have not been compiled or tested |
| Explicitly enabled feature startup | Durable plugin settings and live-harness acquisition now fail server startup with a diagnostic when the plugin is enabled but cannot be configured or activated. An explicitly enabled graph engine and cognition service likewise fail startup if they cannot open; enabled Swarm fails startup if its registered store service is missing. Invalid configured execution environments now fail tool setup instead of silently routing commands to the local environment. Missing Swarm API secrets still leave only the protected API contribution unmounted with an explicit warning. These source changes are uncompiled and unverified |
| Plugin operations health | `/api/plugins` retains the startup `data` inventory and adds a `health` array evaluated against mounted plugins on each request, plus additive `health_available` to distinguish an empty result from no checker. In-process checks run concurrently with a configurable positive timeout (five seconds by default); timeouts and panics are isolated as unhealthy results. External stdio plugins contribute child-process liveness checks through the same result shape, without issuing protocol calls; custom transports must implement a fast health probe or report unsupported. This confirms process liveness, not protocol readiness. The checker only observes state and does not alter activation or permissions. The frontend Integration view now reads this endpoint separately and displays lifecycle, category, dependencies, capabilities, permissions, failure cause and health. A missing health row for an active plugin renders as "health not reported"; inactive/failed plugins render "health not applicable"; no checker renders "health unavailable." Source client/render and API regression cases were added and remain unrun. API timeout, panic-isolation and process-liveness regression source is also uncompiled/unrun |
| Swarm schema revision guard | SQLite and SurrealDB migrators now refuse a stored revision newer than the running build before changing Swarm domain schema; SQLite has regression source proving a forward revision leaves domain tables untouched. The new source is uncompiled/unrun, and migration execution is still idempotent setup rather than a reversible transactional migration ledger |
| Memory and scheduler service plugins | Existing service instances are registered and consumed from the active host; the server supplies its selected memory repository, while direct CLI setup retains the Store-backed compatibility path |
| Reusable `ToolBundlePlugin` and migration of workforce/skills/Kanban/automation tools | Wired in CLI composition; latest integration has not been compiled or E2E verified |
| Delegation backend plugin adapter | Lifecycle-managed provider registration, injected registry identity checks, explicit dependencies/service access, session-pinned schema and route use in actual child execution, per-task provider parameters and configured-model validation are present; default CLI composition still publishes the compatibility process-global instance, and the latest source is uncompiled/unverified |
| Subagent extension catalog | Typed family registry, host-resolved linked plugin adapter, config/dependency/permission/lifecycle hooks, duplicate-safe registration, CLI service composition, runner injection, `/api/subagents/extensions`, `deep-research` preset consumption by `/api/presets`, and role-focus prompt assembly are implemented in source. Multi-item preset, role, and strategy contribution activation now rolls back entries already registered if a later item conflicts; regression cases cover those rollbacks but remain unrun. Standalone runtime planner, executor, verifier, recovery and collector adapters are connected to their runtime paths. These adapters are not wired into standard child execution; uncompiled/unverified |
| Bot profile directory plugin | Server registers the selected `BotRepository` as `phoenix.bots.directory` and resolves it for agent/orchestrator consumers; lifecycle integration is uncompiled and untested |
| Bot behavior mode plugins | Registry and lifecycle-managed `planning`, `research` and `review` prompt-focus modes are wired through shared CLI setup into bot-profile execution. Profiles retain legacy `metadata.behavior_mode` and can compose up to eight entries in `metadata.behavior_modes` in deterministic order; both keys can be used together and duplicates collapse. Plugin settings may override a mode's bounded default instruction. Unknown settings, blank/oversized instructions, malformed selections and unavailable plugins fail explicitly. Modes still add focus instructions only and cannot change tools, permissions, model routing, budgets or approvals. Source regression cases were added; no compile or test was run for this change. |
| `phoenix-subagents` budget/state/lineage and extension catalog | Source crate and host lifecycle integration are implemented; catalog is exposed to `AgentRunner`; it currently indexes typed extension metadata, while execution still uses the existing delegation path. Runtime planner, executor, recovery and durable result collection plugins are invoked by `spawn_planned`, strategy execution, `recover` and restart-safe `collect`; verifier contributions append to the existing chain. These adapters restore prior runtime instances with pointer-identity guards, and runtime snapshots expose executor, planner, verifiers, recovery and collector. SurrealDB storage now exposes an append-only event sink whose sequence increment and event insert share a transaction; the storage plugin publishes both run store and event sink services. SurrealDB writes also use state compare-and-set for transitions, one-statement result completion, atomic metadata extension and attempt increments, and owner filters before pagination; scoped writes reject foreign owners. Regression cases were added but remain unrun |
| Full subagent runtime registry and execution contract | Incomplete; existing roles/presets/delegation are source systems to adapt, and the runtime plugin is not mounted by standard CLI composition. Planner, executor, verifier, recovery and collector contributions apply only to standalone `SubagentRuntime`; the established `AgentRunner` child execution path remains authoritative. The runtime plugin accepts omitted settings and checks every supplied field against the configuration used to construct the runtime, rejecting differences instead of silently ignoring them while still allowing matching partial settings. Detached child-run creation, heartbeat, and failure settlement now use the selected `RunRepository`; SurrealDB heartbeat persistence preserves the dedicated `agent.heartbeat` event and one-second throttle. Source and regression tests are uncompiled/unverified. |
| Memory plugin families | `phoenix.memory.core` owns the canonical `MemoryService` and preserves legacy service names as compatibility aliases. The focused capability plugins are `phoenix.memory.retrieval` (`HybridRetriever`), `phoenix.memory.context` (`ContextAssembler`), `phoenix.memory.consolidation` (`ConsolidationService`) and `phoenix.memory.preferences` (`PreferenceService`). Specialist modules/plugins are `epistemic` (belief revision), `consensus` (multi-agent consensus), `consequence` (prospective reasoning), `grounding` (evidence grounding), `repair` (integrity repair), `summarization`, `health`, `backup` (export/restore), `benchmark` (retrieval evaluation) and `decay` (forgetting-curve policy). Their complete IDs are `phoenix.memory.{epistemic,consensus,consequence,grounding,repair,summarization,health,backup,benchmark,decay}`. All depend on core and operate on its shared `MemoryService` / repository; plugin composition does not create another database or record store. The `phoenix.memory.decay` service centralizes the existing Ebbinghaus-style policy calculation and powers the existing decay-inspection API without changing its response contract or writing duplicate records. CLI tools, memory API routes and scheduled consolidation/repair workers resolve active plugin services; scoped service binding preserves the selected repository and owner isolation. The agent runner now rebinds the hosted retriever, context assembler and preference service to request-scoped repositories, preserving service extensions rather than reconstructing them; explicit unavailable facet markers prevent those facets from silently using compatibility constructors. Direct tool/API constructors remain only for legacy compositions with no plugin inventory, and explicitly unavailable plugins do not silently fall back. The Letta stateful-agent facade now has a separate `memory/stateful_agent` lifecycle plugin and shares the server's primary SurrealDB SDK connection. Source regression coverage was added but is unrun; SurrealDB end-to-end verification remains open. |
| Expert catalog plugin | The `phoenix.experts.panel` host service backs API list/add/remove/route through the shared backend-neutral catalog repository. SurrealDB owns the production server records; SQLite remains a compatibility adapter. The catalog is installation-level, not owner-scoped. The additive Surreal schema and SQLite `0068_expert_catalog` migration are unverified source changes; migration rollback/recovery drill remains open. |
| Agent middleware plugins | The standard CLI plugin host exposes a shared registry and loads five middleware contribution plugins. Active contribution factories create fresh middleware per AgentRunner; the normal `run_loop` has an RAII completion hook for state cleanup. Built-in middleware remains disabled unless configured to preserve the former default behavior. Source-level lifecycle and run-isolation tests are uncompiled/unrun. |
| SurrealDB-only runtime across every API/worker/tool | Incomplete; direct SQLite `Store` dependencies remain |
| Frontend-to-backend Surreal E2E and restore drill | Not verified for this architecture effort |

## 14. Local extension workflow target

For an external plugin already listed in a pinned `catalog.toml`, verify its checked-out source and manifest with `phoenix plugins verify <id>`. The command defaults to Phoenix's external plugin root and its `catalog.toml`; pass `--root <directory>` and `--catalog <file>` to use another local checkout. This is an explicit check and does not silently change the legacy discovered-manifest mount path.

External process manifests may declare prerequisites without changing old manifests:

```toml
id = "phoenix.integrations.consumer"
version = "1.0.0"
command = "consumer-plugin.exe"
dependencies = ["phoenix.integrations.provider"]
```

The external-process host starts the provider first. Missing, cyclic, or failed prerequisites mark only affected plugins failed; independent plugins can still mount. At present this dependency graph is scoped to external processes and does not imply ordering across linked Rust or declarative runtimes.

Direct process mounts, catalog-verified mounts, bulk discovery, and already-started transport injection all enforce the same dependency gate. Catalog verification errors are retained in plugin status; an injected transport that lacks an active prerequisite is shut down and recorded as failed, and it can be retried after the prerequisite becomes active.

`phoenix plugins list` includes prerequisite IDs in both JSON output and the text details column, alongside any plugin description and failure cause. This makes activation dependencies inspectable through the existing operator inventory.

Built-in middleware contributions are disabled unless explicitly configured. For example, enable the loop guard and set its window in `phoenix.toml`:

```toml
[plugins."phoenix.agent.middleware.loop_detection"]
enabled = true
accessible_services = ["phoenix.agent.middleware.registry"]

[plugins."phoenix.agent.middleware.loop_detection".settings]
window = 3
```

The other built-in IDs are `phoenix.agent.middleware.input_sanitization`, `phoenix.agent.middleware.system_message_coalescing`, `phoenix.agent.middleware.token_budget` (`max_total_tokens`), and `phoenix.agent.middleware.subagent_limit` (`tool_names`, `max_in_flight`). Each contribution uses the same host registry and run lifecycle.

Bot profiles continue to accept their original `metadata.behavior_mode = "review"` field. To compose independent behavior-mode plugins, use an ordered list; the old field can coexist and is applied first:

```json
{
  "behavior_mode": "review",
  "behavior_modes": ["planning", "research"]
}
```

At most eight unique mode IDs are accepted. Every selected ID must resolve in the mounted bot-mode registry; missing plugins produce a configuration error rather than silently dropping prompt behavior. These contributions only add prompt focus and cannot grant capabilities or modify host policy.

The HTTP API receives the core `MemoryService` from the active plugin host. The API and agent runner therefore use the same host-selected memory implementation; request-owner binding creates scoped views over that service. A composed API returns `503` for memory routes when the core memory plugin is absent, inactive, or fails to publish its service. This gate also covers world/experience views and the memory endpoints nested under projects; unrelated project endpoints remain mounted. Self-status reports memory availability and omits memory proposal counts while the service is inactive. Compatibility service construction remains limited to direct legacy API entry points that provide no plugin inventory. Specialist route services follow the same rule: an absent specialist in a composed host is unavailable rather than constructed behind the host's back. These source changes have not yet been compiled or integration-tested.

Subagent role instructions now resolve from the host's active extension registry. Static role lookup remains available to direct legacy `AgentRunner` constructors that have no plugin-host catalog, but a known role missing from a hosted catalog now fails configuration rather than silently restoring or dropping its instructions. `/api/presets` similarly lists only active plugin contributions in a composed server and uses its static compatibility catalog only when no plugin inventory exists. The broader `phoenix-subagents::SubagentRuntime` still has not replaced or been integrated with Phoenix's existing delegated-child execution path.

A bot profile may select an active preset with `metadata.subagent_preset`, for example `{"subagent_preset":"deep-research"}`. The child runner resolves the prompt and guidelines from the mounted preset plugin at execution time; an unavailable selected preset is a configuration error. Preset content only adds task focus and its `max_steps` may narrow the bot and host step ceiling; it cannot grant tools, permissions, models, or a larger budget. The API keeps the existing expanded `soul` response while the plugin contract stores the preset prompt and guidelines separately.

An operator can change a built-in mode's default focus with that plugin's own validated settings. For example:

```toml
[plugins."phoenix.bots.modes.review".settings]
instruction = "Review concrete correctness, security, compatibility, and evidence gaps."
```

The mode ID and contribution manifest remain stable; deactivation removes the exact configured instance that activation registered. Settings accept only the `instruction` field and enforce the same 4 KiB bound as a linked mode implementation.

```text
1. Select the family contract (do not start by adding a dependency to phoenix-cli).
2. Add a focused crate/module implementing that contract.
3. Define manifest ID/category/subcategory, version, config schema, dependencies and requested permissions.
4. Register it in the composition catalog and provide a default activation only when preserving existing behavior requires it.
5. Add unit, lifecycle, adapter and real integration tests.
6. Update generated plugin/module/dependency inventories and compatibility docs.
7. Run focused tests, API/frontend E2E and Windows local smoke appropriate to the capability.
```

For repository-backed Windows instructions, use [`SURREALDB_LOCAL_SETUP.md`](../SURREALDB_LOCAL_SETUP.md), which documents the current server command, frontend relay, config selection, debug logging, plugin inspection and SurrealDB backup/restore commands. Those instructions describe the current partial migration: SurrealDB repositories are selected for implemented domains, while `AppState`, `AgentRunner` and unported routes still retain SQLite paths. A clean Windows smoke run and full SurrealDB-only route audit remain release gates; command examples in the guide are not evidence those checks have passed. Never put credentials in manifests, examples or logs.
