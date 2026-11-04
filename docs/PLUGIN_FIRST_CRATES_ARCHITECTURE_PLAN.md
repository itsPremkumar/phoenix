# Phoenix plugin first crate architecture and migration plan

**Status:** proposed target architecture; not a claim that every subsystem is already a plugin.
**Reference:** DeepSeek Harness (DSH) and Cordis composition concepts, adapted to Phoenix's Rust, SurrealDB, local-only, safety, and compatibility constraints.
**Scope:** the complete `crates/` workspace, package roles, target folder layout, de-duplication rules, and staged migration plan.

## 1. Goal

Organize Phoenix so each independently enableable capability has one clear plugin boundary, one manifest/identity, and a dedicated home, while shared contracts and runtime foundations remain ordinary libraries. The host composes plugins from config. Plugin boundaries own lifecycle and capability wiring; they do not duplicate domain logic, persistence, policy, or model execution.

The target is **one capability, one canonical implementation, one plugin identity**. A plugin may depend on shared libraries and other plugins through declared contracts. A crate is not a plugin merely because its name is feature-like or because it implements `PhoenixPlugin` for a facade.

This plan is intentionally additive and staged. Existing package names and public APIs remain in place during migration; directory moves and shim retirement happen only after dependency and downstream compatibility evidence exists.

## 2. Reference architecture: DeepSeek Harness / Cordis

DeepSeek Harness is a useful reference for the *composition model*, not a Rust package layout to copy literally. Its relevant ideas are:

1. **The product is composed from plugins.** Model adapters, tools, session storage, and the agent loop are replaceable capabilities rather than private host branches.
2. **A plugin contributes services, events, and reversible effects.** Host-owned lifecycle unwinds effects in reverse order; plugins do not get to leave registrations behind.
3. **A seam has three roles:** a host-owned definition, exactly one provider, and one or more consumers. Missing providers and version mismatches are startup errors or explicit degraded states, never silent defaults.
4. **Composition is declarative and ordered.** Bundles/profiles/patches choose enabled plugins, settings, and order. Composition is validated before activation.
5. **Durable history and live process events differ.** Durable facts survive restart in the event/session store; plugin event buses are process-local coordination only.
6. **Safety is a host responsibility.** Plugin config cannot grant itself authority beyond code-enforced permissions, budgets, approvals, and sandbox policy.

Phoenix already has kernel primitives in `phoenix-plugin-sdk` and `phoenix-plugins`: reversible effects, typed broadcast/waterfall/serial events, seams, and boot-time composition. The current plugin-kernel document records the material gap: core subsystems remain hard-wired, composition is partial, third-party package permissions are not OS-enforced, there is no hot reload, and no core subsystem has completed seam conversion. This plan treats those as migration work, not solved properties.

### What Phoenix must preserve while adopting the model

- Rust owns policy, authorization, lifecycle, model dispatch, tool governance, persistence, and recovery.
- SurrealDB remains the sole durable source of truth. Schemas are centrally declared; repositories own SurrealQL; plugin code does not create an untracked parallel store.
- Local-only binding, owner scoping, approval gates, bounded execution, secret-store boundaries, and one-process datastore ownership stay host-enforced.
- Plugin activation is not permission to bypass safety. A plugin requests declared capabilities; the host grants only policy-approved capabilities.
- Native Rust plugins are linked code, not a safe third-party sandbox. Declarative packages and future WASM plugins need a separate constrained ABI before being described as isolated.

## 3. Terms and package rules

| Term | Meaning | Typical location |
|---|---|---|
| **Kernel** | Plugin lifecycle, manifest validation, effect journal, event bus, seams, composition planner | `crates/kernel/` |
| **Host** | Process entry point that loads config, constructs shared providers, mounts plugins, serves API/UI, supervises shutdown | `phoenix-cli`, `phoenix-runtime`, host composition modules |
| **Contract crate** | Stable typed domain interface with no provider implementation or HTTP/DB dependency | `crates/contracts/` |
| **Shared infrastructure** | Reusable implementation used by multiple plugins and owned by the host (Surreal storage, security, observability, config) | `crates/platform/` |
| **Plugin crate** | Dedicated lifecycle adapter for one independently configurable capability; it implements `PhoenixPlugin` and declares dependencies/settings/capabilities | `crates/plugins/<domain>/<capability>/` |
| **Plugin support crate** | Domain implementation or shared library used by a plugin; not itself mounted unless it has independent lifecycle/configuration | alongside its plugin family or `crates/shared/` |
| **Compatibility shim** | Temporary package that re-exports the canonical implementation to preserve old crate names | `crates/compat/` during transition |

Rules for new code:

