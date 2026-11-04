# AGENTS.md

Guidance for AI coding agents working in this repository. It is the orientation
layer: it maps Phoenix, states the non-negotiable rules, and points to the
design documents that own the depth. Read it before touching code.

## What Phoenix is

Phoenix is a **Rust-first, plugin-first, local AI super-agent platform** — the
most advanced rewrite of the Alpha agent system (Python/LangGraph; parity
matrices in `docs/ALPHA_*.md`). Rust owns configuration, agent lifecycle, model
dispatch, tool governance, persistence, API and recovery. It is a
**proactive** agent (it initiates justified work without a prompt), a **super
agent** (bot mode, subagents, swarms, supervision, graph engineering), and a
**self-improving, self-evolving** one (it optimizes its own harness, skills,
prompts and behaviors). **SurrealDB is the primary — and target sole —
database** for every subsystem.

- **Plugin-first is the architecture, not a feature.** Every capability —
  proactive engine, channels, tools, plugins — enters the system through the
  plugin host as a plugin. New functionality ships as a plugin unless there is
  a proven reason otherwise. See `docs/PLUGIN_KERNEL_V2.md`.
- **SurrealDB-first is the storage law.** Durable state lives in SurrealDB.
- **Local-only.** Bind to loopback; the server rejects non-loopback bindings.
  No PostgreSQL, Redis, Kafka, Elasticsearch, Qdrant or any second database.

## Non-negotiable rules

1. **Additive only.** Never delete or rewrite; new files, new modules, new
   serde-defaulted fields, new trait impls. Existing public APIs stay
   byte-for-byte unless the change is the explicit task.
2. **Every new serde field gets `#[serde(default)]`** (or a default fn) so old
   configs/records parse. Never add a default to an existing field.
3. **Read before editing.** After a failed edit, re-read before retrying.
4. **Never weaken a test to make it pass.** Fix the code or the test's premise
   and say which.
5. **Bound that lives in a prompt is a suggestion; a bound in code is a
   bound.** Autonomy ceilings, caps, budgets and gates are enforced in Rust,
   whatever the model says.
6. **Honesty about status.** A compiling build is not a verified feature; a
   completed run is not proof. Report exactly what you ran and what failed.
   `docs/CAPABILITY_LEDGER.md` and `docs/PRODUCTION_READINESS.md` are the
   authority on what is actually implemented.
7. **Secrets never enter** the database, logs, traces, exports or sample
   config. Provider keys live in the OS secret store (`phoenix-secrets`,
   `phoenix-keyring-store`).
8. **One process owns the datastore.** Embedded SurrealKV locks its directory:
   either Phoenix owns it outright, or a SurrealDB server on loopback serves
   both the app and the CLI. Never open the same path from two processes.
9. **No dependency cycles.** `phoenix-core` knows no HTTP, SQL or provider
   implementation; `phoenix-arch-tests` enforces the layering.

## Repository map

```
phoenix/
├── Cargo.toml            # ~170-crate workspace (edition 2021, Rust 1.82, resolver 2)
├── phoenix.toml(.example)  # main config, 34 sections — the one file for operator settings
├── llm.yaml / llm.schema.json  # LLM providers/models config layer
├── crates/               # everything, one capability per crate (see below)
├── apps/frontend/        # Next.js browser UI (src-tauri excluded from workspace)
├── docs/                 # authoritative design docs — depth lives here, not in code comments
├── migrations/           # SQLite-era migrations; SurrealDB schema lives in schema.rs
├── scripts/  tools/  examples/  harness/  tests/
├── wt/                   # git worktrees (git-excluded on purpose) — work happens there
└── external/             # cloned reference repos, read-only, git-excluded
```

### Crate families (the important ones)

