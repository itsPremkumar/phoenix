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

### DSH patterns adopted and Phoenix-specific refinements

The upstream DSH architecture and Cordis primer make the composition pattern concrete: services are published under stable context keys; plugins declare required services; typed event dispatch modes are part of the event contract; and registrations are reversible lifecycle effects. DSH also treats profiles and ordered bundles/patches as inspectable composition inputs. Phoenix should adopt those properties while keeping Rust trait contracts, compile-time dependency boundaries, centralized SurrealDB ownership, and the host-enforced safety model described above. This is an architectural reference, not a requirement to reproduce Cordis or its TypeScript package layout.

The following refinements make the target actionable and prevent “plugin” from becoming only a naming convention:

1. **Separate mountable capabilities from workspace crates.** A product capability is plugin-first when its runtime registration and ownership flow through the plugin host. Kernel, contract, storage, security, observability, and host crates remain ordinary packages unless they have a genuinely independent user-facing lifecycle. Avoid a facade plugin whose implementation still lives behind a host-owned constructor or `match` branch.
2. **Make service dependencies machine-checkable.** Each plugin declares the stable service keys and contract versions it requires and provides. The composition planner validates required dependencies, one-provider rules, compatibility, and cycles before activation. Optional dependencies must be explicit in the declaration and surfaced in readiness; they must not silently choose a fallback implementation.
3. **Specify events as public contracts.** Event names, payload types, durability, dispatch mode, ordering, cancellation, and failure behavior are documented and tested. Broadcast/observe events cannot approve an operation. Waterfall decision events fail closed when a required stage fails or intercepts without an affirmative result. Durable facts use `phoenix-events` or the owning SurrealDB repository; the in-process bus is not a persistence substitute.
4. **Treat registration as a transaction.** Route, tool, seam, listener, and task contributions are journaled as effects. Activation failure unwinds completed effects in reverse order; teardown stops admission and supervised tasks before removing registrations. Cleanup panics are isolated and reported, and startup readiness is published only after required activation succeeds.
5. **Make the boot tree reviewable.** A resolved composition report records profile, enabled plugin IDs, settings source/overlay precedence, dependencies, selected seam providers, grants, and activation order. Validate it before side effects, expose a safe diagnostic view, and never include secret values. Config alone cannot override code-enforced grants or safety limits.
6. **Keep code trust separate from package metadata.** Linked Rust plugins are trusted executable code in the Phoenix process. A declarative registry package can describe identity and requested permissions but cannot load native code or claim sandbox isolation. Any future WASM/process plugin ABI needs explicit capability handles, resource budgets, versioned contracts, and adversarial conformance coverage.
7. **Measure the real capability lifecycle.** Track declared, selected, validated, activated, ready, degraded, stopped, and failed states separately. A manifest or `/api/plugins` row is not proof that a feature is mounted, healthy, reachable from the frontend, or using the intended SurrealDB repository.

These refinements follow DSH's service/context, declared dependency, typed-event, reversible-effect, and inspectable-composition ideas, but strengthen startup validation, durable-state ownership, and safety for Phoenix's local Rust host. DSH currently describes itself as a rapidly iterating developer preview, so Phoenix should reuse the patterns rather than treat its implementation or compatibility guarantees as a production certification.

Phoenix already has kernel primitives in `phoenix-plugin-sdk` and `phoenix-plugins`: reversible effects, typed broadcast/waterfall/serial events, seams, and boot-time composition. The current plugin-kernel document records the material gap: core subsystems remain hard-wired, composition is partial, third-party package permissions are not OS-enforced, there is no hot reload, and no core subsystem has completed seam conversion. This plan treats those as migration work, not solved properties.

### DSH feature-granularity research and Phoenix interpretation

The upstream DSH package map and subsystem guides confirm that “everything is a plugin” includes the default agent loop and core services, and also separately mountable capabilities such as goals, scheduled follow-ups, workflows, guardrails, memory, skills, plans, subagents, jobs, shell, filesystem, web, and UI/API surfaces. The default loop is mounted explicitly in a profile and implements the public agent contract; extensions depend on the agent contract rather than on the concrete loop. DSH separates goal state/lifecycle from the same-session round driver and from commands/tools that control goals. Its `/loop` behavior is another composition: a `turn/end` listener schedules a follow-up through the public agent API. Memory needs a careful comparison: DSH documents memory as a provider-plus-tool extension pattern and offers external MCP memory examples; that is not evidence that DSH itself ships Phoenix's broader cognitive, tiered, graph, and sleep-time memory stack. Phoenix should use DSH's composition technique while defining its richer memory services and canonical record ownership from Phoenix's own capabilities.

