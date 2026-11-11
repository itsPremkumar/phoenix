# Phoenix — Everything-Is-A-Plugin Architecture (V2)

**Status:** proposed target architecture and migration delta. Extends and sharpens
`docs/PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` (V1). V1 defined the plugin-first
*direction*; V2 defines the end-state where every runtime capability is a plugin
behind a contract, and specifies the mechanical changes that make it enforceable.
**This document is additive:** no code moves, no APIs change, no behavior changes
until the staged execution in §9 is explicitly approved.

---

## 1. Current-state audit (evidence-based, 164 workspace packages)

| Group | Packages | True plugins* | Finding |
|---|---|---:|---|
| `crates/kernel/` | 7 | 2 | Sound. `phoenix-plugin-sdk` + `phoenix-plugins` are the platform. `phoenix-arch-tests` has a boundary matrix ratchet. |
| `crates/contracts/` | 5 | 0 | Wire types only (`agent-types`, `message-types`, `provider-types`, `sdk-types`, `usage-types`). **No seam traits live here** — that is the root cause of the coupling below. |
| `crates/platform/` | 14 | 3 | `phoenix-security` (SecurityPlugin), `phoenix-storage-surrealdb` (Persistence/Continuity/Artifact/AuditRecorder plugins), `phoenix-utils` (ConcurrencyPlugin) already carry plugin identities. `phoenix-runtime` declares **6 plugin-crate deps it never uses** (mcp, memory, models, python, skills, tools). |
| `crates/compat/` | 49 | 0 | **All 49 are empty `pub use` re-export shells** ("Compatibility shim: moved into X…"). Still load-bearing: hosts' Cargo.tomls + 4 non-host crates. Pure migration debt. |
| `crates/plugins/` | 75 | ~35 | **The folder is topical, not contractual.** ~34 crates implement no `PhoenixPlugin` (TUI, mcp, workflow, hooks, pipeline, recipes, lane, environments, skills, apply-patch, code-mode, agent support row…). Placement ≠ plugin. |
| `crates/hosts/` | 5 | 1 | `phoenix-host-composition` is a ~1,200-line hand-written constructor (`add_builtin_plugin` ×40) plus 17 more plugins pushed in `phoenix-cli/src/server/serve.rs:313-346`. `phoenix-web` is not a web host — it is the live-web *capability library*. |
| `crates/experimental/` | 7 | 0 | `phoenix-brain-agent` (highest duplication risk: own model clients, loop, tools, channels, storage) + `durable` family (parallel run stores). Auto-added via `workspace.dependencies` path refs, not `members`. |
| `crates/test-fixtures/` | 1 | 0 | Auto-added path dep. |

\* "True plugin" = implements `PhoenixPlugin` from `phoenix-plugin-sdk` and is mounted through `PluginSet`/`PluginHost`.

### The 10 structural debts that block "everything is a plugin"