| Family | Crates | One line |
|---|---|---|
| **Foundations** | `phoenix-core`, `phoenix-config`, `phoenix-contracts`, `phoenix-events`, `phoenix-observability`, `phoenix-build-info` | domain contracts; typed config; durable event log (monotonic cursor, gap-reports) |
| **Storage** | `phoenix-storage-surrealdb`, `phoenix-persistence`, `phoenix-continuity` | the SurrealDB schema (`schema.rs`), typed repositories, migration importer |
| **Models** | `phoenix-models`, `phoenix-providers`, `phoenix-provider-types`, `phoenix-model-catalog`, `phoenix-agent-ai` | provider-neutral LLM abstraction, capability preflight, routing/fallback, usage |
| **Agent core** | `phoenix-agent`, `phoenix-agent-runtime`, `phoenix-agent-engine`, `phoenix-agent-sdk`, `phoenix-agent-types`, `phoenix-checkpoint`, `phoenix-context-management`, `phoenix-json-repair` | `AgentRunner` loop, durable runs, checkpoints, context-window archive |
| **Plugin system** | `phoenix-plugin-sdk`, `phoenix-plugins`, `phoenix-core-plugin-common`, `phoenix-extensions`, `phoenix-hooks`, `phoenix-experimental-api-macros` | kernel v2: reversible effects, typed events, capability seams; package registry |
| **Proactive** | `phoenix-proactive`, `phoenix-vitals`, `phoenix-supervisor`, `phoenix-notify` | the always-on engine: signals → gate → judgment → arbitration → delivery → learning |
| **Superagent** | `phoenix-superagent`, `phoenix-orchestrator`, `phoenix-decisions`, `phoenix-governance`, `phoenix-epistemic`, `phoenix-brain`, `phoenix-letta` | autopilot, flow DSL, routing telemetry, e-stop, beliefs, sleep-time compute |
| **Bot mode** | `phoenix-bot`, `phoenix-channels`, `phoenix-groupchat`, `phoenix-gateway`, `phoenix-identity`, `phoenix-roaming` | bot profiles/forge/presets/worker loop; Telegram/Discord/Slack adapters; platform adapters |
| **Subagents** | `phoenix-subagents`, `phoenix-fleet`, `phoenix-workforce`, `phoenix-company` | bounded delegation (budgets, lineage, presets), batches, rosters/councils/war-rooms |
| **Swarm** | `phoenix-swarm`, `phoenix-swarms`, `phoenix-kanban`, `phoenix-messages` | worker identity + fenced leases + blackboard; workflow structs port; ticket boards |
| **Graph engineering** | `phoenix-graph-engine`, `phoenix-codegraph`, `phoenix-agent-graph-store`, `phoenix-rag` | GraphRAG ingest→communities→PageRank→local/global/drift/PPR/timeline search |
| **Self-evolution** | `phoenix-evolution`, `phoenix-skill-evolution`, `phoenix-learning`, `phoenix-harness` | candidate/generate/evaluate/promote loops; recursive harness optimization |
| **Memory** | `phoenix-memory`, `phoenix-cognition`, `phoenix-journal`, `phoenix-message-history`, `phoenix-attachment-store` | tiered memory, hybrid retrieval, consolidation; zettelkasten, blackboard |
| **Tools & execution** | `phoenix-tools`, `phoenix-skills`, `phoenix-mcp`, `phoenix-mcp-servers`, `phoenix-code-mode`, `phoenix-sandbox`, `phoenix-execpolicy`, `phoenix-unified-exec`, `phoenix-bash`, `phoenix-filesystem`, `phoenix-computer`, `phoenix-browser`, `phoenix-voice`, `phoenix-office`, `phoenix-documents`, `phoenix-multimodal`, `phoenix-python`, `phoenix-apply-patch` | typed tool registry, SKILL.md skills, MCP, OS-enforced sandboxing |
| **Scheduling** | `phoenix-scheduler`, `phoenix-automations`, `phoenix-cron`, `phoenix-workflow`, `phoenix-workflow-js`, `phoenix-pipeline`, `phoenix-lane` | durable jobs, at-most-once claims, automations, typed workflow IR |
| **Surfaces** | `phoenix-api`, `phoenix-gateway`, `phoenix-web`, `phoenix-cli`, `phoenix-tui-*`, `phoenix-a2a`, `phoenix-acp` | axum HTTP API + SSE, embedded workspace, CLI/TUI, agent protocols |
| **Safety** | `phoenix-security`, `phoenix-trust`, `phoenix-secrets`, `phoenix-execpolicy`, `phoenix-process-hardening`, `phoenix-sanitization`, `phoenix-arch-tests` | approvals, egress guard, secrets, layering tests |

## The subsystems

### Plugin kernel (everything is a plugin)

`phoenix-plugin-sdk` + `phoenix-plugins`, specified in `docs/PLUGIN_KERNEL_V2.md`:

- **Reversible effects** — `EffectJournal`: every registration records its
  disposer; the *host* unwinds LIFO on unmount/rollback; a plugin's
  `deactivate` is never trusted. Panicking disposers are isolated and reported.