Apply the same boundary principle in Phoenix, with these distinctions:

- **A product capability is a plugin; every source file is not.** Give a capability its own plugin identity when it needs an independent enable/disable choice, configuration, permissions, provider choice, lifecycle, or operator-visible readiness. Keep pure types, algorithms, and dependency-free helpers as library modules/crates when they have no independent lifecycle.
- **The default agent loop is itself a plugin capability.** Keep the stable agent/run contract in a provider-neutral contract crate. Mount the standard `AgentRunner` implementation through an `agents.loop` plugin in the normal profile. Alternative loop implementations can provide the same contract and be selected by composition; consumers must depend on the contract/service, not the concrete loop crate.
- **Goal management is its own capability boundary.** A `goals` plugin owns goal lifecycle and its repository contract integration. Proactive goal discrepancy detection consumes goal state and emits bounded signals; it must not become a second owner of goal records. Goal-round execution is a separate consumer/driver that uses the public agent and scheduler services, with explicit budgets, stop conditions, and approval policy.
- **Continuation/loop policies are opt-in plugins.** A generic repeat/follow-up plugin reacts to durable turn completion and schedules bounded follow-up work. Goal rounds, cron/scheduled prompts, retry policies, and workflow execution remain distinct policies or plugins rather than hidden branches inside the core loop. All continuation paths share host-enforced step, time, cost, cancellation, and autonomy limits.
- **Core services can be mandatory without being hard-wired.** Session history, prompt assembly, tool registry, model seam, and agent contract/loop may be required by a profile, but they should still have explicit plugin/service identities and a visible composition graph. Only the minimal plugin kernel/context, essential process safety, and dependency-free primitives are intrinsically below the plugin layer.
- **Choose package count by lifecycle, not by analogy alone.** DSH's package boundaries are evidence for where independent capabilities can live, not a requirement to create one Phoenix crate per helper or copy its technology. Keep Phoenix-specific host-enforced safety, SurrealDB ownership, and Rust compile-time contracts intact.

For Phoenix, the target tree and crate inventory must therefore show first-class loop, goal, and continuation ownership explicitly. Today, `phoenix-agent-runtime` contains the concrete agent loop, `phoenix-proactive` contains an in-memory goal tracker and goal-trigger logic, SurrealDB has goal repositories, and goal API handlers live under `phoenix-api`; this is a cross-layer split that needs an ownership/wiring decision before any directory move. The proposed owner is a `plugins/goals/core` capability for goal lifecycle, with repository access through the central storage seam; proactive logic and goal-round/continuation drivers consume that capability through contracts. This is a target proposal, not a claim that the current runtime is wired this way.

### Advanced capability catalog: plugin boundaries for Phoenix features

The existing workspace already contains substantial advanced capabilities. The target is to give each independently mountable capability a canonical plugin identity and service contract, not to flatten all those features into one `phoenix-superagent` plugin or split every algorithm into a separate plugin. Keep internal modules together when they share lifecycle, config, grants, and persistence ownership. Split at the boundary where an operator should be able to enable, replace, secure, observe, or test that capability independently.