1. **Seams live in the wrong crates.** The repository traits (`ConversationRepository`, `GoalRepository`, …) are defined *inside* `phoenix-storage-surrealdb` (`src/contracts/`, `src/lib.rs` re-exports). The SDK "deliberately contains no database," so the only way for a plugin to receive a repository is to **import the concrete storage crate**. 26+ plugin crates do exactly that (`plugins/memory`, `plugins/goals`, `plugins/proactive`, `plugins/delegation/*`, `plugins/work/*`, `plugins/tools/*`, …).
2. **SurrealQL leaks into plugins.** `plugins/proactive/phoenix-superagent/src/storage/repository.rs` wraps the raw engine and ships its own `schema.rs`; `plugins/work/*` each carry a `storage` module; `phoenix-swarm` hides a `SwarmStore`. This violates the repo's own rule — "centralize schema and migrations in `phoenix-storage-surrealdb`" (AGENTS.md) — and nothing enforces it.
3. **The model layer is half-wired.** 11 crates constructor-inject a concrete `Arc<ModelRouter>` from the host (`serve.rs:89-97`). `ModelCatalogPlugin` and `UsagePlugin` exist, but there is no `models.adapter` seam a consumer resolves through — the V1 plan's §7 seam map is unimplemented for models.
4. **Composition is hand-built, not declared.** The host composition is imperative code: 40 `add_builtin_plugin` calls, host-constructed extras matched by plugin ID (`phoenix-host-composition/src/lib.rs:1146-1171`), 17 more plugins pushed in `serve.rs`. Adding a plugin = editing host code in two places.
5. **Sessions/threads API is host-owned.** `/api/threads*` routes are hard-coded in `phoenix-api/src/lib.rs:1231-1367` instead of being contributed through the `api.routes` seam that already exists and works for plugin panels.
6. **`plugins/` mixes roles.** A crate under `plugins/` might be a mountable capability, a support library, a proc-macro crate, or a stub (`phoenix-python` is a one-comment stub; `phoenix-agent-terminal-ui` has zero consumers). Nothing distinguishes them mechanically.
7. **Dead dependencies are invisible.** `phoenix-events` is declared by `phoenix-proactive` and referenced by zero source files. `phoenix-runtime`'s six plugin deps are unused. The boundary matrix gates *edges that exist*, not *edges that should not*.
8. **49 empty shims still compile and are still imported** by hosts and 4 non-host crates (`phoenix-http-client`, `phoenix-core-plugin-common`, `phoenix-direct-tool-timing`, `phoenix-agent-sdk`).
9. **Direct database access.** `plugins/delegation/phoenix-subagents` and `phoenix-swarm` declare an optional `surrealdb` workspace dependency (the workspace pins `surrealdb = "=4.0.1"`, so the former 3.3.4 version skew is resolved) — still a second, untracked way into the database outside the storage contracts.
10. **`experimental/` bypasses membership.** 7 crates are outside `members`, auto-pulled via path deps; `phoenix-brain-agent` duplicates model clients, agent loop, tools, channels, and storage — the exact "one capability, one canonical implementation" violation V1 warns about.

---

## 2. Design delta: what V2 changes vs V1

V1's principle — *"a product capability is a plugin; every source file is not"* — is kept.
V2 adds the two inversions that make the end-state real, plus enforceability:

### Delta 1 — Seam inversion, under the DB's original name

> **Rule C1:** The DB crate keeps its **original name and path** —
> `phoenix-storage-surrealdb`, at `crates/platform/storage/`, unchanged. Seam
> traits stay defined where they are today, inside that same crate, exposed
> through a cargo feature `contracts` that compiles trait definitions only.
> Consumers keep the crate name they already use. **No new `*-types` or
> `*-contracts` crate is introduced; no crate is renamed or moved.**

Today the repository traits live in `phoenix-storage-surrealdb/src/contracts/`,
so consumers already import the DB crate for traits. V2 keeps that name, adds a
trait-only feature gate, and turns `phoenix-storage-surrealdb`, `phoenix-models`,
and the sandbox backends into **provider plugins in place** — "provider" is a
runtime role (a plugin registration), never a new folder or a rename.

```rust
// crates/platform/storage/phoenix-storage-surrealdb — crate name & path UNCHANGED.
// Cargo.toml:  [features] contracts = []   # trait definitions only; no engine, no Surreal deps
pub trait GoalRepository: Send + Sync { /* exact signatures, unchanged */ }   // behind `contracts`

pub struct SurrealGoalRepository { /* engine handle */ }
impl GoalRepository for SurrealGoalRepository { /* bodies, unchanged */ }

// plugins consume the traits via the PluginContext capability API (SDK stays DB-free):
let goals: Arc<dyn GoalRepository> = ctx.repository::<dyn GoalRepository>().await?;
```

The SDK gains **one** small capability — `PluginContext::repository::<T>()` /
`ctx.service::<T>()` typed resolution — which resolves trait objects published by
whichever provider plugin supplies the `storage.primary` / `models.adapter` seam.
The SDK still contains no database, no HTTP, no process launcher: it only hands
back contract trait objects the host already validated.

