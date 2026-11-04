# Memory System — Implementation Plan (`memory/`)

> **Mode:** Plan only. No existing code is modified or deleted. This document defines a
> brand-new, self-contained `memory/` folder at the project root that *adds* an advanced,
> plugin-based, reusable memory framework. Existing `crates/plugins/memory/phoenix-memory`,
> `crates/compat/utilities/phoenix-letta`, and `crates/platform/storage/phoenix-storage-surrealdb` are **referenced for
> design parity**, never rewritten.

---

## 1. Goal & design principles

Build a **memory framework** (not a single store) that covers *every* memory type an
agentic AI can have, organized so that each type, substrate, retrieval strategy and
lifecycle process is an independent, reusable **plugin**.

Principles:
1. **Additive only** — lives under `memory/`, never touches `crates/`.
2. **Plugin-first** — every backend, memory type, retrieval mode, and lifecycle process
   is a plugin registered through one `PluginRegistry`.
3. **Trait-based core** — a tiny engine-agnostic core (`core/`) defines types & traits;
   everything else implements them.
4. **Reusable & embeddable** — usable from Rust, via SDK, REST, gRPC, and CLI.
5. **Easy navigation** — one folder per concern, one file per responsibility, consistent
   naming (`<thing>_rs`, `<thing>_plugin.rs`, `store.rs`, `model.rs`, `tests.rs`).
6. **Parity with existing code** — reuses the *vocabulary* already proven in this repo:
   the `MemoryType` enum (27 variants), the `Tier` enum (5 cognitive tiers), Letta-style
   blocks/MemFS/dreaming, and SurrealDB graph/vector/temporal/trace patterns.

---

## 2. Relationship to the existing memory code (reference, do not fork)

| Existing (in `crates/`) | What we borrow | Where it lands in `memory/` |
|---|---|---|
| `phoenix-memory::MemoryType` (27 variants) | The canonical kind vocabulary | `core/kind.rs` (superset enum) |
| `phoenix-storage::Tier` (Episodic/Semantic/Procedural/Working/Prospective) | Cognitive tier backbone | `core/tier.rs` |
| `phoenix-letta` blocks + MemFS + dreaming | Standing-block & filesystem memory + consolidation | `memory_types/persona_self/`, `representations/filesystem_memfs/`, `lifecycle/consolidation/` |
| `phoenix-storage-surrealdb` graph/vector/temporal/trace | Substrate & retrieval strategies | `backends/surrealdb/`, `retrieval/*`, `representations/*` |
| `ContextWindowRepository`, conversation repo, semantic cache | Working/short-term/cache memory | `memory_types/working/`, `representations/cache/` |

The new `memory/` system can later *wrap* these as plugins (e.g. a `phoenix_memory_bridge`
plugin) without changing them.

---

## 3. High-level architecture (layered)

```
                ┌─────────────────────────────────────────────┐
   Callers ───► │  api/ (REST, gRPC) · cli/ · sdk/ (fluent)   │
                └───────────────────────┬─────────────────────┘
                                        ▼
                ┌─────────────────────────────────────────────┐
                │  core/  (types, traits, tiers, kind, record) │  ← engine-agnostic
                └───────────────────────┬─────────────────────┘
                                        ▼
   ┌───────────────┬───────────────────────────┬────────────────────────┐
   │ plugin/       │ memory_types/             │ lifecycle/              │
   │ (registry,    │ (one folder per memory    │ (consolidation, decay,  │
   │  manifest,    │  type: working, episodic, │  reconciliation,        │
   │  loader,      │  semantic, belief, …)     │  reinforcement, forget) │
   │  macros)      │                           │                        │
   └───────┬───────┴───────────┬───────────────┴───────────┬────────────┘
           ▼                   ▼                           ▼
   ┌───────────────┐  ┌──────────────────┐      ┌──────────────────────┐
   │ backends/     │  │ retrieval/       │      │ representations/      │
   │ (in_memory,   │  │ (bm25, vector,   │      │ (symbolic, vector,    │
   │  sqlite,      │  │  hybrid_rrf,     │      │  graph, memfs,        │
   │  surrealdb,   │  │  graph, temporal,│      │  tri_temporal,        │
   │  file_memfs,  │  │  exact_keyed)    │      │  provenance, cache,   │
   │  postgres)    │  │                  │      │  replay, bloom)       │
   └───────────────┘  └──────────────────┘      └──────────────────────┘
           ▼                   ▼                           ▼
   ┌──────────────────────────────────────────────────────────────────┐
   │ scope/ (owner, policy, access) · observability/ (trace, metrics)   │
   └──────────────────────────────────────────────────────────────────┘
```

