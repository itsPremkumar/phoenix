# Phoenix Crate Consolidation Plan — 160 crates → plugin-first subsystems

**Goal:** merge every duplicate / overlapping crate family into **one crate per
subsystem**, keeping **every feature**, and expose each merged subsystem as a
**plugin behind a capability seam** — the DeepSeek-Harness (Cordis) model:
*every part of the product is a plugin, registrations are reversible effects,
and a swappable capability has a definition, a provider and consumers.*

**Rules (bind every merge):**

1. **Nothing is deleted.** A merge moves modules; every public type, route,
   tool, test and behavior survives. Where two crates implement the same idea
   differently, keep both implementations behind a trait and mark the loser
   `#[deprecated]` until its callers move — never a silent drop.
2. **Additive serde.** All fields moved across crates keep their wire names;
   any new field gets `#[serde(default)]`.
3. **One seam per subsystem.** After merging, the subsystem registers through
   `phoenix-plugin-sdk` (effects + events + seams) exactly like
   `phoenix.proactive.core` does today. The crate becomes the *provider*; the
   seam definition stays host-owned in `phoenix-core`.
4. **Tests move with their crate.** A merged crate must carry 100% of the
   union of its members' tests, green, before the old crates are emptied into
   shims.
5. **Shims first, deletion last.** Old crate names become thin re-export
   shims (`pub use phoenix_<target> as _;`) so nothing breaks; shims are
   retired only after a full-workspace cycle proves zero external callers.
6. **Status honesty.** Merges are recorded in `docs/CAPABILITY_LEDGER.md` — a
   moved feature is not a finished feature.

Estimated end state: **~160 crates → ~38 crates**, organized as 14 subsystem
plugins + foundations + surfaces. No feature count changes.

---

## Merge Group 1 — Multi-agent orchestration (swarm universe)

The biggest duplication in the repo. Five crates each own a piece of "many
agents working together", plus an orchestrator with a second lease system and
a second workflow compiler.

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-swarm` | worker identity (`IdentityService`), **fenced reclaim-safe leases** (`LeaseState`, fencing tokens), typed peer messaging, shared blackboard, plan proposals, `TrustClass`, operator telemetry, audited API, SQLite/SurrealDB store parity |
| `phoenix-swarms` | kyegomez/swarms port: `SwarmAgent`, `Conversation`, handoffs, hierarchical / sequential / concurrent / graph workflows, routers, transforms, per-swarm memory, channels |
| `phoenix-fleet` | `SubagentBatch`, `SupervisionNode`, restart strategies, batches router |
| `phoenix-workforce` | rosters, councils, war rooms, `RegisterWorkerRequest` / `WorkerSpec` registration |
| `phoenix-company` | company/employee/figure simulation, blueprints, APEX control plane, releases |
| `phoenix-subagents` | `SubagentRuntime` (create, route, authorize, execute, monitor, verify, collect, resume, cancel, close), budgets, lineage, presets, spawn, recovery, roles, advanced features |
| `phoenix-orchestrator` | durable task claims/leases, acceptance/collaboration primitives (`Chief`, `GuardianDecision`, `ExecutionMode`), **flow DSL compiler** (`a -> b, c -> d`), route-aware plan graph analysis, routing decisions + model arbitration |

**Merge target: `phoenix-swarm`** (module layout: `identity/`, `lease/`,
`messaging/`, `blackboard/`, `workflows/` ← swarms, `batches/` ← fleet,
`roster/` + `councils/` + `war_room/` ← workforce, `company/` ← company,
`subagents/` ← subagents, `flow/` + `graph/` ← orchestrator flow+analysis,
`claims/` ← orchestrator claims).

- Lease/claim systems: **phoenix-swarm leases are canonical** (fencing is the
  stronger primitive); orchestrator's claims become an adapter over them.
- Delegation runtime: **phoenix-subagents' `SubagentRuntime` is canonical**;
  `delegate_to_<bot>` / `transfer_to_<bot>` / `spawn_subagent_to_<name>` and
  fleet batches route through it.
- Workflow engines: **all four survive as pluggable strategies** behind one
  `WorkflowStrategy` trait — `hierarchical`, `sequential`, `concurrent`,
  `graph` (swarms), goal-DAG + flow-DSL (orchestrator), batch (fleet).
- Overlap with Group 11 (workflow/scheduler) is resolved here: the *strategy
  definitions* live in `phoenix-swarm::workflows`; the *durable execution* of
  a plan lives in the scheduler group.

**Seam:** `swarm.orchestration` (provider: swarm; consumers: agent, bot,
proactive dispatch). Definition owner: `phoenix-core`.

---

## Merge Group 2 — Messaging & channels

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-message-types` | shared message type definitions |
| `phoenix-messages` | message domain logic |
| `phoenix-message-history` | conversation history store |
| `phoenix-channels` | Telegram / Discord / Slack adapters, relay, router, **governor** (rate limits), **mandatory allowlists with silent drop**, `OutboundMessage`, `DeliveryReceipt` |
| `phoenix-notify` | typed notification payloads, delivery-method/category gate, attention (focus) rules, sounds |
| `phoenix-groupchat` | multi-participant group conversations |