### Delta 2 — Provider plugins: storage, models, sandbox become mountable

> **Rule C2:** A capability with more than one conceivable implementation is a
> seam with ≥1 provider plugins. The host may still *require* a provider
> (`PluginSet::require(...)`), exactly like the audit recorder today — required
> does not mean hard-wired.

| Seam (per V1 §7) | Provider plugin(s) | Crate (name & path unchanged) | Consumer change |
|---|---|---|---|
| `storage.primary` | `phoenix.storage.surrealdb` (required) | `platform/storage/phoenix-storage-surrealdb` | plugins keep the `phoenix-storage-surrealdb` dep, trait-only: `default-features = false, features = ["contracts"]` |
| `models.adapter` | `phoenix.models.router` + one provider plugin per family (openai-compatible, anthropic, ollama, openrouter) | `plugins/models/phoenix-models` | 11 consumers take `Arc<dyn ModelRouter>` (trait re-exported from the same crate) |
| `sandbox.backend` | `phoenix.sandbox.bwrap` (+ future OS backends) | `platform/security/phoenix-sandbox` | host policy resolves backend through seam |
| `memory.backend` | `phoenix.memory.surreal` | `plugins/memory/phoenix-memory` | retrieval consumers resolve the contract |
| `agent.runtime` | `phoenix.agent.runner` | already a plugin (`loop_contract.rs:115`) — keep; consumers must stop importing `phoenix-agent-runtime` internals |

Provider plugins remain **trusted, host-linked code** (per V1 §2.6 there is no
WASM ABI yet) — the win is replaceability, testability (contract suites), and
composition visibility, not isolation.

### Delta 3 — Enforceable plugin purity in `crates/plugins/`

> **Rule C3:** Every crate under `crates/plugins/` is exactly one of:
> **(a) plugin** — implements `PhoenixPlugin`, has a stable ID `phoenix.<domain>.<capability>`,
> is mounted through composition; **(b) support** — a library of exactly one plugin
> family, declared in that family's catalog entry (`support-of = "<plugin-id>"`);
> **(c) macros** — proc-macro crates, declared likewise.
> Anything else moves out of `plugins/`.

`phoenix-arch-tests` enforces C3 from a generated catalog (`docs/CRATE_CATALOG.md`
becomes machine-checked, not narrative). The TUI row, `phoenix-mcp`, `phoenix-hooks`,
`phoenix-pipeline`, `phoenix-workflow*`, `phoenix-lane`, `phoenix-environments`,
`phoenix-skills`, `phoenix-apply-patch`, `phoenix-code-mode`, and the agent support
row are classified crate-by-crate in §6.

### Delta 4 — Declared composition replaces hand-built composition

The ~57 imperative registration sites collapse into one **builtin plugin catalog**
— a static table (id → factory → required/optional → default grants) consumed by
`phoenix-host-composition` — plus a declarative profile (`config/plugin_profile.toml`)
that selects, orders, and grants. `serve.rs` stops pushing plugins; it passes config.
Boot remains V1's validated pipeline (manifest → deps → seams → grants → activate →
reversible effects). *Behavior-preserving*: the default profile reproduces today's
set exactly; a startup test asserts the composed set is identical pre/post migration.

### Delta 5 — New architecture gates (the ratchet tightens)

Added to `phoenix-arch-tests` (all mechanical, all enforceable today):

| Gate | Enforcement |
|---|---|
| **G1 plugin purity** | every `plugins/*` crate is plugin/support/macros per catalog; else fail |
| **G2 engine deps contained** | `plugins/*` may depend on `phoenix-storage-surrealdb` only trait-only (`default-features = false, features = ["contracts"]`); the engine features may be depended on solely by hosts and the storage provider itself (ratcheted: new violations fail; existing ones shrink until zero) |
| **G3 SurrealQL containment** | grep gate: `.query(` / `sql` string literals touching Surreal only in `platform/storage/phoenix-storage-surrealdb`; plugin `schema.rs` files are ported to schema contributions |
| **G4 no unused workspace deps** | parse each member's `Cargo.toml` + source grep (catches the `phoenix-events`, `phoenix-runtime` dead deps and future ones) |
| **G5 single version for `surrealdb`** | exactly one `surrealdb` version across all members (kills the 3.3.4 skew) |
| **G6 shim burn-down** | `compat/*` count may only decrease; each shim lists its remaining importers, generated |
| **G7 host route ownership** | new routes outside `/api/plugins/<id>/v1` require a catalog entry naming the owner (unblocks sessions-API migration) |
| **G8 experimental containment** | `experimental/*` crates may be depended on only by hosts and other experimental crates, never by plugins |