- New user-visible or independently switchable capability gets a dedicated plugin package and stable plugin ID.
- Closely related implementation modules belong to that plugin's package unless they have distinct lifecycle, settings, permission grants, storage family, or independent composition value.
- A plugin has one canonical domain implementation. Do not copy code into both an existing crate and a new plugin wrapper.
- Shared contracts cannot depend on plugins, HTTP frameworks, providers, or SurrealQL.
- Plugins consume contracts and host services; they do not reach across plugin internals or construct their own database connections.
- API routes, CLI commands, UI contributions, scheduled tasks, and background loops are plugin-owned effects or explicit host capabilities. The host owns the listener, auth middleware, shared pools, lifecycle supervisor, and routing policy.
- Plugin dependencies are declared and cycle-checked. No plugin may activate another plugin by directly constructing its implementation.
- Persisted settings are backward compatible; every new serde field has a default. Secrets are references to OS secret-store entries, never plugin settings values.

## 4. Target `crates/` folder structure

This is the desired physical organization. Initially, preserve Cargo package names, crate targets, and Rust APIs while moving package directories. A package can retain its existing `name = "phoenix-..."` and workspace dependency alias even when its directory moves.

```text
crates/
├── kernel/                              # plugin platform; stable, minimal, no domain policy
│   ├── phoenix-core/                    # domain primitives and error/result vocabulary
│   ├── phoenix-contracts/               # cross-domain contracts/events
│   ├── phoenix-plugin-sdk/              # plugin traits, manifests, context, capability API
│   ├── phoenix-plugins/                 # host lifecycle, composition, registry, package catalog
│   ├── phoenix-events/                  # durable event log contracts/implementation boundary
│   ├── phoenix-config/                  # typed config and validation
│   └── phoenix-arch-tests/              # dependency/layering guardrails
│
├── platform/                            # host-owned shared infrastructure; not feature plugins
│   ├── storage/
│   │   └── phoenix-storage-surrealdb/    # sole schema, Surreal connection, typed repositories
│   ├── security/                         # auth, identity, trust, secrets, sandbox, exec policy
│   │   ├── phoenix-security/             # canonical security facade/modules
│   │   ├── phoenix-secrets/              # OS secret-store boundary
│   │   ├── phoenix-sandbox/               # OS isolation backends and policy boundary
│   │   └── ...
│   ├── runtime/                          # install context, home, build info, process hardening
│   ├── observability/                    # logs, traces, metrics, audit contracts
│   ├── network/                          # HTTP client, websocket transport, protocol helpers
│   ├── config/                           # if config remains separate from kernel contracts
│   └── utilities/                        # naaarrowly scoped general-purpose support packages
│
├── contracts/                            # provider-neutral contracts grouped by domain
│   ├── models/                            # model request/response/capability/usage types
│   ├── agents/                            # run, thread, checkpoint, execution interfaces
│   ├── memory/                            # memory records/retrieval interfaces
│   ├── tools/                             # tool schemas, invocation and approval contracts
│   ├── workflow/                          # task/workflow/lease interfaces
│   └── protocols/                         # A2A/ACP and external wire types
│
├── plugins/                               # each leaf is one independently mountable capability
│   ├── models/
│   │   ├── runtime/                       # routing, retries, capability checks, usage orchestration
│   │   ├── providers/
│   │   │   ├── openrouter/
│   │   │   ├── openai-compatible/
│   │   │   ├── anthropic/
│   │   │   ├── ollama/
│   │   │   └── ...                        # one plugin per provider family where config differs
│   │   └── catalog/                       # model metadata refresh/cache plugin
│   ├── agents/
│   │   ├── runtime/                       # AgentRunner loop, lifecycle, durable run coordination
│   │   ├── planning/                      # optional planner/strategy providers
│   │   ├── verification/                  # acceptance/evidence verifier providers
│   │   └── context/                       # context assembly/window archive capability
│   ├── tools/
│   │   ├── filesystem/                    # local files and bounded search/watch
│   │   ├── shell/                         # bash/process execution through sandbox policy
│   │   ├── browser/                       # browser actions
│   │   ├── computer/                      # desktop automation
│   │   ├── code/                          # code mode/apply patch/code intel
│   │   ├── documents/                     # office/document/PDF handlers
│   │   ├── multimodal/                    # audio/image/video request capabilities
│   │   ├── mcp/                           # MCP client, server catalog, guidance, task driver
│   │   └── voice/                         # speech I/O and voice surfaces
│   ├── memory/
│   │   ├── core/                          # retrieval, tiering, consolidation, budgeting
│   │   ├── cognition/                     # typed cognitive-memory workflows
│   │   ├── journal/                       # durable journal / message history capability
│   │   └── graph/                         # GraphRAG and code graph capabilities
│   ├── proactive/
│   │   ├── engine/                        # signal → gate → judge → arbitrate → deliver → learn
│   │   └── notifications/                 # notification delivery provider(s)
│   ├── work/
│   │   ├── kanban/                        # boards/cards and ticket execution bridge
│   │   ├── projects/                      # project lifecycle and links
│   │   ├── messages/                      # rooms, bot mentions, message bus adapter
│   │   ├── company/                       # roster/council/war-room surface
│   │   └── groupchat/                     # group conversation surface
│   ├── delegation/
│   │   ├── subagents/                     # bounded child runs and lineage
│   │   ├── swarm/                         # worker identity, fenced leases, blackboard
│   │   ├── workflows/                     # sequential/graph/hierarchical workflow strategies
│   │   └── fleet/                         # supervision and restart strategies
│   ├── scheduling/
│   │   ├── scheduler/                     # durable claims, at-most-once job execution
│   │   ├── automations/                   # operator-created automation definitions
│   │   ├── cron/                          # cron expression and trigger adapter
│   │   └── pipeline/                      # staged job graph execution
│   ├── channels/
│   │   ├── telegram/
│   │   ├── discord/
│   │   ├── slack/
│   │   └── ...                            # each external channel owns its adapter/config
│   ├── protocols/
│   │   ├── a2a/
│   │   ├── acp/
│   │   └── gateway/                       # inbound platform adapters and pairing
│   ├── learning/
│   │   ├── evolution/                     # candidate/evaluate/promote loops
│   │   ├── skills/                        # skill catalog and safe skill evolution
│   │   ├── harness/                       # harness optimization
│   │   ├── epistemic/                     # evidence-backed beliefs and decay
│   │   └── research/                      # bounded research workflows
│   ├── governance/
│   │   ├── approvals/                     # approval policy/provider surfaces
│   │   ├── audit/                         # audit views and retention adapters
│   │   ├── decisions/                     # decision records and routing telemetry
│   │   └── experiments/                   # evaluation/scoring/reporting tools
│   ├── desktop/
│   │   ├── tui/                           # shared TUI plus independently enabled panels
│   │   ├── localization/
│   │   └── roaming/                       # explicit local-device sync adapter, if enabled
│   └── diagnostics/
│       ├── vitals/
│       ├── file-watch/
│       └── network-diagnostics/
│
├── hosts/                                 # binaries and protocol/API composition
│   ├── phoenix-api/                       # HTTP routes/middleware adapter; no domain ownership
│   ├── phoenix-cli/                       # CLI and local server composition root
│   ├── phoenix-web/                       # embedded frontend delivery
│   ├── phoenix-supervisor/                # process supervision and health probes
│   └── ...                                # optional TUI/A2A/ACP host binaries
│
├── compat/                                # temporary re-export crates; deleted only after migration
│   ├── phoenix-providers/
│   ├── phoenix-model-catalog/
│   ├── phoenix-cognition/
│   ├── phoenix-persistence/
│   └── ...
│
└── experimental/                          # explicitly opt-in, non-default integrations
    └── phoenix-brain-agent/                # until split, safety reviewed, and canonicalized
```
### Layout notes