**Merge target: `phoenix-messaging`** (`types/`, `history/`, `channels/`,
`adapters/{telegram,discord,slack}`, `notify/`, `groupchat/`, `outbox/`).
The super-agent outbox (per-ticket ordering, drop-reason codes, dedup) lands
here as `outbox/` — it is the same problem as `DeliveryReceipt`.

**Seam:** `messaging.transport` (adapters become swappable providers; dsh-style
sources mount beside them).

---

## Merge Group 3 — Persistence & durability

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-storage-surrealdb` | **the** SurrealDB schema + typed repositories (threads, messages, runs, events, tasks, goals, memory, swarm, graph, proactive, kanban, …), migration importer, `legacy_row` archive |
| `phoenix-persistence` | generic persistence helpers |
| `phoenix-continuity` | session continuity across restarts |
| `phoenix-attachment-store` | attachment bytes/metadata, checksums |
| `phoenix-artifact` | artifact records + blob lifecycle |
| `phoenix-checkpoint` | run/task checkpoints, versioned snapshots |

**Merge target: `phoenix-storage-surrealdb` stays the single store crate.**
Members fold in as modules (`attachments/`, `artifacts/`, `checkpoints/`,
`continuity/`). Blob bytes stay in app-managed directories; only metadata
moves. This is also the *enforcement point* for the "SurrealDB is the only
database" law.

**Seam:** `storage.primary` (already proposed in `docs/PLUGIN_KERNEL_V2.md` §7).

---

## Merge Group 4 — Agent core

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-agent` | `AgentRunner` loop, tool-call sequencing, context-window archive + lineage, run events |
| `phoenix-agent-runtime` | session runtime, recovery, resume semantics |
| `phoenix-agent-engine` | engine wiring / composition |
| `phoenix-agent-types` | shared agent types |
| `phoenix-agent-sdk` | SDK facade for embedding agents |
| `phoenix-agent-ai` | AI-facing helpers |
| `phoenix-agent-telemetry` | per-run telemetry |
| `phoenix-context-management` | compaction, budgets, archive reads |
| `phoenix-superagent` | autopilot, a2a glue, graph, evolution, memory, outbox, prompts, router — the "superagent" vertical that re-composes other crates |
| `phoenix-rig-agent` | rig-research-derived agent patterns |
| `phoenix-brain` / `phoenix-brain-agent` | durable brain files, brain tools, safety |
| `phoenix-letta` | Letta-style layer: memory constraints, dreaming/sleep-time compute, subagent presets, mods, search |
| `phoenix-cognition` | zettelkasten retrieval, blackboard coordination, streams |
| `phoenix-agent-eye` | screen/vision observation |
| `phoenix-agent-graph-store` | agent-side graph store |