G2/G3/G6/G8 are **ratchets**: they snapshot current reality first (like the
existing boundary matrix did) and only forbid new violations.

---

## 3. Target layer model

```mermaid
flowchart TB
  subgraph L0["kernel/ — lifecycle only (no domain)"]
    SDK[plugin-sdk<br/>manifest · context · effects · seams]
    HOST[plugins<br/>PluginHost · PluginSet · external process host]
    EV[events] CFG[config] CORE[core] ARCH[arch-tests]
  end
  subgraph L1["seam traits — kept in their original crates (feature-gated)"]
    SC[storage traits in<br/>phoenix-storage-surrealdb] MC[model traits in<br/>phoenix-models]
    TC[tool traits] CHC[channel traits]
    GC[goal · memory · scheduler · workflow · agent traits]
    WT[wire types: agent/message/provider/sdk/usage<br/>crates/contracts/ unchanged]
  end
  subgraph L2["provider roles — registered in place, original crate names"]
    PS[storage.surrealdb] MR[models.router + model providers]
    SBX[sandbox.backends] SEC[security backends]
  end
  subgraph L3["plugins/ — capabilities (pure: every crate is plugin|support|macros)"]
    TOOLS[tools/*] MEM[memory/*] AG[agents/*] WORK[work/*]
    SCHED[scheduling/*] PROT[protocols/* + channels/*]
    LEARN[learning/*] GOV[governance/*] PROC[proactive · superagent]
    DESK[desktop surfaces]
  end
  subgraph L4["hosts/ — binaries & composition"]
    COMP[host-composition<br/>catalog-driven] CLI[cli] API[api] SUP[supervisor] WEB[web→liveweb]
  end
  L0 --> L1 --> L2 --> L3 --> L4
  L3 -.trait-only deps + services only.-> L1
  L2 -.implements seam traits.-> L1
```

**Dependency rules (enforced by the existing matrix + new gates):**
`kernel → nothing phoenix` · `contracts → kernel(core) only` · `provider plugins → kernel + their own crate` ·
`plugins → kernel + contracts + trait-only storage/model deps (G2) (+ other plugins via services only, never crate imports)` ·
`hosts → everything, but composition data-driven` · `experimental → nothing imports it (G8)`.

---

## 4. Target folder structure (delta only — unchanged parts elided)