---

## 4. Full folder & file structure

```
memory/
├── PLAN.md                         # this document
├── README.md                       # quick start, mental model
├── ARCHITECTURE.md                 # deep-dive on traits & data flow
├── MANIFEST.toml                   # framework version, default plugin set
├── core/                           # engine-agnostic foundation (no deps on backends)
│   ├── mod.rs
│   ├── types.rs                    # MemoryId, OwnerId, ScopeId, Timestamp, Version, Confidence
│   ├── record.rs                   # MemoryRecord<T>: value, tier, kind, provenance, temporal, state
│   ├── tier.rs                     # CognitiveTier enum (Episodic/Semantic/Procedural/Working/Prospective)
│   ├── kind.rs                     # MemoryKind enum (27+ kinds, superset of phoenix MemoryType)
│   ├── state.rs                    # LifecycleState (Active/Dormant/Expired/Proposed/Forgotten)
│   ├── provenance.rs               # SourceKind, SourceRef, Span, Lineage, Authority
│   ├── temporal.rs                 # Tri-temporal fields (observed_at/known_at/valid_from..to)
│   ├── context.rs                  # MemoryContext { owner, scope, tiers, policy }
│   ├── traits.rs                   # MemoryBackend, Store, Retriever, Embedder, Lifecycle, Plugin
│   └── errors.rs                   # MemoryError + typed results
│
├── plugin/                         # the plugin machinery
│   ├── mod.rs
│   ├── manifest.rs                 # PluginManifest { id, name, version, capabilities, deps }
│   ├── registry.rs                 # PluginRegistry: register/resolve by capability
│   ├── loader.rs                   # dynamic load (static + dynamic lib)
│   ├── capabilities.rs             # capability tokens (storage.graph, retrieval.vector, …)
│   └── macros.rs                   # #[memory_plugin] + #[derive(MemoryPlugin)]
│
├── backends/                       # storage backends — plugin architecture, SurrealDB ONLY
│   └── surrealdb/                  # the single implemented backend (local RocksDB / Mem / File engine)
│       ├── mod.rs  ├── store.rs  ├── schema.rs  ├── graph.rs  ├── vector.rs  ├── temporal.rs  ├── plugin.rs  └── tests.rs
│   # NOTE: the PluginBackend trait stays open; only SurrealDB is implemented per project constraint.
│
├── retrieval/                      # retrieval strategies — each a plugin
│   ├── exact_keyed/                # deterministic key/ID lookup (no model)
│   │   ├── mod.rs  ├── retriever.rs  ├── plugin.rs  └── tests.rs
│   ├── lexical_bm25/
│   │   ├── mod.rs  ├── retriever.rs  ├── plugin.rs  └── tests.rs
│   ├── vector_hnsw/
│   │   ├── mod.rs  ├── retriever.rs  ├── embedder.rs  ├── plugin.rs  └── tests.rs
│   ├── hybrid_rrf/                 # fused BM25 + vector (reciprocal rank fusion)
│   │   ├── mod.rs  ├── retriever.rs  ├── fuse.rs  ├── plugin.rs  └── tests.rs
│   ├── graph_traversal/            # 1–2 hop bounded expansion over typed edges
│   │   ├── mod.rs  ├── traverser.rs  ├── plugin.rs  └── tests.rs
│   └── temporal/                   # "what was true at time T"
│       ├── mod.rs  ├── retriever.rs  ├── plugin.rs  └── tests.rs
│
├── memory_types/                   # ONE FOLDER PER MEMORY TYPE (the catalog)
│   ├── working/                    # A2  current context / scratchpad
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── short_term/                 # A3  current-session
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── long_term/                  # A4  persistent
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── episodic/                   # B1  events/observations
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── semantic/                   # B2  facts/concepts
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── procedural/                 # B3  how-to/skills
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── prospective/                # B4  future intentions/reminders
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── reflective/                 # B5  lessons learned
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── affective/                  # B6  sentiment/rapport
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── declarative/                # B7  explicitly stated
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── conversational/             # C2  dialogue turns
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── summary/                    # C3  compressed context
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── preference/                 # C4  user/self prefs
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── persona_self/               # C5  identity/role blocks
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── goal/                       # C6  objectives/commitments
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── task_plan/                  # C7  steps/status
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── belief/                     # C8  uncertain world state
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── experience/                 # C9  outcomes/evidence
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── project/                    # C10 architecture/decisions
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── social_collaboration/       # C11 multi-agent
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── negative_avoidance/         # C12 do-NOT-reuse
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── spatial_structural/         # C13 file/repo topology
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── temporal/                   # C14 deadlines/ordering
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── confidence_uncertainty/     # C15 source reliability/conflicts
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── parametric_config/          # C16 model/adapter versions
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── event/                      # C17 log-style records
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── note_scratch/               # C18 free-form
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   ├── knowledge/                  # C1 entities/relations
│   │   ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│   └── shared_collective/          # E2 swarm/common
│       ├── mod.rs  ├── model.rs  ├── store.rs  ├── plugin.rs  └── tests.rs
│
├── representations/                 # storage SUBSTRATES (how memory is encoded)
│   ├── symbolic/        (mod.rs, encoder.rs, plugin.rs)
│   ├── vector/           (mod.rs, encoder.rs, plugin.rs)
│   ├── graph/            (mod.rs, encoder.rs, plugin.rs)
│   ├── document_chunk/   (mod.rs, chunker.rs, plugin.rs)
│   ├── key_value/        (mod.rs, store.rs, plugin.rs)
│   ├── filesystem_memfs/ (mod.rs, projection.rs, plugin.rs)
│   ├── tri_temporal/     (mod.rs, fields.rs, plugin.rs)
│   ├── provenance_trace/ (mod.rs, tracer.rs, plugin.rs)
│   ├── cache/            (mod.rs, invalidator.rs, plugin.rs)
│   ├── replay_buffer/    (mod.rs, buffer.rs, plugin.rs)
│   └── bloom/            (mod.rs, sketch.rs, plugin.rs)
│
├── lifecycle/                      # memory PROCESSES (how memory changes)
│   ├── consolidation/    (mod.rs, dreamer.rs, proposer.rs, plugin.rs)   # dreaming
│   ├── decay/            (mod.rs, scheduler.rs, plugin.rs)
│   ├── reconciliation/   (mod.rs, conflict.rs, plugin.rs)
│   ├── reinforcement/    (mod.rs, scorer.rs, plugin.rs)
│   ├── forgetting/       (mod.rs, purger.rs, plugin.rs)
│   └── proposal/         (mod.rs, approver.rs, plugin.rs)
│
├── scope/                          # ownership & access control
│   ├── mod.rs
│   ├── owner.rs         # OwnerId / ScopeId resolution
│   ├── policy.rs        # capability & visibility policy
│   └── access_control.rs# enforce-in-query scoping
│
├── observability/                 # traces, metrics, health
│   ├── mod.rs
│   ├── trace.rs         # recall/decision/response traces
│   ├── metrics.rs       # hits, latency, tier counts
│   └── health.rs        # integrity checks
│
├── api/                            # network surface
│   ├── mod.rs
│   ├── rest/           (mod.rs, routes.rs, handlers.rs)
│   └── grpc/           (mod.rs, service.rs, proto/)
│
├── cli/                            # command-line tool
│   ├── mod.rs
│   ├── main.rs
│   └── commands.rs     # memory write/list/search/dream/forget
│
├── sdk/                            # high-level fluent client
│   ├── mod.rs
│   └── client.rs       # MemoryClient with builder API
│
├── bridges/                        # adapters to EXISTING code (no edits to crates/)
│   ├── phoenix_memory_bridge/   (mod.rs, adapter.rs, plugin.rs)
│   ├── letta_bridge/            (mod.rs, adapter.rs, plugin.rs)
│   └── surrealdb_bridge/       (mod.rs, adapter.rs, plugin.rs)
│
├── examples/                      # runnable demos, one per concern
│   ├── hello_memory.rs
│   ├── episodic_timeline.rs
│   ├── semantic_search.rs
│   ├── dreaming.rs
│   └── swarm_shared.rs
│
├── tests/                          # cross-plugin integration tests
│   ├── integration.rs
│   └── parity_phoenix.rs          # assert parity with phoenix-memory vocabulary
│
└── benchmarks/
    └── retrieval_bench.rs
```