- The tree describes package ownership and discovery. It does **not** prescribe merging all packages into a few crates. Keep package boundaries where independent dependency, permission, storage, or lifecycle concerns justify them.
- `phoenix-api` is a host adapter, not the owner of agent, memory, or workflow behavior. Route registration should be contributed by plugins through a typed host API, while shared auth/rate-limit/body-limit policy remains in the host.
- Surreal schema declarations remain centralized in `phoenix-storage-surrealdb`; plugins declare schema contributions through a reviewed registration mechanism which the storage owner validates and versions. Plugins never execute arbitrary schema migrations on installation.
- OS security, identity, keyring, sandbox enforcement, config, observability, and the plugin host are platform services. Their implementation may have provider plugins, but the enforcement authority stays in the host.
- If a plugin has multiple providers (for example model providers), each provider has a distinct plugin ID and typed seam role; `phoenix-models` remains the model-neutral contract/router layer.
- UI panels should eventually be plugin contributions through a validated frontend manifest/API. Until that exists, backend plugin status must not imply the UI is plugin-composed.

## 5. Current crate inventory mapping

The current workspace has roughly 160 crate directories and more package manifests than directories because some directories contain fixture/workspace packages. This plan groups the existing packages by *target role*; it is not an assertion every current package is already cleanly separated. The canonical source of current package names is the workspace root `Cargo.toml` and each package manifest.

### Kernel, platform, and host