```text
crates/
├── kernel/                          # unchanged (7)
│   ├── phoenix-core/
│   ├── phoenix-plugin-sdk/          # + typed ctx.service::<T>() / ctx.repository::<T>() resolution
│   ├── phoenix-plugins/
│   ├── phoenix-events/
│   ├── phoenix-config/
│   ├── phoenix-contracts/           # RENAMED conceptually → operator-view contract shapes
│   └── phoenix-arch-tests/          # + gates G1–G8
│
├── contracts/                       # UNCHANGED — the 5 wire-type crates stay as they are.
│   ├── phoenix-agent-types/         # V2 adds NO *-contracts / *-types crates: seam traits keep
│   ├── phoenix-message-types/       # their original homes (storage traits stay in
│   ├── phoenix-provider-types/      # phoenix-storage-surrealdb, model traits in phoenix-models,
│   ├── phoenix-sdk-types/           # memory traits in phoenix-memory, …), feature-gated where a
│   └── phoenix-usage-types/         # trait-only build helps.
│
├── platform/                        # ALL PATHS & NAMES UNCHANGED — provider roles are runtime
│   ├── storage/                     #   registrations, never folder moves or renames
│   │   └── phoenix-storage-surrealdb/   # original name kept; gains a `contracts` feature
│   │                                    #   (trait definitions only) + the required
│   │                                    #   `phoenix.storage.surrealdb` provider plugin
│   ├── security/
│   │   ├── phoenix-security/           # unchanged — SecurityPlugin as today
│   │   └── phoenix-sandbox/            # unchanged path; gains sandbox.backend provider role
│   ├── observability/…  runtime/…  network/…  utilities/…
│
├── plugins/                         # PURIFIED (C3): every crate = plugin | support | macros
│   ├── (families as today, plus:)
│   ├── channels/                    # promoted from protocols/phoenix-channels split
│   ├── sessions/                    # NEW: sessions.api route contributor (absorbs hard-coded /api/threads*)
│   └── …
│
├── shared/                          # NEW group — libraries with no plugin identity (V1 §3 "plugin support crate")
│   ├── phoenix-tui/                 # from plugins/desktop (rendering library)
│   ├── phoenix-workflow-ir/         # from plugins/scheduling/phoenix-workflow
│   ├── phoenix-apply-patch/         # from plugins/tools
│   ├── phoenix-json-repair/  phoenix-code-mode/  phoenix-unified-exec/
│   ├── phoenix-command-analysis/  phoenix-file-search/  phoenix-file-watcher/
│   ├── phoenix-mcp/                 # MCP client/server library (plugins keep their plugin wrappers)
│   ├── phoenix-environments/  phoenix-skills/  phoenix-direct-tool-timing/
│   └── phoenix-agent-support/       # agent-ai/engine/sdk/telemetry/context-management/rig (merged or split per §6)
│
├── hosts/                           # 5 stay; phoenix-web renamed in place later (breaking → Phase E)
├── compat/                          # 49 shims → burned down per G6 (§8)
├── experimental/                    # contained by G8; brain-agent + durable decisions in §7
└── test-fixtures/
```

---

## 5. The storage seam — concrete design (the keystone change)

This single change unblocks G2/G3 and converts the biggest coupling in the repo.

**5.1 Traits keep the DB's original name — no new types crate.** The repository
traits stay exactly where they are today: defined in
`phoenix-storage-surrealdb` (original crate name and path unchanged). The crate
gains a cargo feature `contracts = []` that compiles the trait definitions
without the engine or any Surreal dependency, so plugins can name the traits
without linking the database. Every existing `use phoenix_storage_surrealdb::…`
keeps compiling — nothing is renamed, nothing moves.

**5.2 Provider plugin.** The same crate registers a provider plugin
`phoenix.storage.surrealdb` that publishes every repository as a service:

```rust
// crates/platform/storage/phoenix-storage-surrealdb/src/plugin.rs — crate unchanged
impl PhoenixPlugin for SurrealStoragePlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("phoenix.storage.surrealdb", env!("CARGO_PKG_VERSION"))
            .category("platform", "storage")
            .capabilities(["storage.primary", "storage.schema", "storage.audit"])
            .provides([("storage.primary", STORAGE_CONTRACT_VERSION)])
    }
    async fn activate(&self, ctx: &PluginContext) -> Result<(), PluginError> {
        // one connection, one schema application — exactly today's path
        let repos = SurrealRepositories::open(&self.config).await?;
        repos.apply_schema().await?;
        ctx.publish_service("storage.primary", Arc::new(StorageService::new(repos)))?;
        Ok(())
    }
}
```

**5.3 Context resolution (SDK, ~80 lines).** `PluginContext::repository::<T>()`
looks up the `storage.primary` service and downcasts the requested contract object;
missing provider = startup failure with the V1 explicit-degraded policy. The host
composition marks the provider **required** (identical to today's
`linked_plugins.require(AuditRecorder::PLUGIN_ID)`).