| Phoenix capability family | Target plugin boundaries | Ownership and composition rule |
|---|---|---|
| **Super-agent/autopilot** | `superagent.coordinator`, `superagent.autopilot`, `superagent.council`, `superagent.swarm-bridge`, `superagent.integrations.*` | Coordinate goal intake, task decomposition, worker dispatch, review, and reporting. Delegate execution to the agent, workflow, workforce, and swarm services. Do not duplicate their run, lease, or roster state. External GitHub/Feishu/worktree integrations are separate adapters with their own grants and outbox/idempotency behavior. |
| **Proactive agent** | `proactive.engine`, `proactive.signal.*`, `proactive.delivery.*`, `proactive.learning.*` as needed | The engine owns tick orchestration and deterministic gates. Signal sources produce typed evidence; judgment, arbitration, trust, attention, anomaly, predictions, routines, and feedback remain separately testable modules unless they need independent config/lifecycle. Delivery channels are provider plugins. A shadow/observe mode cannot dispatch actions. |
| **Goals and autonomous continuation** | `goals.core`, `goals.tools`, `goals.commands`, `goals.round-driver`, `agents.continuation`, `schedule.*` | `goals.core` owns the canonical durable goal and lifecycle. Tool/UI/API adapters expose that service. Goal-round driver and generic repeat loop consume the agent contract and scheduler, enforce budgets/stop reasons, and never own duplicate goal state. Scheduled reminders are a separate capability from goal continuation. |
| **Graph engineering / GraphRAG** | `graph.engine`, `graph.ingest`, `graph.extraction.*`, `graph.resolution`, `graph.analysis`, `graph.search.*`, `graph.code-index`, `graph.api` where independently enabled | Keep a provider-neutral graph contract and one canonical graph repository/schema owner. Ingest/chunk/extract, entity resolution, temporal edges, PageRank/community analysis, local/global/drift/PPR/timeline search, and code-graph indexing are independently replaceable stages or plugins where provider/config/lifecycle differs. Search and extraction use model/embedder seams; query traces and provenance remain auditable. No duplicate graph source of truth in agent, proactive, or superagent crates. |
| **Advanced memory** | `memory.core`, `memory.retrieval.*`, `memory.cognition`, `memory.consolidation`, `memory.episodic`, `memory.semantic`, `memory.procedural`, `memory.prospective`, `memory.dreaming`, `memory.graph-adapter`, `memory.context` | One memory contract defines owner-scoped write/read/forget, provenance, retention, and retrieval. Distinct memory strategies (working/context, episodic, semantic, procedural, prospective), consolidation/decay/forgetting, cognitive retrieval (zettel/stream/Hippo/bandit), reflection/dreaming, and graph-backed retrieval compose through it. Do not store the same fact as separate canonical records in Letta, brain, cognition, GraphRAG, or proactive. Derived embeddings/indexes are rebuildable; SurrealDB records stay authoritative. |
| **Agent context and learning** | `context.assembly`, `context.compaction`, `learning.experience`, `learning.skill-evolution`, `learning.harness-evolution`, `learning.epistemic`, `learning.research` | Context assembly, compaction, durable experience, skill promotion, harness optimization, belief management, and research are separate capabilities. Each consumes session/run and memory contracts. Learned or generated artifacts remain proposals until governance approval and reversible application. |
| **Delegation and collective execution** | `delegation.subagents`, `delegation.fleet`, `delegation.workforce`, `delegation.swarm`, `delegation.workflow.*`, `work.kanban`, `work.company` | Child runs, supervision, rosters/councils, fenced worker leases, workflow strategies, boards, and organization surfaces own distinct state and lifecycle. Compose through durable run IDs, task IDs, lease contracts, and explicit authorization; do not merge these into the super-agent coordinator. |
| **Tools and execution** | `tools.<capability>` per independently granted tool family; `execution.sandbox.*`; `tools.mcp-server.<id>` | Filesystem, shell, browser, computer, documents, code, multimodal, voice, and MCP tools register through the central tool/policy path. The plugin owns schemas and domain behavior; the host owns approval, sandbox, egress, invocation ledger, and output bounds. Each MCP server receives only declared capabilities. |
| **Governance and feedback** | `governance.approvals`, `governance.audit`, `governance.decisions`, `governance.evaluation`, `feedback.capture` | Keep enforcement authority in host security. Plugins can provide policy inputs, audit views, evaluation, and feedback capture but cannot self-approve, promote, or bypass the host. |
| **Surfaces and integrations** | `api.*`, `ui.*`, `channels.*`, `protocols.*` adapters | Frontend, API routes, Telegram/Discord/Slack, A2A/ACP, and local surfaces contribute adapters to canonical capability services. Surface adapters do not become alternate domain owners or storage paths. |

The `*` notation means a family of plugin IDs, not a wildcard loader. Plugin IDs are explicit, reviewed, and stable. For example, only create a separate `memory.dreaming` plugin if dreaming can be independently configured/disabled and its task lifecycle is supervised; otherwise keep the implementation as a module registered by `memory.core`. Every plugin in the catalog has a contract, but foundational helper crates and internal algorithms need not implement `PhoenixPlugin` themselves.