**Merge target: `phoenix-agent`** (core loop + runtime + engine + types + sdk +
telemetry as one vertical). Two splits to respect:

- `superagent`'s autopilot/outbox/graph/evolution slices migrate to their
  canonical homes (proactive, messaging, graph-engine, evolution) — it was the
  composition crate; after consolidation its *unique* glue stays as
  `phoenix-agent::superagent`.
- `letta`, `cognition`, `brain` → `phoenix-memory` (Group 8) — they are memory
  systems, not the loop. `agent-eye` → multimodal (Group 6). `agent-graph-store`
  → graph engine (Group 7).

**Seam:** `agent.loop` (the runner itself becomes replaceable — the deepest
seam; migrate last).

---

## Merge Group 5 — Proactive, supervision & operations

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-proactive` | six-layer proactive engine, 32 trigger families, gates, mandates, trust ladder, attention, arbitration, insights, routines, anomaly, predictor, goals, evals, cards/inbox, plugin + HTTP v1/v2 |
| `phoenix-supervisor` | always-on service: supervision, self-healing, registration, jittered-backoff restarts, `HealthProbe`, `CrashLoop`, `RecoveryAction`, journal, logs, process mgmt |
| `phoenix-vitals` | system/resource vitals |
| `phoenix-diagnostics` | diagnostics + doctor surfaces |
| `phoenix-events` | durable event log (monotonic cursor, gap reports, admission/redaction) |

**Merge target: `phoenix-proactive` absorbs `supervisor` + `vitals` +
`diagnostics` as `supervision/`, `vitals/`, `diagnostics/` modules**
(one "always-on operations" subsystem). **`phoenix-events` stays its own
crate** — it is the durable log under everything, including the kernel's rule
that live bus ≠ durable log.

**Seams:** `proactive.engine`, `supervisor.health`.

---

## Merge Group 6 — Tools, execution & computer use

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-tools` | typed tool registry, schema validation, risk classes, approval policy |
| `phoenix-skills` | SKILL.md parsing/validation/install |
| `phoenix-mcp` | MCP client/transports |
| `phoenix-mcp-servers` | built-in MCP servers |
| `phoenix-mcp-guidance` | MCP usage guidance |
| `phoenix-code-mode` | code-as-action execution |
| `phoenix-apply-patch` | patch application tool |
| `phoenix-command-analysis` | command risk analysis |
| `phoenix-unified-exec` | unified process execution |
| `phoenix-bash` | shell tool |
| `phoenix-filesystem` | file tools |
| `phoenix-computer` | computer-use control |
| `phoenix-browser` | browser automation |
| `phoenix-voice` | voice I/O |
| `phoenix-office` | office documents |
| `phoenix-documents` | document ingestion/processing |
| `phoenix-multimodal` | images/audio/video handling |
| `phoenix-python` | isolated Python worker (typed IPC) |
| `phoenix-download-manager` | managed downloads |
| `phoenix-file-watcher` / `phoenix-file-search` | FS watching / search |