**5.4 Schema contributions.** Plugins that need tables (superagent, work family)
stop shipping `schema.rs`/`storage` modules. They register declarative
contributions the storage provider validates, versions, and applies:

```rust
ctx.declare_schema(SchemaContribution::new("phoenix.superagent", SCHEMA_VERSION)
    .table("superagent_task", INCLUDE_STR!("../schema/superagent_task.surql"))
    .index("superagent_task_by_owner", INCLUDE_STR!("...")))?;
```

SurrealQL strings may live *beside* the plugin as `.surql` data files applied by
the storage owner — G3 enforces that no plugin executes queries itself.

**5.5 Migration of the 26 dependents** is mechanical and ratcheted: each crate
changes its existing `phoenix-storage-surrealdb` dependency to
`default-features = false, features = ["contracts"]` (same crate name, trait-only
build), resolves repositories through the context instead of host-constructed
handles, and shrinks the G2 baseline. Host construction sites (`serve.rs`,
`host-composition`) migrate to the catalog.

---

## 6. Crate-by-crate reclassification of `crates/plugins/` (C3 sweep)

| Current crate | Class | Action |
|---|---|---|
| `agents/phoenix-agent` | **plugin(s)** | keep — already ships runner/bots/delegation/experts middleware plugins; runner stays behind `agent.runtime` seam |
| `agents/phoenix-agent-runtime` | support | `shared/` (loop engine library; consumers must use the seam) |
| `agents/phoenix-agent-ai`, `-engine`, `-sdk`, `-telemetry`, `phoenix-context-management`, `phoenix-json-repair`, `phoenix-rig-agent` | support | `shared/phoenix-agent-support/…` (or absorbed into `phoenix-agent` where single-consumer) |
| `agents/phoenix-agent-eye` | plugin | keep (`phoenix.agent_eye`) |
| `delegation/phoenix-fleet` `-workforce` | plugin | keep |
| `delegation/phoenix-orchestrator` | plugin | keep; swap storage dep → contracts |
| `delegation/phoenix-subagents` | plugin | keep; version skew resolved (workspace dep, `=4.0.1`); route through contracts |
| `delegation/phoenix-swarm` | plugin | keep; fold `SwarmStore` into storage contracts |
| `desktop/phoenix-tui`, `-localization`, `-agent-terminal-ui` | mixed | `phoenix-tui` + `phoenix-tui-style/render/...` → `shared/`; make `phoenix.agent-terminal-ui` a real *surface* plugin or move to `hosts/` (decide in Phase B; zero-consumer crate → candidate for archive) |
| `diagnostics/phoenix-diagnostics`, `-notify` | support → decide | either give each a plugin identity (notify has operator-visible config) or move to `shared/` — decide by "independent enable/disable?" test |
| `diagnostics/phoenix-vitals` | plugin | keep (VitalsPlugin) |
| `goals/phoenix-goals-core` | plugin | keep (`phoenix.goals.core`); swap storage dep → contracts |
| `governance/phoenix-governance`, `-evals`, `-decisions` | plugin | keep |
| `governance/phoenix-hooks` | support | `shared/` (hook *library* executed by pipeline) |
| `learning/phoenix-evolution`, `-learning`, `-research` | plugin | keep |
| `learning/phoenix-harness` | support→plugin | has no impl today; either add plugin identity (it is independently configurable) or move to `shared/` |
| `memory/phoenix-memory` | plugin | keep (MemoryPlugin); extract `memory.backend` seam provider role |
| `memory/phoenix-graph-engine` | plugin | keep (GraphPlugin); reconcile codegraph/codeintel overlap per V1 audit list |
| `memory/phoenix-journal`, `-message-history` | plugin / support | journal keeps identity; message-history (JSONL writer) → support of journal, and is the *only* allowed non-Surreal durable store — flag for storage-family review |
| `models/phoenix-models` | **provider** | stays at original path & name; registers the `phoenix.models.router` provider plugin publishing `models.adapter`; catalog/usage plugins split out as consumer-facing plugins |
| `proactive/phoenix-proactive` | plugin | keep; remove dead `phoenix-events` dep (G4); goal-tracker converges on `goals.core` per V1 §2 |
| `proactive/phoenix-superagent` | plugin | keep; **port its `schema.rs` + `storage/repository.rs` to SchemaContribution + contracts (G3 flagship fix)** |
| `protocols/phoenix-a2a`, `-acp-macros`, `-gateway`, `-extensions` | plugin / macros / support | a2a plugin; acp-macros → macros class; gateway+extensions → support until they gain identity; `phoenix-acp` → `shared/` (AcpBackend is a library seam) |
| `protocols/phoenix-channels` | plugin | keep; promote to `plugins/channels/` family home; per-channel providers later (V1 §4) |
| `scheduling/phoenix-scheduler` | plugin | keep (includes cron+automations plugin modules) |
| `scheduling/phoenix-pipeline`, `-recipes`, `-lane`, `-workflow`, `-workflow-js` | support | `shared/` (workflow-js stays sandboxed QuickJS library; `WorkflowDriver` seam already exists) |
| `tools/phoenix-tools` | plugin | keep — `ToolBundlePlugin` is the tool-policy owner |
| `tools/phoenix-bash`, `-filesystem`, `-browser`, `-computer`, `-documents`, `-multimodal`, `-voice`, `-mcp`(wrapper) | plugin | keep each (independent grants) |
| `tools/phoenix-mcp` | support | `shared/phoenix-mcp/` (client+server library); tool wrappers stay in plugins |
| `tools/phoenix-apply-patch`, `-code-mode`, `-unified-exec`, `-command-analysis`, `-file-search`, `-file-watcher`, `-environments`, `-skills`, `-direct-tool-timing`, `-office` | support | `shared/` unless they get independent config/lifecycle (skills: likely future plugin — operator-toggleable) |
| `tools/phoenix-python` | stub | decide: implement or remove from members (one-comment crate) |
| `work/phoenix-kanban`, `-projects`, `-messages`, `-company`, `-groupchat`, `-bot` | plugin | keep all six; their `storage/` modules fold into SchemaContributions + contracts |