**Total: ~11 top-level subsystems, ~30 memory-type folders, ~10 backends/retrieval/representation plugins.**
Each `memory_types/*` folder follows the identical 5-file shape (`mod · model · store · plugin · tests`)
so navigation is uniform and any contributor can find anything in seconds.

---

## 5. Core abstractions (sketch)

```rust
// core/kind.rs — superset vocabulary (parity with phoenix-memory::MemoryType)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MemoryKind {
    Working, ShortTerm, LongTerm, Episodic, Semantic, Procedural,
    Prospective, Reflective, Affective, Declarative, Conversational,
    Summary, Preference, Persona, Goal, TaskPlan, Belief, Experience,
    Project, Social, Negative, Spatial, Temporal, Confidence, Parametric,
    Event, Note, Knowledge, Shared, Sensory,
}

// core/tier.rs — the 5 cognitive tiers (parity with phoenix-storage::Tier)
pub enum CognitiveTier { Episodic, Semantic, Procedural, Working, Prospective }

// core/record.rs — the universal memory record
pub struct MemoryRecord<T> {
    pub id: MemoryId,
    pub owner: OwnerId,
    pub scope: ScopeId,
    pub kind: MemoryKind,
    pub tier: CognitiveTier,
    pub value: T,
    pub provenance: Provenance,
    pub temporal: TriTemporal,
    pub confidence: Confidence,
    pub state: LifecycleState,
    pub embedding_status: EmbeddingStatus,
}

// core/traits.rs — the contracts every plugin implements
pub trait MemoryBackend { /* open/close/migrate */ }
pub trait Store<K: MemoryKind> { /* put/get/forget/list */ }
pub trait Retriever { /* search(mode, query) -> ranked hits */ }
pub trait Embedder { /* embed(text) -> Vec<f32> */ }
pub trait Lifecycle { /* consolidate/decay/reconcile/forget */ }
pub trait MemoryPlugin { fn manifest(&self) -> PluginManifest; fn register(self, &mut Registry); }
```