| Current crates | Target home | Target role / action |
|---|---|---|
| `phoenix-core`, `phoenix-contracts`, `phoenix-plugin-sdk`, `phoenix-plugins`, `phoenix-events`, `phoenix-config`, `phoenix-arch-tests` | `kernel/` | Preserve as minimal foundations. Move domain-neutral contracts out of feature crates only with dependency tests. |
| `phoenix-storage-surrealdb` | `platform/storage/` | Sole DB owner: schema, connection, migrations, typed repos, backup/restore. It is infrastructure, not a replaceable user feature plugin. |
| `phoenix-identity`, `phoenix-security`, `phoenix-trust`, `phoenix-secrets`, `phoenix-keyring-store`, `phoenix-execpolicy`, `phoenix-process-hardening`, `phoenix-sanitization`, `phoenix-sandbox`, `phoenix-bwrap` | `platform/security/` | Keep host-enforced policy and OS backends out of untrusted plugin authority. Consolidate duplicate facades only after API/dependency audit. |
| `phoenix-observability`, `phoenix-build-info`, `phoenix-runtime`, `phoenix-install-context`, `phoenix-utils-*`, `phoenix-async-utils`, `phoenix-http-client`, `phoenix-otel-trace-websocket`, `phoenix-download-manager`, `phoenix-update-core` | `platform/` | Shared runtime/network/diagnostic foundations. Avoid turning generic utilities into feature plugins. |
| `phoenix-api`, `phoenix-cli`, `phoenix-web`, `phoenix-supervisor` | `hosts/` | Entrypoints and adapters. Extract composition from the CLI into a host composition module; do not move core domain behavior into these packages. |

### Capability plugin families

| Existing crates | Target plugin family | De-duplication / boundary decision |
|---|---|---|
| `phoenix-models`, `phoenix-providers`, `phoenix-provider-types`, `phoenix-model-catalog`, `phoenix-usage-types` | `plugins/models/` plus `contracts/models/` | `phoenix-models` is the canonical neutral router/provider implementation today. `phoenix-providers` and `phoenix-model-catalog` are documented re-export shims; keep them as compat packages until consumers migrate. Split provider adapters into separate plugins only when each has independent config/credentials/capability surface. |
| `phoenix-agent`, `phoenix-agent-runtime`, `phoenix-agent-engine`, `phoenix-agent-sdk`, `phoenix-agent-types`, `phoenix-agent-ai`, `phoenix-sdk-types`, `phoenix-context-management`, `phoenix-checkpoint`, `phoenix-json-repair`, `phoenix-agent-telemetry`, `phoenix-agent-eye`, `phoenix-rig-agent` | `plugins/agents/` plus `contracts/agents/` | Define one canonical agent loop and typed support modules. Keep checkpoint and context contracts distinct from storage implementation. Remove overlapping facades only after public API and dependency graph audit. |
| `phoenix-tools`, `phoenix-filesystem`, `phoenix-file-search`, `phoenix-file-watcher`, `phoenix-bash`, `phoenix-unified-exec`, `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-computer`, `phoenix-browser`, `phoenix-office`, `phoenix-documents`, `phoenix-python`, `phoenix-voice`, `phoenix-multimodal`, `phoenix-mcp`, `phoenix-mcp-servers`, `phoenix-mcp-guidance`, `phoenix-direct-tool-timing`, `phoenix-command-analysis`, `phoenix-terminal-*` | `plugins/tools/` | Split by independent operator capability. All tool invocations still pass the central schema→policy→approval→sandbox→bounded-output path. MCP server/tools do not get ambient filesystem/network authority. |
| `phoenix-memory`, `phoenix-cognition`, `phoenix-brain`, `phoenix-letta`, `phoenix-journal`, `phoenix-message-history`, `phoenix-attachment-store`, `phoenix-rag`, `phoenix-graph-engine`, `phoenix-codegraph`, `phoenix-codeintel`, `phoenix-agent-graph-store` | `plugins/memory/` and `plugins/memory/graph/` | `phoenix-cognition` is a shim into memory; `phoenix-rag`, `phoenix-codegraph`, `phoenix-agent-graph-store`, and `phoenix-codeintel` contain/represent graph overlaps to reconcile against `phoenix-graph-engine`. Records are canonical; vectors/indexes remain rebuildable derivatives. Blob files stay outside SurrealDB with checksummed metadata. |
| `phoenix-proactive`, `phoenix-vitals`, `phoenix-notify`, `phoenix-superagent`, `phoenix-bot` | `plugins/proactive/`, `plugins/delegation/`, `plugins/diagnostics/` | Separate proactive admission from bot execution and notifications. Define one path for proposal→ticket→assignment→run→verification→feedback, with durable IDs and host-enforced budgets. |
| `phoenix-kanban`, `phoenix-projects`, `phoenix-messages`, `phoenix-company`, `phoenix-groupchat` | `plugins/work/` | Each gets distinct plugin identity where it can be enabled independently; share typed work/message contracts and repositories, not copied service implementations. |
| `phoenix-subagents`, `phoenix-swarm`, `phoenix-swarms`, `phoenix-fleet`, `phoenix-workforce`, `phoenix-orchestrator`, `phoenix-concurrency`, `phoenix-decisions` | `plugins/delegation/` and `plugins/governance/` | Separate bounded child-run lifecycle, worker leases, workflow strategies, roster/council routing, and decision audit. Keep one routing authority and one lease authority per resource. |
| `phoenix-scheduler`, `phoenix-automations`, `phoenix-cron`, `phoenix-workflow`, `phoenix-workflow-js`, `phoenix-pipeline`, `phoenix-lane`, `phoenix-recipes` | `plugins/scheduling/` | Scheduler owns durable claim/lease semantics; trigger and workflow plugins supply definitions/execution plans but cannot weaken at-most-once guarantees. |
| `phoenix-channels`, `phoenix-gateway`, `phoenix-roaming` | `plugins/channels/` and `plugins/protocols/` | Platform adapters become distinct plugins with mandatory allowlists, pairing, rate limits, and outbound receipts. `phoenix-brain-agent` has duplicated channel implementations; do not activate them until consolidated and reviewed. |
| `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-learning`, `phoenix-harness`, `phoenix-epistemic`, `phoenix-research`, `phoenix-brain` | `plugins/learning/` | Share evidence, lineage, and promotion contracts. Self-modification never gains implicit execution or promotion authority. |
| `phoenix-governance`, `phoenix-evals`, `phoenix-decisions`, `phoenix-hooks`, `phoenix-vitals` | `plugins/governance/` and `plugins/diagnostics/` | Keep policy enforcement in host security; optional plugins provide audit/evaluation/UI/workflow capabilities. Avoid duplicate decisions ownership. |
| `phoenix-a2a`, `phoenix-acp`, `phoenix-acp-macros`, `phoenix-gateway`, `phoenix-extensions` | `plugins/protocols/` | Protocol implementations are adapters; shared wire types/macros remain contracts/support crates. |
| `phoenix-tui`, `phoenix-tui-*`, `phoenix-palette`, `phoenix-ansi-escape`, `phoenix-terminal-detection`, `phoenix-localization`, `phoenix-agent-terminal-ui` | `plugins/desktop/` plus TUI host | Keep terminal rendering libraries shared; make optional panels/plugins only where lifecycle/settings are independent. Avoid two canonical palette/style implementations. |
| `phoenix-diagnostics`, `phoenix-file-search`, `phoenix-file-watcher`, `phoenix-tcp-tunnel`, `phoenix-vitals` | `plugins/diagnostics/` or platform support | Decide whether each is user-facing independent capability or internal support; do not duplicate file search across diagnostics and filesystem tools. |