Result: `plugins/` becomes ~45 true plugins + declared supports; nothing "plugin-shaped"
stays outside, and nothing non-plugin stays inside undeclared.

---

## 7. `experimental/` and `compat/` decisions (needed for a clean end-state)

**7.1 `phoenix-brain-agent` (highest duplication risk).** Per V1 §5.2: do not
register wholesale. V2 adds the decision deadline: run the symbol inventory
(Phase 0 of V1), port *only* missing capabilities behind contracts into canonical
families, then archive the crate out of the auto-depend path (G8 already blocks
new plugin dependents). Until then it stays `experimental/`, non-default.

**7.2 `durable` family (6 crates).** One integration family → one plugin
entrypoint + support crates (V1 §5.3). V2 adds: if kept, it must consume
`storage.primary` like everyone else; its parallel run stores become
SchemaContributions. If it remains a test integration, move it under
`test-fixtures/` and drop from release profiles.

**7.3 `compat/` retirement (49 shims).** Mechanical, ratchet-gated:
1. Regenerate `CRATE_CATALOG.md` with each shim's *remaining importer list* (G6 output).
2. Migrate the 4 non-host importers first (`phoenix-http-client`, `phoenix-core-plugin-common`, `phoenix-direct-tool-timing`, `phoenix-agent-sdk`).
3. Migrate hosts (`phoenix-api`, `phoenix-cli`, `phoenix-host-composition`) to canonical names — largest but mechanical diff.
4. One authorized release deletes empty shims; G6 forbids the count rising again.
No shim is deleted before its importer list is empty — zero behavior risk.

---

## 8. Composition V2 — catalog-driven boot