**Current ownership audit required:** Phoenix currently has overlapping memory implementations under `phoenix-memory` (including cognition, Letta/dreaming, brain, and retrieval modules), memory-like structures in `phoenix-superagent`, a graph engine containing GraphRAG/codegraph/codeintel/agent-graph modules, goal records in SurrealDB plus an in-memory proactive goal tracker, and separate self-evolution/learning crates. Before moving code, build a symbol-and-record ownership matrix for each domain: canonical record/table, write owner, read consumers, plugin IDs, model/embedder seam, routes/tools, config, and compatibility adapter. The intended consolidation is ownership by contract and service first, physical source movement later.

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
│   │   ├── phoenix-security/             # canonical secfnourity facade/fmodules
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
│   │   ├── runtime/                       # agent/run contracts and shared runtime support
│   │   ├── loop/                          # default replaceable AgentRunner plugin
│   │   ├── continuation/                  # bounded follow-up/repeat policy plugin(s)
│   │   ├── planning/                      # optional planner/strategy providers
│   │   ├── verification/                  # acceptance/evidence verifier providers
│   │   └── context/                       # context assembly/window archive capability
│   ├── goals/
│   │   ├── core/                          # canonical goal lifecycle and repository consumer
│   │   ├── rounds/                        # bounded goal-driven agent rounds
│   │   └── integrations/                  # proactive/scheduler/API adapters, if independently needed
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
│   │   ├── core/                          # canonical memory contract/service and policy
│   │   ├── retrieval/                     # hybrid, zettelkasten, stream, Hippo/PPR strategies
│   │   ├── cognition/                     # typed cognitive-memory workflows
│   │   ├── lifecycle/                     # consolidation, decay, forgetting, reflection
│   │   ├── tiers/                         # working, episodic, semantic, procedural, prospective
│   │   ├── dreaming/                      # optional sleep-time consolidation capability
│   │   ├── journal/                       # durable journal / message history capability
│   │   └── graph/                         # GraphRAG, temporal graph, and code graph capabilities
│   ├── proactive/
│   │   ├── engine/                        # signal → gate → judge → arbitrate → deliver → learn
│   │   └── notifications/                 # notification delivery provider(s)
│   ├── superagent/
│   │   ├── coordinator/                   # goal intake, decomposition, dispatch, review
│   │   ├── autopilot/                     # bounded autonomous operating policy
│   │   └── integrations/                  # GitHub, worktree, and channel adapters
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
| `phoenix-agent`, `phoenix-agent-runtime`, `phoenix-agent-engine`, `phoenix-agent-sdk`, `phoenix-agent-types`, `phoenix-agent-ai`, `phoenix-sdk-types`, `phoenix-context-management`, `phoenix-checkpoint`, `phoenix-json-repair`, `phoenix-agent-telemetry`, `phoenix-agent-eye`, `phoenix-rig-agent` | `plugins/agents/loop/`, `plugins/agents/runtime/`, and `contracts/agents/` | Make the default agent loop an explicitly mounted, replaceable plugin implementing the stable agent/run contract. Consumers depend on the contract, not the concrete loop. Keep checkpoint/context contracts distinct from storage implementation; audit overlapping facades before migration. |
| `phoenix-tools`, `phoenix-filesystem`, `phoenix-file-search`, `phoenix-file-watcher`, `phoenix-bash`, `phoenix-unified-exec`, `phoenix-code-mode`, `phoenix-apply-patch`, `phoenix-computer`, `phoenix-browser`, `phoenix-office`, `phoenix-documents`, `phoenix-python`, `phoenix-voice`, `phoenix-multimodal`, `phoenix-mcp`, `phoenix-mcp-servers`, `phoenix-mcp-guidance`, `phoenix-direct-tool-timing`, `phoenix-command-analysis`, `phoenix-terminal-*` | `plugins/tools/` | Split by independent operator capability. All tool invocations still pass the central schema→policy→approval→sandbox→bounded-output path. MCP server/tools do not get ambient filesystem/network authority. |
| `phoenix-memory`, `phoenix-cognition`, `phoenix-brain`, `phoenix-letta`, `phoenix-journal`, `phoenix-message-history`, `phoenix-attachment-store`, `phoenix-rag`, `phoenix-graph-engine`, `phoenix-codegraph`, `phoenix-codeintel`, `phoenix-agent-graph-store` | `plugins/memory/{core,retrieval,cognition,lifecycle,tiers,dreaming,journal,graph}/` plus `contracts/memory/` | Audit `phoenix-memory`'s core/router, retrieval, context, cognition, Letta, brain, and maintenance modules against package-level lifecycle needs. Treat working/episodic/semantic/procedural/prospective memory, zettelkasten/stream/Hippo retrieval, consolidation/decay/forgetting, reflection/dreaming, and GraphRAG as explicit capability boundaries where independent configuration/lifecycle justifies them. `phoenix-cognition` and other shims remain compatibility packages until migration. Reconcile graph/codegraph/codeintel/agent-graph overlap. Records are canonical; vectors/indexes are rebuildable derivatives; blobs stay outside SurrealDB with checksummed metadata. |
| `phoenix-proactive`, `phoenix-vitals`, `phoenix-notify`, `phoenix-superagent`, `phoenix-bot` | `plugins/proactive/`, `plugins/superagent/`, `plugins/delegation/`, `plugins/diagnostics/` | Give proactive engine and superagent coordination separate plugin identities and contracts. Keep signal sources, gates, judgment, attention/arbitration, trust/feedback, anomaly/prediction/routine learning and delivery behavior independently testable; split into plugins only when independently composed. Superagent consumes goals, agents, workflows, workforce/swarm, Kanban, graph and memory services. Proactive goal checks consume canonical goals and do not own duplicate records. Define proposal→ticket→assignment→run→verification→feedback with durable IDs and host-enforced budgets. |
| `phoenix-graph-engine`, `phoenix-rag`, `phoenix-codegraph`, `phoenix-codeintel`, `phoenix-agent-graph-store` | `plugins/memory/graph/` and `plugins/agents/code-intelligence/` plus graph contracts | Assign one canonical graph record/repository owner. Separate ingest/extraction, entity resolution, temporal graph updates, graph analysis, retrieval modes, and code indexing behind contracts where lifecycle/provider replacement requires it. Search modes and code graph can be separate plugins; shared graph algorithms may remain support crates. Keep audit traces, provenance, and rebuildable index state. |
| Goal APIs, `phoenix-agent-types` goal contracts, SurrealDB goal repositories, `phoenix-proactive` goal tracker, `phoenix-brain-agent` goal subsystem | `plugins/goals/` plus `contracts/goals/` | Audit and converge current cross-layer goal behavior under one lifecycle owner. Keep SurrealQL in the central storage crate; goal rounds and proactive checks are consumers. Preserve compatibility adapters until API and persisted-record migration is verified. |
| `phoenix-kanban`, `phoenix-projects`, `phoenix-messages`, `phoenix-company`, `phoenix-groupchat` | `plugins/work/` | Each gets distinct plugin identity where it can be enabled independently; share typed work/message contracts and repositories, not copied service implementations. |
| `phoenix-subagents`, `phoenix-swarm`, `phoenix-swarms`, `phoenix-fleet`, `phoenix-workforce`, `phoenix-orchestrator`, `phoenix-concurrency`, `phoenix-decisions` | `plugins/delegation/` and `plugins/governance/` | Separate bounded child-run lifecycle, worker leases, workflow strategies, roster/council routing, and decision audit. Keep one routing authority and one lease authority per resource. |
| `phoenix-scheduler`, `phoenix-automations`, `phoenix-cron`, `phoenix-workflow`, `phoenix-workflow-js`, `phoenix-pipeline`, `phoenix-lane`, `phoenix-recipes` | `plugins/scheduling/` | Scheduler owns durable claim/lease semantics; trigger and workflow plugins supply definitions/execution plans but cannot weaken at-most-once guarantees. |
| `phoenix-channels`, `phoenix-gateway`, `phoenix-roaming` | `plugins/channels/` and `plugins/protocols/` | Platform adapters become distinct plugins with mandatory allowlists, pairing, rate limits, and outbound receipts. `phoenix-brain-agent` has duplicated channel implementations; do not activate them until consolidated and reviewed. |
| `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-learning`, `phoenix-harness`, `phoenix-epistemic`, `phoenix-research`, `phoenix-brain` | `plugins/learning/` | Share evidence, lineage, and promotion contracts. Self-modification never gains implicit execution or promotion authority. |
| `phoenix-governance`, `phoenix-evals`, `phoenix-decisions`, `phoenix-hooks`, `phoenix-vitals` | `plugins/governance/` and `plugins/diagnostics/` | Keep policy enforcement in host security; optional plugins provide audit/evaluation/UI/workflow capabilities. Avoid duplicate decisions ownership. |
| `phoenix-a2a`, `phoenix-acp`, `phoenix-acp-macros`, `phoenix-gateway`, `phoenix-extensions` | `plugins/protocols/` | Protocol implementations are adapters; shared wire types/macros remain contracts/support crates. |
| `phoenix-tui`, `phoenix-tui-*`, `phoenix-palette`, `phoenix-ansi-escape`, `phoenix-terminal-detection`, `phoenix-localization`, `phoenix-agent-terminal-ui` | `plugins/desktop/` plus CLI host adapter | Keep `phoenix-agent-terminal-ui` as the interactive agent UI and `phoenix-tui` as shared presentation support. The CLI owns startup/command dispatch and connects through an adapter; keep compatibility crates forwarding until callers migrate. Compare palette/theme APIs before consolidating; do not merge UI with process/PTY execution. |
| `phoenix-diagnostics`, `phoenix-file-search`, `phoenix-file-watcher`, `phoenix-tcp-tunnel`, `phoenix-vitals` | `plugins/diagnostics/` or platform support | Decide whether each is user-facing independent capability or internal support; do not duplicate file search across diagnostics and filesystem tools. |