---

## 6. Plugin contract

- Every backend / retrieval mode / memory type / lifecycle process / representation is a
  `MemoryPlugin` exposing a `PluginManifest` (id, name, semver, `capabilities`, `deps`).
- `PluginRegistry` resolves plugins by **capability** (`storage.graph`, `retrieval.vector`,
  `memory.episodic`, `lifecycle.consolidation`, …), enabling composition without hard deps.
- `#[memory_plugin]` derive macro keeps boilerplate near zero.
- `MANIFEST.toml` lists the **default plugin set** so a fresh build is usable, while any
  plugin can be swapped (e.g. `surrealdb` ↔ `postgres`, `vector_hnsw` ↔ `vector_exact`).

---

## 7. Memory-type → folder mapping (the catalog)

Every kind from `core/kind.rs` has a `memory_types/<name>/` folder implementing that kind's
model + store + plugin, so adding a 31st memory type is "copy a folder, fill 5 files."

---

## 8. Naming conventions

| Concern | Pattern | Example |
|---|---|---|
| Folder (type) | `snake_case` noun | `episodic/`, `prospective/` |
| Core type | `PascalCase` | `MemoryRecord`, `CognitiveTier` |
| Trait | `PascalCase` verb-ish | `Store`, `Retriever`, `MemoryPlugin` |
| Plugin file | `<area>_plugin.rs` | `surrealdb_plugin.rs` |
| Store file | `store.rs` | `episodic/store.rs` |
| Model/schema | `model.rs` / `schema.rs` | `semantic/model.rs` |
| Test file | `tests.rs` | `vector_hnsw/tests.rs` |
| Constants | `SCREAMING_SNAKE` | `DEFAULT_RRF_K = 60` |