### Compatibility, unfinished, and duplicate implementation audit list

1. **Known shims:** `phoenix-providers` → `phoenix-models`; `phoenix-model-catalog` → `phoenix-models`; `phoenix-cognition` → `phoenix-memory`; multiple security/keyring packages point into `phoenix-security`; `phoenix-persistence`, `phoenix-checkpoint`, `phoenix-continuity`, `phoenix-artifact`, and attachment code overlap the SurrealDB/storage consolidation; terminal UI packages may re-export or wrap `phoenix-tui`. Keep old package paths in `compat/` until all workspace and downstream users move.
2. **Brain-agent source port:** `phoenix-brain-agent` is a large separate package with its own model clients, agent loop, tools, browser, channels, document stack, and self-improvement code. It is the highest duplication risk. Do not register it as one super-plugin or merge it wholesale into canonical Phoenix crates. Inventory each module against existing owners, port only missing behavior behind Phoenix contracts, remove duplicate providers/storage/tool logic from the port, then archive or retire it under an explicit decision.
3. **Durable agent packages:** `phoenix-durable-core`, `phoenix-durable-storage`, `phoenix-durable-agent`, `phoenix-durable-env`, `phoenix-durable-ext`, `phoenix-durable-api`, and `phoenix-durable-plugin` should be treated as one integration family with one plugin entrypoint plus non-plugin support crates. Decide whether this is a supported alternative agent plugin or a test/experimental integration; avoid shipping parallel durable run stores where SurrealDB is authoritative.
4. **Graph ownership:** choose `phoenix-graph-engine` as the canonical engine only after confirming `phoenix-codegraph`, `phoenix-codeintel`, `phoenix-rag`, and `phoenix-agent-graph-store` have no unique behavior. Separate graph provider/indexing plugins from graph contracts and from memory record ownership.
5. **Security facades:** map each package's public APIs and consumers before consolidation; never remove OS-specific enforcement or secret-store implementations merely because names overlap.
6. **Tool overlap:** browser/computer, shell/unified-exec, filesystem/search/watch, office/documents, MCP servers/guidance, voice/multimodal each need an ownership table listing unique tools, schemas, permission gates, and API/UI routes before code moves.

No package should be declared “duplicate” solely from its name. Prove overlap by symbol and dependency inventory, identify unique behavior, and preserve compatibility with re-export crates until migration is demonstrated.