```toml
# config/plugin_profile.toml (new; declarative, inspectable — replaces ~57 imperative sites)
[profile.default]
required  = ["phoenix.storage.surrealdb", "phoenix.security.core", "phoenix.audit.recorder", "phoenix.models.router"]
plugins = [
  { id = "phoenix.agent.runner",     grants = ["services.register"] },
  { id = "phoenix.superagent",       grants = ["tools.register", "tasks.spawn", "routes.register"] },
  { id = "phoenix.goals.core",       grants = ["services.register"] },
  { id = "phoenix.sessions.api",     grants = ["routes.register"] },
  # …one line per currently hand-constructed plugin; grants copied from today's code
]
```

`phoenix-host-composition` shrinks to: parse config → build builtin catalog
(static table, one line per plugin: `id → factory`) → resolve profile → validate
(V1 boot order steps 3–5) → mount. A **golden test** asserts the activated plugin
set, grants, and routes are byte-identical to today's for the default profile —
the composition change is behavior-preserving by construction.

---

## 9. Staged execution plan (maps onto V1's phases; V1 remains the process authority)

| Stage | Work | Gates closed | Risk |
|---|---|---|---|
| **A. Ratchets first** (no code motion) | Add G1–G8 to `phoenix-arch-tests` in *snapshot mode*; regenerate `CRATE_CATALOG.md` with roles/importers; fix G4 dead deps + G5 version skew (two one-line Cargo.toml changes) | G1–G8 active as ratchets | none — snapshot-only |
| **B. Storage seam vertical slice** | Add the `contracts` feature to `phoenix-storage-surrealdb` (name & path unchanged) and move 2 traits (goal, conversation) behind it; add SDK `ctx.repository::<T>()`; the storage plugin publishes them; migrate `phoenix-goals-core` + `phoenix-orchestrator` to trait-only deps as the two pilot consumers | G2 baseline shrinks by 2; contract-suite test runs an in-memory test provider against the same traits | low — additive, original names preserved |
| **C. Model seam** | `phoenix-model-contracts`; router publishes `models.adapter`; migrate 2 consumers (superagent executor, swarm LLM) off concrete `ModelRouter` | seam-provable provider swap test (V1 §10 acceptance) | low |
| **D. Catalog-driven composition** | builtin catalog table + `plugin_profile.toml`; golden-set equality test; fold `serve.rs` pushes in | G7 enforceable | medium — golden test is the safety net |
| **E. Purity sweep** | Execute §6 reclassification with `git mv`, package names unchanged; sessions API → `phoenix.sessions.api` route contributor; `shared/` moves | G1 at zero exceptions; G7 | medium — mechanical, one family per PR |
| **F. SurrealQL containment** | Port superagent + work-family schemas to SchemaContributions; G3 off snapshot | G3 | medium — needs storage-owner review per V1 §4 note |
| **G. Shim burn-down + experimental decisions** | §7.1–7.3; delete empty shims in the authorized release | G6 at zero | low |
| **H. Provider splits** (later) | Per-family model provider plugins, per-channel providers, WASM ABI decision per V1 §2.6 | — | deferred |

Each stage is independently shippable and reversible; stages A–C are the minimum
that makes "everything is a plugin" *true* rather than aspirational.

---

## 10. Why this end-state wins

1. **Every capability is replaceable through composition** — storage, models, sandbox included — with contract suites proving swaps (V1's Phase-4 exit criterion, finally reachable).
2. **The dependency graph gets simpler, not deeper**: 26 engine-level storage imports become trait-only deps on the original `phoenix-storage-surrealdb` name plus one provider registration; the model router's 11 concrete injections become a seam.
3. **The repo's own rules stop being aspirational**: single-schema-owner, no-hidden-stores, one-implementation-per-capability become grep-enforced gates instead of review-time conventions.
4. **Migration debt becomes visible and monotonic**: shims, dead deps, version skew, and experimental leakage can only shrink (ratchets), never regrow.
5. **Composition becomes data**: adding capability #164 is a profile line + a catalog row — not edits in two host crates.

*Supersedes: nothing. Extends: `PLUGIN_FIRST_CRATES_ARCHITECTURE_PLAN.md` §§4–8.
Authority on process, safety, and compatibility remains V1 + AGENTS.md.*