- **Typed events** — `EventBus` with three dispatch modes: `Broadcast` (fact),
  `Waterfall` (decision; listeners call `Forward::proceed()`, silence =
  interception; a failed stage is never approval), `Serial`. Process-local —
  anything that must survive a restart belongs in `phoenix-events`.
- **Capability seams** — three roles (definition/provider/consumer). One
  provider per seam; dangling consumers are reported, never defaulted;
  contract versions are checked. Proposed seam migration matrix in §7 of the
  doc (`models.adapter`, `memory.backend`, `storage.primary`, …).
- **Registry packages are declarative** (`phoenix-plugin.json`): manifest
  data only — no native code, no install-time execution, starts disabled,
  grants exactly its declared permissions, ≤ 8 MiB / 512 files, no symlinks.
  Lifecycle: `phoenix plugins packages|search|install|enable|disable|remove`.
- Composition (profile/bundles/overlays, enable/disable/settings/order) is
  applied at boot; there is **no hot reload** and no native-library loading.

A plugin implements `PhoenixPlugin`: `manifest()` + `activate(context)`; record
effects with `context.record_effect(...)`, register listeners on
`kernel.events`, take roles on `kernel.seams`, spawn background loops only via
`context.spawn_task` (host-supervised). Follow `crates/plugins/proactive/phoenix-proactive/src/plugin.rs`
as the reference.

### Proactive engine (initiating work without a prompt)

`crates/plugins/proactive/phoenix-proactive`, design in `docs/PROACTIVE_AGENT.md` +
`docs/SUPERAGENT_FEATURE_PLAN.md`. One tick passes six layers, cheapest first:

1. **Signals** — closed `SignalKind` vocabulary + 32 `TriggerFamily`s with
   structural capability binding (a trigger declares which `ProposalKind`s its
   judgments may carry; enforced in code, not prompts).
2. **Policy gate** — quiet hours, dedup ledger, daily card cap, min gap,
   severity floor, muted kinds, admission tables, per-source `Strength`
   (explicit/inferred) — all deterministic, all in `GatePolicy::decide`.
3. **Judgment** — policy + heuristic + optional model judge; the model can
   lower severity, never raise it; `Act` on an ineligible kind becomes `Ask`;
   trust ladder, autonomy mode and kill switch clamp after the model.
4. **Arbitration** — attention states, interruption-cost model, daily
   `AttentionLedger`, priority scoring (`score_version = 2`), batching/digests.
5. **Delivery** — `SuggestionCard` = the contract (priority, rationale,
   evidence trail ≤ 32 items, recommended action, autonomy level, expiry).
   Shadow cards (`Observe` mode) are recorded, never dispatched.
6. **Learning** — sensitivity, per-kind trust ladder (≥ 8 decisions, ≥ 80%
   accepts, one rung at a time, cap L4; falls faster than it rises), insights
   (decaying, provenance-required beliefs), routine mining (proposes, never
   executes), anomaly detection (EWMA), goals (discrepancy + hysteresis),
   predictions (Laplace-smoothed, silent below 5 observations).

Operator levers, in order of force: kill switch → mandate ceiling → autonomy
mode → attention budget → quiet hours → muted kinds → per-kind feedback.
`NO_ACTION_NEEDED` is a first-class outcome. Plugin id `phoenix.proactive.core`;
HTTP at `/api/plugins/phoenix.proactive.core/v1` (v2 adds `/config`,
`/attention`, `/feedback`, `/insights`, `/trust`, `/predict/{signature}`,
`/brief`, `/eval/replay`, `/status`, `/kill-switch`, `/tick`).

### Super-agent wiring (signal → card → bot → board)

`docs/SUPERAGENT_FEATURE_PLAN.md` is the plan; Phase 0/1 wiring lives in
`phoenix-proactive::dispatch` and `phoenix-bot::superagent`
(`KanbanCardDispatcher`, `TicketWorker`): an admitted judgment becomes a
Kanban card; a bot claims it (lease-backed), works it, moves the card, reports
back via `record_feedback`. Semantics locked: only non-shadow emitted cards
dispatch; a dispatch failure is logged + counted, never fatal; the inbox stays
the record of truth. Kanban `Card` ≈ ticket (human-visible state);
proactive candidate/mandate ≈ authorization record — keep both linked by id.

### Bot mode

`phoenix-bot` (profiles, forge, presets, routines, `BotInbox`, fleet health),
`phoenix-channels` (Telegram, Discord/Slack adapters; **mandatory allowlists
with silent drop**; `OutboundMessage` + `DeliveryReceipt`; rate limits,
governor), `phoenix-groupchat`, `phoenix-gateway` (`PlatformAdapter` trait —
platforms are plugins; DM pairing). A channel conversation is a Phoenix thread.