---

## 9. Phased implementation roadmap (execution order for the *next* step)

1. **Phase 0 — core/**: `types`, `record`, `tier`, `kind`, `state`, `provenance`, `temporal`,
   `context`, `traits`, `errors`. (No external deps; the contract everything builds on.)
2. **Phase 1 — plugin/**: `manifest`, `registry`, `loader`, `capabilities`, `macros`.
3. **Phase 2 — backends/surrealdb** (local RocksDB/Mem/File): prove the `PluginBackend` store
   trait end-to-end with graph + vector + temporal + lexical + traces. **This is the ONLY backend.**
4. **Phase 3 — retrieval/exact_keyed + lexical_bm25 + vector_hnsw + hybrid_rrf + graph_traversal +
   temporal**: prove every retrieval mode against SurrealDB.
5. **Phase 4 — memory_types/ (all 30)**: stamp the 5-file template per type, all backed by SurrealDB.
6. **Phase 5 — lifecycle/**: consolidation (dreaming), decay, reconciliation, reinforcement,
   forgetting, proposal.
7. **Phase 6 — representations/ + scope/ + observability/**.
8. **Phase 7 — api/ + cli/ + sdk/ + bridges/**: surface & integration with `crates/`.
9. **Phase 8 — examples/ + tests/ + benchmarks/**: validate & benchmark.

---

## 10. Example: an `episodic` memory-type plugin (illustrative)

```rust
// memory_types/episodic/plugin.rs
use crate::core::*;
use crate::plugin::*;

pub struct EpisodicPlugin;

#[memory_plugin]
impl MemoryPlugin for EpisodicPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest::new("memory.episodic", "1.0.0")
            .with_capability("memory.episodic")
            .with_tier(CognitiveTier::Episodic)
    }
    fn register(self, reg: &mut PluginRegistry) {
        reg.add_memory_type::<EpisodicStore>(MemoryKind::Episodic);
    }
}
```

---

## 11. Integration with existing code (future, non-destructive)

`bridges/` provides read/write adapters so the new `memory/` framework can **consume or mirror**
`phoenix-memory`, `phoenix-letta`, and `phoenix-storage-surrealdb` without editing them. This
keeps the plan fully additive: existing agents keep working; the new system opts in.

---

### Next step
On your approval, I will implement **Phase 0 (core/)** and **Phase 1 (plugin/)** first, then
proceed phase-by-phase, always adding files only. Tell me if you want a different language
(Rust lib vs TypeScript vs Python) for the `memory/` folder, or a specific backend to prioritize.