### CLI and terminal UI consolidation plan

This is a staged, feature-preserving migration proposal based on the current
checkout. It does not claim the CLI and agent TUI are already unified.

#### Current boundaries and migration constraints

- `phoenix-cli` is the host entry point. `phoenix tui` is currently a no-argument
  command dispatched from the CLI, while its implementation lives at
  `crates/hosts/phoenix-cli/src/server/tui.rs`. Keep the command name, no-argument
  contract, help behavior, and exit behavior stable.
- `phoenix-agent-terminal-ui` is the feature-rich interactive agent UI and has
  daemon and direct transport modules. It should not depend on CLI or server
  internals. The CLI should provide runtime composition through a narrow
  adapter under its command surface (for example `src/tui_adapter.rs`), not
  under `server/`.
- `phoenix-tui` is shared terminal presentation support: palette/style,
  rendering, permission UI, session picker, usage overlay, terminal detection,
  and related helpers. Reuse shared components where behavior matches; keep
  agent-specific screens and interactions in the agent UI.
- `phoenix-unified-exec` is a process/PTY execution backend used by
  `phoenix-tools`; it is not a UI crate and must not be folded into CLI/TUI.
  Interactive UI consumes tool/run events through the runtime interface while
  execution remains under the existing policy, approval, sandbox, and bounded
  output path.