### Subagents, swarms, fleet, workforce

- `phoenix-subagents` — `SubagentRuntime`: creation, routing, authorization,
  execution, monitoring, verification, collection, resume, cancellation; budgets
  and lineage. Model-facing tools: `delegate_to_<bot>`, `transfer_to_<bot>`,
  `spawn_subagent_to_<name>` (async, collectable); depth 0–4 (default 2);
  children are parent-linked durable runs at `/api/runs/{run_id}/children`.
- `phoenix-swarm` — worker identity, **fenced, reclaim-safe task leases**,
  typed peer messaging, shared blackboard, plan proposals, operator telemetry.
- `phoenix-swarms` — the swarms-rs workflow port: `SwarmAgent`, conversation,
  handoffs, hierarchical/sequential/concurrent/graph workflows, routers.
- `phoenix-fleet` — `SubagentBatch`, `SupervisionNode`, restart strategies.
- `phoenix-workforce` — rosters, councils, war rooms; capability-filtered
  profile routing with deterministic scoring + model arbitration (fail-closed,
  journaled in `routing_decisions`).
- `phoenix-orchestrator` — durable task claim/lease/leases + collaboration
  primitives; the `flow` DSL compiler (`a -> b, c -> d` → validated DAG); it
  is **not** a router — the proactive engine owns routing.

### Graph engineering (GraphRAG as living infrastructure)

`crates/plugins/memory/phoenix-graph-engine`, design in `docs/GRAPH_ENGINEERING.md` and
`docs/PHOENIX_GRAPH_ENGINEERING_SURREALDB_MASTER_PLAN.md`. Pipeline:
ingest (chunk → extract → merge-upsert → bi-temporal) → analyze (degrees →
PageRank → Leiden communities → reports) → search. Search modes: `local`
(hybrid BM25+KNN fused **in-database** by `search::rrf`), `global`
(community map-reduce), `drift`, `ppr` (Personalized PageRank, HippoRAG-2
association retrieval), `timeline` (bi-temporal history). Contradictions
expire edges (`expired_at`), never delete them. Extraction and narration go
through `GraphLlm`/`Embedder` traits — a heuristic extractor and hashing
embedder ship in-crate, so the engine works fully offline. Every query writes
a `graph_query_trace` audit record. HTTP at `/api/graph/*`.

### Self-improvement & self-evolution

- `phoenix-evolution` — candidate/generator/evaluator/fitness/promotion/
  recursion/reflection engine + metacompiler; experiments with typed lineage.
- `phoenix-skill-evolution` — skill pipeline with promotion gates and safety.
- `phoenix-harness` — recursive harness optimization: with model weights fixed,
  it edits the *harness* (system prompt, standing rules, durable memory, tool
  guidance, skills, subagents, hooks) via propose → evaluate → select loops
  with a budget ledger, rubric judge and benchmark harness.
- `phoenix-learning`, `phoenix-brain`, `phoenix-epistemic` — experience
  library, durable brain files, evidence-backed beliefs (insights decay 10%/day
  without refresh; beliefs without provenance are refused).
- `phoenix-letta` — sleep-time compute: consolidation and "dreaming" while
  idle; memory constraints, mods, subagent presets.
- `phoenix-governance` — audit, invariants, e-stop, goal integrity, evidence,
  repair. Evolution never has implicit execution authority: promoted artifacts
  go through explicit approval and reversible application.

### Memory

`phoenix-memory` (tiered memory, hybrid BM25 + HNSW retrieval, consolidation,
budgeting), `phoenix-cognition` (zettelkasten retrieval, blackboard
coordination, streams), context-window archive in `phoenix-agent` (verbatim
compacted windows + lineage carried in the system prompt; read back via
`context_history`, `context_window_read`, `context_history_search`). Vectors
live in derived `*_vec` tables (384-dim HNSW COSINE), never in the record, so
an embedding model can be replaced without touching records.

### Persistence: SurrealDB is the database

Pinned `surrealdb = "=3.3.5"` with features `kv-surrealkv`, `kv-mem`,
`protocol-ws`, `rustls`, `parse`, `cjk`. Rules:

- **All tables are declared in one place** — `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs`
  (`schema.rs`). Typed repositories in `src/repositories/` own the SurrealQL;
  domain traits stay in `phoenix-core`.