## 6. Target plugin contract and composition lifecycle

Each plugin package should have:

```text
crates/plugins/<domain>/<capability>/
├── Cargo.toml
├── phoenix-plugin.json            # declarative identity/config/capability metadata, where applicable
├── src/
│   ├── lib.rs                     # public plugin and exports
│   ├── plugin.rs                  # manifest + activate + reversible effects
│   ├── config.rs                  # serde-defaulted, validated settings
│   ├── service.rs                 # domain orchestration, no host globals
│   ├── api.rs                     # optional typed route contribution
│   ├── worker.rs                  # optional host-supervised task
│   └── tests/                     # lifecycle, contract, failure behavior
└── README.md                      # capability, grants, dependencies, limits
```

The native crate manifest and declarative package manifest have separate purposes. Linked Rust packages can implement `PhoenixPlugin`; registry package manifests are data-only and do not load native code. Never blur the two trust models.

Boot order:

1. Parse and validate one operator config; resolve secret references from the OS store.
2. Construct the host-owned SurrealDB connection and shared core providers once.
3. Resolve plugin profile/bundle/overlay composition and declared dependencies.
4. Validate plugin IDs, versions, config, capability grants, storage requirements, and seam provider uniqueness before activation.
5. Define host seams; mount providers before consumers in the validated dependency order.
6. Activate plugins; record all registrations/tasks/listeners/routes with reversible effects.
7. Fail startup or surface explicit degraded readiness when a required provider is missing. Optional plugin failure is visible and does not silently switch to another data source.
8. On shutdown, stop admission, cancel supervised tasks, drain requests, and unwind effects in reverse order within one deadline.

Composition target:

```text
empty composition
  → selected profile bundles (ordered)
  → profile entries
  → host defaults (explicit and inspectable)
  → operator overlays / CLI patches
  → dependency + seam + grant validation
  → activation plan
```

Hot reload is not part of the first migration. A later config reload may update safe settings and enable/disable only after the host can plan a reversible transition; native library hot-unload is out of scope. Third-party isolation requires a WASM or process ABI with capability handles, fuel/time/memory/output budgets, and conformance tests.

## 7. Capability seam map

| Seam | Definition owner | Provider plugin(s) | Consumers | Invariant |
|---|---|---|---|---|
| `models.adapter` | model contracts/router | OpenRouter, OpenAI-compatible, Anthropic, Ollama, local adapters | agent, memory, graph, proactive | capability preflight, bounded retries, durable usage, no secret disclosure |
| `storage.primary` | core storage contracts + host | SurrealDB only | all durable plugins | one datastore process owner; no hidden SQLite or second source of truth |
| `memory.backend` | memory contracts | SurrealDB memory provider | agent, API, cognitive workflows | owner-scoped retrieval and canonical records; vectors rebuildable |
| `tools.registry` | tool contracts | filesystem, shell, browser, MCP, etc. | agent runtime | schema→policy→approval→sandbox→bounded output; write-ahead invocation ledger |
| `sandbox.backend` | host security policy | Windows helper, Seatbelt, bubblewrap | shell/code/browser execution | fail closed where OS cannot enforce requested isolation |
| `agent.runtime` | agent run contract | Phoenix AgentRunner; optional alternative implementations | API, bot, workflows, subagents | durable run lifecycle, bounded steps, cancellation, attribution |
| `verifier` | acceptance/evidence contract | host-owned evidence collectors | agent close, Kanban worker, workflow | model prose and task payload never certify their own success |
| `scheduler.jobs` | scheduler contracts | durable scheduler | automation, proactive, cron, maintenance | atomic claims, at-most-once transitions, recoverable leases |
| `channels.transport` | channel contracts | Telegram, Discord, Slack, etc. | gateway/bot | mandatory allowlists, rate limits, pairing, delivery receipts |
| `api.routes` | API host | plugin route contributors | frontend/local clients | shared auth, CSRF, request bounds, loopback policy cannot be bypassed |
| `ui.contributions` | frontend host contract | plugin panels/routes | operator UI | validated capability metadata, no arbitrary remote script injection |

Only implement a seam where both contract and provider/consumer migrations can be completed and tested. A registry entry by itself is not evidence of swappability.

## 8. Staged migration plan

### Phase 0 — Freeze the inventory and establish the baseline

- Record current `main` commit, all worktrees, dirty state, workspace member list, dependency graph, public crate exports, plugin IDs, and actual host activation paths.
- Generate a crate catalog with `cargo metadata`: package, directory, feature flags, direct dependencies, binaries, plugin implementation, plugin ID, config section, API routes, DB repository families, and direct callers.
- Create symbol-level overlap maps for the known families: provider/catalog, storage compatibility crates, security facades, memory/cognition/brain/Letta, graph/RAG/codegraph, tool adapters, TUI, `phoenix-brain-agent`, and durable integration.
- Capture baseline gates per affected package and classify existing failing workspace checks separately from regressions.
- Do not mass-move files or merge crates in this phase.