- The CLI currently declares Ratatui 0.29 and Crossterm 0.28; the desktop UI
  crates use Ratatui 0.30 and Crossterm 0.29. Record and test the selected crate
  boundary/version alignment. Do not downgrade the desktop crates to preserve
  the CLI's standalone UI implementation.
- Theme code exists in three places: the CLI's six-role theme,
  `phoenix-agent-terminal-ui`'s product theme, and `phoenix-tui`'s style/palette
  APIs. Compare actual semantics before consolidating. `phoenix-tui` exposes
  palette theme data (including `UiTheme`); do not assume a
  `phoenix_tui::style::Theme` type exists. Preserve product-specific behavior
  through explicit mapping or extension.
- Preserve the CLI TUI's `orchestrator.tui.theme` and
  `orchestrator.tui.keymap` behavior and dotenv loading. The current TUI uses
  `Config::load().unwrap_or_default()`; explicitly decide whether to preserve
  that fallback or change it as a separately reviewed behavior change.
- Verify approvals end to end. The CLI TUI constructs an `AgentRunner` with the
  guardian reviewer and records operator decisions through the store. The
  adapter must preserve the same authorization, policy, audit, and failure
  behavior as other execution paths; a matching prompt alone is not proof.
- Treat terminal restoration as safety-critical. Verify normal exit, returned
  errors, panic, suspend, and resume for both implementations before switching
  the command. Do not assume a restore call after the event loop covers panic.