- **Use the engine's features instead of hand-rolling**: `RELATE` / `TYPE
  RELATION IN … OUT …` for graph edges; `->`, `<-`, `<->` traversal with edge
  filters; `FULLTEXT` BM25 with the `phoenix_prose` analyzer; `HNSW` (and
  DISKANN for oversized corpora) with `<|K,EF|>` KNN; `search::rrf()` fusion
  in-database; `CHANGEFEED`/`SHOW CHANGES` for change replay; `LIVE SELECT`
  for live views; `DEFINE EVENT` for triggers; `REFERENCE … ON DELETE CASCADE`
  for integrity; `DEFINE FUNCTION` for bounded iterative algorithms. These are
  used across `schema.rs`, `graph_repository.rs`, memory/swarm/task
  repositories — keep it that way.
- **Records are authoritative; vectors are rebuildable derivatives.** Records
  never carry embeddings. Indexes are rebuildable from source content.
- **One process owns the datastore** (rule 8). CLI/background work either runs
  in that process or talks to a loopback SurrealDB server.
- **Backups are a directory + manifest**, not `VACUUM INTO`. A restore drill
  is part of any durability claim.
- **Migration status is staged, not done.** The completion ledger
  (`docs/PHOENIX_AGENT_MEMORY_SURREALDB_IMPLEMENTATION_PLAN.md`) distinguishes
  *mapped* → *repository complete* → *cut over*. SQLite is the migration
  source and rollback path; never add a new SQLite table — add a SurrealDB
  family and record it in the ledger. Unmapped legacy rows land in
  `legacy_row` (archive, not queryable).
- **What stays out of the DB**: large blobs (artifacts, attachments,
  checkpoints) live in app-managed directories with checksums + metadata
  records; operator config stays TOML; secrets stay in the OS store; logs stay
  bounded local telemetry. A second datastore is allowed only for a job the
  engine cannot do and must join through the same storage seam; a second
  **source of truth** is not.

### Models & agent execution bounds

`phoenix-models` enforces declared capabilities before dispatch
(`PhoenixError::UnsupportedCapability` → 400; unverified → warning, or error
when `agent.strict_capabilities = true`). Context-window/output limits are
preflight-checked; Phoenix never strips a feature or infers support from a
model name. Retries are bounded (`RetryPolicy`, exponential + jitter,
`retry-after` precedence, every attempt in `RouterTrace`). Fallback is
explicit (`fallback_mode: disabled|configured`); a fallback emits a durable
`model.routing` event. The agent loop honors `agent.max_steps` (1..=200),
request timeouts, and a consecutive-tool-error guard. Structured output is
validated, never silently repaired. Delegation/routing decisions are journaled.

### Safety & execution

`phoenix-sandbox` wraps processes with OS enforcement: bubblewrap (Linux),
Seatbelt (macOS), restricted-token helper (Windows). Windows cannot enforce
deny-read/deny-network — those fail closed. `trusted_local` is reduced-trust
and must never be described as OS isolation. Tool calls go through schema
validation → policy → approval → sandbox → bounded output, with a **write-ahead
tool invocation ledger** (`tool_invocations`): intent committed before the body
runs; a `pending` row surviving a restart becomes `indeterminate` and the exact
non-idempotent call is refused once so the model inspects state first.
Approvals bind one pending request to the exact run/thread/tool/call/argument
digest; decisions are one-time; stored arguments are never exposed.

## Build, test, verify

**Always reuse the shared target dir** or builds take 30+ minutes:

```powershell
$env:CARGO_TARGET_DIR='C:\Users\PREM KUMAR\Videos\phoenix\target'
cargo build -p <crate>
cargo test  -p <crate>
cargo clippy -p <crate> --all-targets
```

```bash
cargo test --workspace -j 1 --message-format short   # full gate
cargo check --workspace --all-targets
cargo fmt --all -- --check && git diff --check
```

- **Workflow split: work in a worktree.** Feature work happens under
  `wt/<name>` on a `feature/*` branch (`wt/` and `external/` are
  git-excluded). Read `HANDOFF_TO_NEXT_AGENT.md` first — it is the current
  in-flight state and its rules bind.
- `phoenix-arch-tests` guards the layering; run it when touching crate
  dependencies. Model-facing tool surfaces get drift-guard tests.
- Backend/CLI changes → `cargo test -p <touched crates>` green before commit;
  frontend changes → `pnpm typecheck` + `pnpm test` in `apps/frontend`
  (`pnpm test` globs `src/lib/*.test.mjs` only; suites elsewhere need their
  own script and CI step).
- Release profile quirk: `surrealdb` and `surrealdb-engine-local` are pinned to
  `opt-level = 0` in `Cargo.toml` — at full optimization LLVM peaks at ~2 GB
  and OOM-kills small machines. Do not "fix" this.
- Windows: PowerShell 5.1; single-quote paths with spaces. `chrono` here is
  old — `with_ymd_and_local` does not exist; use
  `TimeZone::with_ymd_and_hms(...).single().unwrap()`. cargo progress on stderr
  is harmless noise; judge by `error[E...]` and exit codes.

## Configuration

- `phoenix.toml` — the one operator config (34 sections): `server`, `llm`,
  `auth`, `database`(+`database.surreal`), `memory`(+`memory.cognition`),
  `letta`(memory constraints, dreaming, subagents, search, mods), `skills`,
  `learning`, `scheduler`, `orchestrator`, `autonomy`, `delegation`,
  `security`, `permissions`, `messaging`, `code_mode`, `tools`, `agent`,
  `automations`, `service`, `evolution`, `harness`, `auxiliary`. Copy from
  `phoenix.toml.example`; it is gitignored — never commit real config.
- `llm.yaml` (schema: `llm.schema.json`) — the LLM layer: providers, model
  descriptors, capabilities, routing, fallbacks. There is no second model
  file.
- `.env` / `.env.example` — only what cannot live in config (API keys etc.).
- All new config fields are serde-defaulted and validated before use; a typo
  in a name validated against a catalog is a startup error, not a fallback.

## Where the depth lives (documentation map)

| Topic | Doc |
|---|---|
| Architecture overview | `docs/PHOENIX_ARCHITECTURE.md` |
| Plugin kernel v2 / registry | `docs/PLUGIN_KERNEL_V2.md`, `docs/PLUGIN_REGISTRY.md` |
| Proactive engine | `docs/PROACTIVE_AGENT.md`, `docs/Phoenix_Proactive_AI_System_Blueprint.md` |
| Super-agent plan (dsh mapping) | `docs/SUPERAGENT_FEATURE_PLAN.md`, `HANDOFF_TO_NEXT_AGENT.md` |
| Graph engineering | `docs/GRAPH_ENGINEERING.md`, `docs/PHOENIX_GRAPH_ENGINEERING_SURREALDB_MASTER_PLAN.md` |
| Storage / SurrealDB | `docs/STORAGE_ARCHITECTURE_PLAN.md`, `docs/CRON_SURREALDB.md`, `docs/adr/ADR-012-surrealdb-primary-database.md`, `docs/SURREALDB_AGENT_MEMORY_LOCAL_GUIDE.md` |
| Swarms integration | `docs/SWARMS_RS_PHOENIX_INTEGRATION_PLAN.md`, `docs/AGENSH_PHOENIX_SWARM_PLAN.md` |
| Self-evolution | `docs/SELF_IMPROVEMENT_MASTERY_PLAN.md`, `docs/self-evolution-feature-parity.md`, `docs/adr/ADR-010-native-self-evolution-subsystem.md` |
| Memory | `docs/AGENTIC_MEMORY_MASTER_PLAN.md`, `docs/MEMORY_MATRIX_PLAN.md`, `docs/CONTEXT_WINDOW_ARCHIVE.md` |
| Universal blueprint (four graphs, plugin catalogue, master schema) | `docs/PHOENIX_UNIVERSAL_SUPERAGENT_BLUEPRINT.md` |
| What is actually done | `docs/CAPABILITY_LEDGER.md`, `docs/PRODUCTION_READINESS.md`, `docs/FEATURE_PARITY_MATRIX.md`, `docs/KNOWN_ISSUES.md` |
| Alpha heritage / parity | `docs/ALPHA_FEATURE_INVENTORY.md`, `docs/ALPHA_TO_PHOENIX_PARITY_PLAN.md`, `docs/alpha-parity.md` |

## Claim discipline

Before saying a feature works, the evidence bar is: the named test passed in
the named crate on the current branch (`cargo test -p <crate>`), or an
end-to-end run against the affected API path. Never report a compile as a
verified behavior, never describe a `would` as a `did`, and never widen a
capability claim beyond what `docs/CAPABILITY_LEDGER.md` records. When the
ledger and code disagree, the fix is to make them agree — then update the doc
in the same change set.