**Exit:** every workspace package has exactly one provisional role and one owner; duplicates have evidence and a compatibility plan.

### Phase 1 — Define architecture guardrails and canonical ownership

- Add a machine-readable crate/plugin catalog (package name, role, canonical owner, plugin ID if any, allowed dependency layers, compatibility target).
- Expand `phoenix-arch-tests` to reject plugin→host reverse dependencies, plugin-to-plugin private-module imports, provider implementation dependencies from contracts/core, new direct DB clients outside storage, and known duplicate package owners.
- Define a stable plugin route/task/service registration API and seam version policy. Keep HTTP framework types out of domain contracts.
- Mark kernel/platform/host libraries as non-plugin categories and document why each is host-owned.
- Define settings ownership, capability grants, required/optional activation, startup readiness, and shutdown lifecycle rules.

**Exit:** CI can detect architectural drift before code moves.

### Phase 2 — Extract composition root from `phoenix-cli`

- Move the long `host_plugins` construction and duplicated service assembly into a host composition crate/module.
- Introduce explicit composition entries for every currently hard-wired plugin; preserve current default behavior initially.
- Ensure each activation is selected from typed config and represented in `/api/plugins`; remove duplicate manual constructors/registrations as discovered.
- Ensure disabled plugins do not open DB handles, start tasks, or register routes.
- Add startup tests for duplicate IDs, missing provider, dependency ordering, optional failure, and shutdown unwind.

**Exit:** the CLI knows process/config/listener concerns; plugin composition is declared in one place and inspectable.

### Phase 3 — Complete the storage and data ownership audit

- Reconcile the actual main `serve.rs` path with storage-plan and readiness docs. Current source requires `database.engine = surreal` and constructs one `SurrealRepositories`/owner-scoped `Store`; older migration-plan lines still say serve rejects Surreal. Correct status docs from code and fresh end-to-end evidence.
- Inventory every durable table and every SQLite API call across the workspace. Classify as active, derived/rebuildable, retired, or migration archive with one owning plugin/repository.
- Complete repository parity and route injection for all enabled durable subsystems; no feature may silently read/write a legacy SQLite store behind Surreal runtime.
- Put all tables, indexes, events, graph relation declarations, and versioned migrations in the central storage schema owner. Plugin schema contributions are reviewed and applied through that owner.
- Test owner isolation, restart recovery, lease fencing, migration idempotence, populated upgrades, backup/restore, and one-process datastore ownership.

**Exit:** runtime storage inventory has no unexplained active legacy DB path; all durable plugins have Surreal repository contracts and restart/restore evidence.

### Phase 4 — Migrate small, clear plugin seams first

Recommended order:

1. `models.adapter`: provider-neutral model contract; split provider adapters into distinct provider plugins; preserve usage accounting and secret boundary in host/model router.
2. `tools.registry`: central registration and invocation path; migrate filesystem and low-risk deterministic tools first.
3. `api.routes`: lifecycle-managed route contributions under host auth/middleware.
4. `scheduler.jobs`: providers contribute job definitions; scheduler retains atomic claims/leases.
5. `memory.backend`: domain contract and Surreal provider; preserve owner scope, retention and derived-vector rebuilds.
6. `verifier`: host-owned independent evidence providers used by agent completion and Kanban; no provider means no success transition.
7. `sandbox.backend`, `subagent.provider`, `channels.transport`, `ui.contributions` after grants, budgets, and policy inheritance are explicit.

Each seam migration converts definition/provider/consumer together, has a compatibility default only when safe, reports selected provider, and tests provider replacement with a contract suite.

**Exit:** at least two real provider swaps (models and one storage/tool/verifier seam) change behavior through composition rather than host `match` branches.

### Phase 5 — Canonicalize overlapping crate families

Apply the inventory's canonical-owner decisions in small batches. For each family:

1. Select one canonical implementation and document unique behavior retained from every package.
2. Move modules into that owner without changing behavior; keep old package names as thin re-export shims.
3. Migrate all in-repository dependencies and integration tests to the canonical package.
4. Validate the workspace dependency graph and public API compatibility.
5. Keep shims through at least one compatibility/release window; remove only in an explicitly authorized breaking release.

Priority: provider/catalog shims; cognition/memory; storage compatibility shims; graph/RAG; security facade duplication; TUI; brain-agent source port; durable integration. Do not turn all features into one mega-crate.

**Exit:** every public symbol has one source owner; shim crates contain re-exports only and have an owner/replacement/deprecation note.

### Phase 6 — Reorganize physical directories