#### Staged migration

1. **Inventory parity.** List commands, interactions, config, approval,
   session, model, usage, diff, status, terminal lifecycle, and error behavior
   from both UIs. Record which implementation owns each and identify callers
   and tests before moving code.
2. **Define the adapter contract.** Specify session start/resume, message
   submission, assistant/tool event streaming, cancellation, model changes,
   approvals, session metadata, usage, diffs, and status. Keep server startup
   and runtime construction in the host; keep presentation in the UI.
3. **Harden lifecycle and approval paths.** Add or confirm parity tests for
   terminal restoration, suspend/resume, approval decisions, policy errors,
   and cancellation before routing users to the new path.
4. **Migrate incrementally.** Keep the existing CLI implementation available
   while the agent TUI adapter adopts behavior in this order: terminal setup;
   conversation and streaming; tool events; approvals; cancellation; model and
   session behavior; slash commands and usage; diffs and status; error/resize
   handling. Add focused tests per feature.
5. **Unify shared presentation.** Compare the CLI and agent themes against
   `phoenix-tui` palette roles and `UiTheme`; share only common primitives and
   retain agent-specific theme options. Align terminal library versions at
   intentional crate boundaries and test the backend used by each UI.
6. **Switch the command after parity.** Route the existing no-argument
   `phoenix tui` command through the CLI adapter only after checklist coverage
   and tests show the current behavior is preserved. Keep a forwarding API if
   callers still use the old implementation.
7. **Migrate compatibility callers separately.** Keep `phoenix-tui-*` shims
   under `compat/` during this task. Move callers to `phoenix-tui` only after
   inventory; retire shims in a later, separately scoped change.

#### Acceptance gates

- The no-argument `phoenix tui` command, help, errors, and exit behavior remain
  compatible.
- Every inventoried TUI feature is present and tested on the canonical agent
  UI path; no feature is removed based on name or apparent overlap alone.
- Configuration and dotenv behavior, session persistence, streaming,
  cancellation, approvals, and policy enforcement are verified through the
  real runtime adapter.
- Terminal restoration passes normal, error, panic, suspend, and resume paths.
- `phoenix-unified-exec` remains in the execution/tool path, and compatibility
  crate callers continue to work during migration.
- Targeted crate checks, headless UI tests, adapter tests, and a manual CLI TUI
  smoke run pass. A successful build alone does not prove runtime parity.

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

1. `agent.loop`: publish the stable agent/run contract and mount the existing default loop as a required plugin in the standard profile; prove consumers can use the contract without importing loop internals.
2. `models.adapter`: provider-neutral model contract; split provider adapters into distinct provider plugins; preserve usage accounting and secret boundary in host/model router.
3. `tools.registry`: central registration and invocation path; migrate filesystem and low-risk deterministic tools first.
4. `api.routes`: lifecycle-managed route contributions under host auth/middleware.
5. `goals.core`: establish one durable goal owner and typed contract; migrate API and proactive goal consumers without duplicating the SurrealDB goal repository.
6. `scheduler.jobs` and `agents.continuation`: providers contribute job definitions and bounded follow-up policies; scheduler retains atomic claims/leases and the host enforces run budgets.
7. `memory.backend`: domain contract and Surreal provider; preserve owner scope, retention and derived-vector rebuilds.
8. `verifier`: host-owned independent evidence providers used by agent completion and Kanban; no provider means no success transition.
9. `sandbox.backend`, `subagent.provider`, `channels.transport`, `ui.contributions` after grants, budgets, and policy inheritance are explicit.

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

### Additional implementation gates