**Merge target: `phoenix-tools`** with three module tiers (this mirrors the
blueprint's plugin families):
- `registry/` ← tools + skills + command-analysis
- `mcp/` ← mcp + mcp-servers + mcp-guidance
- `builtins/{bash,filesystem,computer,browser,voice,office,documents,multimodal,python,code_mode,apply_patch,download,watcher,file_search}`

Every builtin becomes **its own plugin registration** in the merged crate —
so "tools are plugins" is literal, not rhetorical.

**Seams:** `tools.registry`, `sandbox.backend` (Group 9).

---

## Merge Group 7 — Graph engineering & retrieval

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-graph-engine` | ingest → extract → merge → temporal; Leiden communities; PageRank/PPR; local/global/drift/ppr/timeline search; hipporag, hybrid_rag, pcst, ast_graph, got, drift_watcher, proactive module, plugin |
| `phoenix-rag` | RAG store + retrieval |
| `phoenix-codegraph` | code-structure graph |
| `phoenix-codeintel` | code intelligence |
| `phoenix-agent-graph-store` | agent memory graph store |

**Merge target: `phoenix-graph-engine`** (`domains/{code}` ← codegraph +
codeintel, `store/` ← agent-graph-store, `rag/` ← phoenix-rag). All of them
already share the SurrealDB graph substrate (`RELATE`, HNSW, `search::rrf`,
bi-temporal edges) — one crate, one schema.

**Seam:** `graph.engine`.

---

## Merge Group 8 — Memory & self-evolution

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-memory` | tiered memory, hybrid BM25+HNSW retrieval, consolidation, budgeting, advanced backends |
| `phoenix-cognition` | zettelkasten, blackboard, streams *(moves here from Group 4)* |
| `phoenix-letta`, `phoenix-brain`, `phoenix-brain-agent` | memory constraints, dreaming, brain files *(move here from Group 4)* |
| `phoenix-evolution` | candidate/generator/evaluator/fitness/promotion/recursion/reflection, metacompiler, avo, bundles, datasets, constraints |
| `phoenix-skill-evolution` | skill pipeline, promotion gates, safety |
| `phoenix-learning` | experience library |
| `phoenix-harness` | recursive harness optimization: proposer, judge, rubric judge, selection, budget ledger, runmark, benchmarks |
| `phoenix-epistemic` | epistemics / belief tracking |
| `phoenix-recipes` | reusable recipe definitions |

**Merge target: `phoenix-memory`** (storage side: memory + cognition + letta +
brain) **and `phoenix-evolution`** (improvement side: evolution +
skill-evolution + learning + harness + epistemic + recipes). Two crates,
cleanly split by what they *are*: memory = state; evolution = process that
improves the agent.

**Seams:** `memory.backend`, `evolution.loop`, `harness.optimizer`.

---

## Merge Group 9 — Security, sandboxing & trust

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-sandbox` | OS-enforced wrapping: bubblewrap / Seatbelt / Windows restricted token |
| `phoenix-execpolicy` | execution policy decisions |
| `phoenix-bwrap` | bubblewrap helper |
| `phoenix-process-hardening` | process hardening |
| `phoenix-sanitization` | output/secret sanitization |
| `phoenix-security` | security policy core |
| `phoenix-trust` | trust levels |
| `phoenix-secrets` | secret providers |
| `phoenix-keyring-store` | OS keyring |
| `phoenix-identity` | principals/identity |
| `phoenix-decisions` | decision/approval records |
| `phoenix-governance` | audit, invariants, e-stop, goal integrity, evidence, repair, effects |

**Merge target: `phoenix-security`** (`sandbox/` ← sandbox+bwrap+execpolicy+
process-hardening, `secrets/` ← secrets+keyring, `identity/` ← identity,
`trust/` ← trust, `governance/` ← governance+decisions). Egress guard,
approvals, e-stop and audit end up under one owner — they already enforce one
story ("fail closed").

**Seams:** `sandbox.backend` (defined in `phoenix-core`), `security.policy`.

---

## Merge Group 10 — TUI & terminal (10 tiny crates → 1)

| Members |
|---|
| `phoenix-tui-style`, `phoenix-tui-render`, `phoenix-tui-permissions`, `phoenix-tui-session-picker`, `phoenix-tui-usage-overlay`, `phoenix-tui-visual-debug`, `phoenix-agent-terminal-ui`, `phoenix-terminal-detection`, `phoenix-terminal-tool-display`, `phoenix-terminal-workspace`, `phoenix-ansi-escape`, `phoenix-palette` |

**Merge target: `phoenix-tui`** (`style/`, `render/`, `permissions/`,
`session_picker/`, `usage_overlay/`, `visual_debug/`, `terminal_ui/`,
`detection/`, `tool_display/`, `workspace/`, `ansi/`, `palette/`). These are
layers of one UI; none has a second consumer outside the TUI vertical.

**Seam:** none required (presentation plugin) — registers as a UI plugin.

---

## Merge Group 11 — Scheduling, workflow & durability engines

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-scheduler` | durable jobs, at-most-once dispatch, missed-not-backfilled, auto-disable |
| `phoenix-cron` | cron expressions, SurrealDB-backed runs |
| `phoenix-automations` | automation definitions, runs, receipts |
| `phoenix-workflow` | typed workflow IR |
| `phoenix-workflow-js` | JS workflow runtime (boa) |
| `phoenix-pipeline` | stage pipelines |
| `phoenix-lane` | lane execution |
| `phoenix-durable-core` / `-storage` / `-env` / `-agent` / `-ext` / `-plugin` / `-api` | a **second, parallel durable-runtime stack** — the clearest duplication in the repo |

**Merge target: `phoenix-workflow`** (`ir/`, `cron/`, `automations/`,
`scheduler/`, `pipeline/`, `lane/`, `js/`, `durable/` ← the 7 durable crates).
The durable-* stack's durable agents/leases/API become the durability backend
module; its contract surface moves into `phoenix-contracts`.

**Seam:** `scheduler.jobs` (from PLUGIN_KERNEL_V2 §7) — at-most-once guarantee
must not move.

---

## Merge Group 12 — Types, utils & micro-crates

Every crate here is < a handful of files; they fragment the build graph.

| Members | Merge target |
|---|---|
| `phoenix-usage-types`, `phoenix-provider-types`, `phoenix-sdk-types`, `phoenix-agent-types`, `phoenix-message-types` *(from Group 2)*, `phoenix-model-catalog` | **`phoenix-types`** (shared type definitions; `model-catalog` data stays as a module) |
| `phoenix-utils-absolute-path`, `phoenix-utils-critical-path`, `phoenix-utils-home-dir`, `phoenix-utils-rustls-provider`, `phoenix-async-utils`, `phoenix-concurrency`, `phoenix-json-repair`, `phoenix-direct-tool-timing`, `phoenix-ansi-escape` *(if not consumed by tui)*, `phoenix-http-client`, `phoenix-tcp-tunnel` | **`phoenix-utils`** (`path/`, `net/`, `async/`, `concurrency/`, `json/`, `timing/`, `http/`, `tunnel/`) |
| `phoenix-collaboration-mode-templates`, `phoenix-localization` | **`phoenix-config`** (static content/config data modules) |
| `phoenix-roaming`, `phoenix-environments`, `phoenix-update-core`, `phoenix-install-context`, `phoenix-build-info`, `phoenix-runtime` | **`phoenix-runtime`** (installation, roaming profiles, env resolution, self-update, build info) |
| `phoenix-experimental-api-macros`, `phoenix-acp-macros` | **`phoenix-macros`** (proc-macro crate) |

---

## Merge Group 13 — Model layer

| Member | Features it owns (all preserved) |
|---|---|
| `phoenix-models` | provider-neutral abstraction, capability preflight, routing, fallback, usage, structured output |
| `phoenix-providers` | provider adapters |
| `phoenix-provider-types` *(Group 12)* | provider types |
| `phoenix-agent-ai` *(Group 4)* | AI helpers |

**Merge target: `phoenix-models`** (`adapters/` ← providers). One model
subsystem — this is also the **reference seam migration** (`models.adapter`,
first row of PLUGIN_KERNEL_V2 §7).

---

## Crates that stay as-is (no merge)

| Crate | Why it stays |
|---|---|
| `phoenix-core` | domain contracts; must know no HTTP/SQL/provider |
| `phoenix-contracts` | versioned cross-component contracts |
| `phoenix-config` | the one config crate (+ absorbed static content) |
| `phoenix-plugin-sdk` | the kernel: effects, events, seams (+ absorbs `phoenix-core-plugin-common`) |
| `phoenix-plugins` | plugin host/registry |
| `phoenix-extensions` | extension manager |
| `phoenix-hooks` | external process hooks (different trust domain — stays) |
| `phoenix-events` | durable event log (different lifetime than the kernel bus) |
| `phoenix-kanban` | ticket-board domain primitive consumed by proactive + bots (kept until Group 1 stabilizes, then evaluate folding into swarm) |
| `phoenix-api`, `phoenix-cli`, `phoenix-web`, `phoenix-gateway`, `phoenix-projects` | distinct surfaces/endpoints |
| `phoenix-a2a`, `phoenix-acp` | external protocol adapters |
| `phoenix-bot` | bot-mode vertical (profiles, forge, superagent worker loop) — after Group 1+2 merges it shrinks to pure bot identity/routines |
| `phoenix-evals` | evaluation harness shared by proactive + evolution + harness |
| `phoenix-research` | research workspace |
| `phoenix-arch-tests`, `extract_cfg_tests` | test infrastructure |
| `phoenix-observability`, `phoenix-otel-trace-websocket` | telemetry vertical |
| `phoenix-mcp` stays inside Group 6 but note: if MCP transports must be swapped independently, keep `phoenix-mcp` as the seam crate |

---

## Post-merge shape (~38 crates)

```
Foundations    phoenix-core, phoenix-contracts, phoenix-types, phoenix-config,
               phoenix-utils, phoenix-macros, phoenix-events, phoenix-arch-tests
Kernel         phoenix-plugin-sdk, phoenix-plugins, phoenix-extensions, phoenix-hooks
Subsystems     phoenix-agent, phoenix-models, phoenix-storage-surrealdb,
               phoenix-memory, phoenix-evolution, phoenix-proactive,
               phoenix-swarm, phoenix-messaging, phoenix-graph-engine,
               phoenix-tools, phoenix-security, phoenix-workflow, phoenix-tui,
               phoenix-runtime
Surfaces       phoenix-api, phoenix-cli, phoenix-web, phoenix-gateway,
               phoenix-bot, phoenix-a2a, phoenix-acp
Horizontal     phoenix-evals, phoenix-research, phoenix-observability,
               phoenix-projects, phoenix-kanban
```

Each subsystem crate ships **one plugin** (`<system>.plugin`) registering:
services, its tools, its event listeners, its seam roles, and its HTTP routes —
so the boot composition is a plugin list, not a hardcoded wiring function.

## Migration order (each step = one merge group, shims + green tests before the next)

1. **Group 12** (types/utils/micro-crates) — zero-risk, shrinks the graph, speeds up everything after.
2. **Group 10** (TUI) — self-contained.
3. **Group 3** (persistence) — one store crate before touching consumers.
4. **Group 13** (models) — enables the `models.adapter` seam reference migration.
5. **Group 6** (tools) — biggest consumer fan-in; builtin-by-builtin.
6. **Group 9** (security) — after tools, since sandbox is its consumer.
7. **Group 2** (messaging) — before swarm (bot loop needs outbox).
8. **Group 1** (swarm universe) — the hard one; do it sub-slice: subagents → fleet → workforce → swarms → orchestrator-flow → company.
9. **Group 5** (proactive/ops) — after swarm (proactive dispatch consumes kanban+bot).
10. **Group 7** (graph) and **Group 8** (memory/evolution) — independent, any time after 3.
11. **Group 11** (workflow/durable) — last big one; durable-* retirement needs the full ledger check.
12. **Group 4** (agent core) — final assembly; `agent.loop` seam goes last.

## Verification gate (per merged group)

```powershell
$env:CARGO_TARGET_DIR='C:\Users\PREM KUMAR\Videos\phoenix\target'
cargo test  -p <merged-crate> -p <each-shim>
cargo test --workspace -j 1 --message-format short
cargo clippy -p <merged-crate> --all-targets
cargo fmt --all -- --check && git diff --check
```

Plus, per group: a test that enumerates every feature of every absorbed crate
(tools, routes, types) **before** the merge, and asserts the same enumeration
**after** — the "no feature left behind" gate.