- Move package directories into the target layout using `git mv`; do not rename Rust package identifiers in the same change.
- Update workspace member paths and `workspace.dependencies` paths mechanically; audit relative `include_str!`, build scripts, examples, scripts, docs, and Tauri paths.
- Preserve `CARGO_TARGET_DIR` and avoid touching Cargo profiles as a folder-organization step.
- Move only packages whose ownership is agreed. Keep any disputed or experimental crate in its current path until Phase 0 review resolves it.
- Keep a generated path map during transition so issue reports and developer tools can resolve old-to-new locations.

**Exit:** all packages build from the new layout with stable package IDs and no external path assumptions broken.

### Phase 7 — Close production gates per plugin

For each enabled plugin, publish a capability ledger entry and run its relevant crate tests, storage contract tests, lifecycle/rollback tests, API integration, frontend contract tests, and fault-injection cases. Release gates include:

- fresh install and populated upgrade against SurrealDB;
- backup and restore drill, process crash recovery, and owner isolation;
- frontend route and auth session E2E against a fresh local instance;
- tool approval/refusal, sandbox limitation behavior, cancellation, and timeout cases;
- model/provider failure, retry, usage accounting, and secret redaction;
- plugin disabled/required/missing provider and rollback behavior;
- loopback-only bind, auth defaults, request limits, graceful shutdown, and supervised restart;
- full workspace check/test/clippy on an idle shared build target, plus plugin-specific checks.

Do not mark production-ready based on compile success, unit tests alone, a prebuilt old binary, or state-only feature routes.

## 9. Directory migration policy

- Preserve package IDs and public crate names while moving folders; do not combine path reorganization, crate renames, API changes, and behavior changes in one change set.
- Keep one crate per independently versioned/configured/dependency-sensitive plugin. Use modules for internal subfeatures that do not need an independent lifecycle.
- Every plugin ID is globally unique, stable, namespaced (`phoenix.<domain>.<capability>`), and covered by a registry test.
- Every plugin has a declared owner, permissions/capabilities, config schema/version, dependency list, startup/readiness behavior, shutdown behavior, data ownership, and test matrix.
- New persistent fields use serde defaults; schema changes go through a versioned storage migration, not incidental plugin activation.
- Plugins do not own secret bytes, database process lifecycle, authorization, global rate limits, or OS sandbox policy.
- Keep “optional” truthful: a disabled plugin must not leave routes, tasks, provider calls, DB writes, or UI controls behind.
- No file deletion is required to obtain the target layout. Compatibility shims are the safe bridge; retirement is a later, explicit API decision.

## 10. First implementation batches after this plan is accepted

1. Generate `docs/CRATE_CATALOG.md` from Cargo metadata and annotate all manifests with role/owner without moving code.
2. Add a plugin registration inventory from the running `PluginHost` and compare it to `/api/plugins` and the source constructors.
3. Extract a single `phoenix-host-composition` library from CLI wiring, preserving behavior and adding composition tests.
4. Correct stale SurrealDB status docs based on current main runtime and route-level tests; audit remaining SQLite APIs before claiming cutover completeness.
5. Create a provider seam vertical slice for model adapters, starting with a deterministic mock provider plus one existing configured provider.
6. Decide canonical owners for `phoenix-brain-agent`, graph overlaps, and durable packages using the Phase 0 symbol inventory; then port only unique capabilities.
7. Move directories only after the catalog and architecture gates are accepted.

## 11. Source documents and code to consult

- `docs/PLUGIN_KERNEL_V2.md` — kernel implementation, omissions, proposed seam matrix.
- `docs/PLUGIN_REGISTRY.md` — declarative package registry and permissions model.
- `docs/PHOENIX_ARCHITECTURE.md` — existing runtime architecture.
- `docs/CAPABILITY_LEDGER.md`, `docs/PRODUCTION_READINESS.md`, `docs/KNOWN_ISSUES.md` — claim/status authorities; reconcile stale entries before release claims.
- `docs/PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md` and `docs/adr/ADR-012-surrealdb-primary-database.md` — storage migration and ownership.
- `HANDOFF_TO_NEXT_AGENT.md` — active implementation state and shared build/worktree practices.
- `crates/hosts/phoenix-cli/src/server/serve.rs` — current host composition and SurrealDB startup path.
- `crates/kernel/phoenix-plugin-sdk/`, `crates/kernel/phoenix-plugins/` — implemented kernel primitives.

### Source status note

The main branch runtime source inspected for this plan rejects non-loopback binds, requires `database.engine = surreal`, opens one `SurrealRepositories`, derives the `local` owner store, and passes a vector of built-in plugin instances to tooling/plugin-host construction. This is evidence of Surreal-backed server composition for those repositories, not proof that every feature family is fully cut over. The migration plan still contains older statements that the runtime rejects Surreal; reconcile these docs and inspect all durable callers before making a broad cutover claim.