- Establish one canonical plugin identity record across the linked Rust plugin manifest, operator composition config, host registry, API status, and frontend representation. Validate that identity and declared contract versions agree; do not duplicate mutable identity fields in several hand-maintained catalogs.
- Define activation and shutdown state transitions, including timeout, cancellation, partial activation rollback, degraded optional dependency, and restart recovery behavior. Add lifecycle tests against the host, not just unit tests of a plugin's `activate` method.
- Give each plugin contribution a stable owner ID and disposer handle. Reject duplicate route/tool/seam registrations unless the contract explicitly defines ordered composition. Ensure a plugin cannot remove another plugin's contribution.
- Treat routes and UI contributions as separate adapters to the same capability contract. The API host owns authentication and request policy; the frontend verifies the active capability and handles unavailable/disabled states without implying that backend registration alone proves end-to-end wiring.
- For each persistent capability, record the owning plugin, repository family, schema/migration version, tenant or owner scope, retention policy, and rebuild procedure for derived data. Schema rollout stays coordinated by the central SurrealDB owner and must be restart-safe.
- Require observability correlation across plugin ID, activation generation, request/run ID, and durable event or record ID. Bound labels and payloads, redact secrets, and expose activation failures with actionable reasons without revealing stored credentials or raw arguments.
- Define compatibility policy for plugin IDs, service keys, event payloads, settings, and persisted records separately. A compatible crate API does not by itself guarantee stored-data or plugin-contract compatibility.
- Add a provider replacement proof to each seam's acceptance criteria: boot two test compositions with different providers and show that the consumer's behavior changes solely through the declared seam while authorization, persistence, and safety checks remain active.

### Architecture improvements to lock before crate moves

Treat the following as design decisions and acceptance criteria for the composition and seam work. They refine the target architecture without requiring deletion, crate merging, or immediate directory moves.

1. **Minimal plugin contract.** Define a versioned plugin descriptor with a stable ID and plugin version; owner; declared required and optional dependencies; provided and consumed service keys with contract versions; requested capabilities; config schema/version; storage ownership references; and readiness/shutdown semantics. Keep runtime implementation in Rust and ensure the descriptor is validated against it at startup.
2. **Explicit activation failure policy.** Mark each selected plugin as required or optional in the resolved composition. Required plugin or required dependency failures abort startup and unwind already activated plugins. Optional failures may produce degraded readiness only when consumers declare that degraded mode is supported. Record the failure reason; never silently substitute a provider. Specify timeouts, cancellation, partial activation rollback, task draining, and reverse-order cleanup.
3. **One generated metadata source.** Treat validated plugin declarations and the resolved composition as the source for host registry output, `/api/plugins` status, diagnostics, and frontend capability metadata. Generate or derive these views rather than maintaining independent mutable plugin catalogs. Include lifecycle state and safe failure details, but exclude credentials and sensitive config values.
4. **Host-enforced resource limits.** Specify bounded task count and concurrency, startup and operation timeouts, memory/output limits where enforceable, and shutdown deadlines. Enforce limits in the host APIs that plugins use; configuration and model output cannot raise a hard-coded ceiling. State clearly that in-process Rust code is trusted code and these limits do not provide OS isolation.
5. **End-to-end wiring evidence.** For each user-visible capability, trace and verify the complete path from frontend action/state through authenticated API and plugin service to the owning SurrealDB repository, then back through response/error handling and frontend state. Include authorization/owner scope, disabled or degraded state, and a relevant failure path. A registered route, compiled crate, or plugin status row alone does not satisfy this gate.
6. **Separate compatibility rules.** Version plugin identity, service keys, event contracts, config schemas, and persisted records independently. Define what constitutes a compatible change, how old configs and records are read, and how migrations are applied before enabling a new plugin version. Preserve crate names and public APIs during folder moves; compatibility shims remain until consumers and supported downstream users are accounted for.

**Move gate:** do not begin bulk crate directory moves until the plugin contract and activation policy are specified, metadata views have a single derivation path, host resource limits are documented, and at least one vertical slice demonstrates the end-to-end evidence and compatibility rules. This gate is about proving the architecture path; it does not block small additive implementation work or targeted ownership fixes.

## 11. Source documents and code to consult

- DeepSeek Harness upstream: [architecture](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/architecture.md), [package catalog](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/README.md), [core/agent-loop subsystem](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/subsystems/core.md), [goal package group](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/goal/README.md), and [extension cookbook](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/cookbook/extension-cookbook.md). These are architectural references; verify upstream changes before relying on implementation details.
- DSH memory integration reference: [MCP memory guide](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/mcp-memory.md). This illustrates the provider/tool extension path; it is not a claim that Phoenix's memory features exist in DSH core.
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
