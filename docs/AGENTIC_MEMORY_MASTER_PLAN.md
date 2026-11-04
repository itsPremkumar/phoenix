# The Phoenix Agentic Memory Master Plan — every memory form, at the most advanced level

Branch: `feature/cognition-memory` · Crate: `crates/compat/utilities/phoenix-cognition` · Store: SurrealDB 3.3.4 (SurrealKV)
Predecessor: [MEMORY_MATRIX_PLAN.md](MEMORY_MATRIX_PLAN.md) (phase 1, shipped in this branch).

This plan covers the complete researched landscape of agentic memory — the
cognitive-science taxonomy (CoALA + the 7-type extension), the knowledge
structures, the lifecycle operations, the retrieval mechanisms, the multi-agent
patterns, the harness-level memory surfaces, and the MemOS-style abstraction —
and says for each: what phoenix already has, what phase 2 (this document)
upgrades to the most advanced form, and what is deliberately deferred with the
reason.

---

## 0. Status legend

- **advanced** — shipped in this branch at the research-grade level described.
- **basic → advanced (phase 2)** — a basic version existed; this phase upgrades it.
- **new (phase 2)** — did not exist; built in this phase.
- **deferred** — consciously not built, with the reason.

## 1. The master status matrix

| # | Memory form | Phoenix state | Phase-2 action | SurrealDB features used |
|---|---|---|---|---|
| 1 | Working memory | advanced (paged set, pinning, budget) | kept; `os.rs` coordinates it | SCHEMAFULL UPSERT |
| 2 | Episodic memory | advanced (`memory_episodic` + turn ingestion) | kept | CHANGEFEED |
| 3 | Semantic memory (SPO) | advanced (`memory_semantic` + fact graph) | kept | RELATION, indexes |
| 4 | Procedural memory / skills | **basic** (static `memory_procedural` rows) | **new `skills.rs`**: Voyager-style library — candidates from successful episodes, semantic lookup, success-rate promotion/retirement, outcome ledger | FTS BM25 + HNSW + events |
| 5 | Prospective memory | advanced (cue engine + cooldown) | kept | count/audit tables |
| 6 | Sensory memory | advanced (echoic ring + attention gate) | kept; wired through `os.rs` | snapshot table |
| 7 | Emotional/affective memory | advanced (mood state + congruent bias) | kept | state table |
| 8 | Short/long-term horizons | advanced (Ebbinghaus + SM-2 + eviction) | kept | UPDATE sweeps |
| 9 | Temporal/bi-temporal memory | advanced (t_valid/t_invalid fact edges) | kept | RELATION + datetimes |
| 10 | Entity KG | advanced (nodes + typed edges + invalidation) | kept | RELATION, HNSW, FTS |
| 11 | Hippocampal retrieval (PPR) | advanced (`hippo.rs`) | kept | graph projection |
| 12 | Communities | advanced (label propagation) | kept | replace-on-generation |
| 13 | Agentic memory (A-MEM) | advanced (`zettel.rs` linking + evolution) | kept | RELATE edges |
| 14 | Memory-stream scoring | advanced (`stream.rs`) | kept | `fn::memory::stream_score` |
| 15 | Reflection tree | advanced (`reflection.rs`) | kept | recursive tree table |
| 16 | Forgetting | advanced (decay/SM-2/eviction) | kept | UPDATE sweeps |
| 17 | Adaptive retrieval bandit | advanced (UCB1 over 5 arms) | kept | stats table |
| 18 | Affect-biased recall | advanced | kept | `fn::memory::affect_bias` |
| 19 | Metamemory | advanced (unknowns + Brier) | **upgraded**: `memory_calibration` ledger turns spot-check Brier into a *running calibration* the agent can be scored on | ledger table + aggregate |
| 20 | Prospective cue engine | advanced | kept | audit table |
| 21 | Swarm blackboard | advanced (keyed revisions, supersede) | **upgraded**: push subscribers via `LIVE SELECT` streams | LIVE SELECT |
| 22 | Profiles | advanced (dedupe + distill) | kept | FTS + versioning |
| 23 | Memory handoffs | advanced | kept | state machine |
| 24 | Hierarchical summaries | **basic** (flat `memory_summary` rows) | **new `hierarchy.rs`**: multi-resolution tree — L0 episodes → L1 window rollups → L2 thread → L3 lifetime distillations, each searchable and budget-renderable | FTS, parent links |
| 25 | Theory-of-mind memory | **none** | **new `tomind.rs`**: per-observer models of collaborators — trust EMA, reliability ledger, skill tags, collaboration counts | unique-key state table |
| 26 | Causal memory | **partial** (`causes` edge kind exists, unused) | **new `causality.rs`**: cause chains, root-cause walks, effect expansion over `causes` edges | graph queries (in/out + kind) |
| 27 | Agentic retrieval (model-called memory tools) | **none** (recall was framework-driven only) | **new `tools.rs`**: a dispatchable tool vocabulary (`memory_search/write/forget/reflect/link/cause_chain`, `skill_lookup/record`, `board_read/write`, `profile_get`, `unknown_remember/resolve`, `handoff_push/pull`, `export/import`) so the model itself decides when to consult and write memory | all of the above |
| 28 | Contextual compression | **basic** (truncate-based budgets) | **new `compress.rs`**: LLM compression of recall blocks with an extractive fallback ranked by query-term overlap | — |
| 29 | Memory import/export | **none** | **new `portable.rs`**: full-fidelity JSON bundle of every cognition table per owner/scope, with skip-existing merge on import | batch reads, natural-key merge |
| 30 | MemOS-style coordinator | **none** (buffers coordinated ad hoc) | **new `os.rs`**: one tick that pages sensory→working, enforces the cross-buffer budget, spills evictions into hierarchy L1, and reports residency | coordinates existing tables |
| 31 | History time-travel | **none** | **new (repo)**: `SELECT … VERSION` reads against the SurrealKV versionstamps (test-gated) | VERSION clause |
| 32 | Derived-state automation | **none** (all writes imperative) | **new (schema)**: a `DEFINE EVENT` that writes a fact-invalidation audit row — history without a polling sweeper | DEFINE EVENT |
| 33 | DiskANN (large-scale ANN) | **deferred trial** | probe statement in tests only; adopted into the schema only if it applies cleanly (the build carries `--cfg diskann`) | DISKANN index |
| 34 | Spatial memory | **deferred** | phoenix has no spatial task surface; SurrealDB `GEOMETRY` is available if one appears | GEOMETRY type |
| 35 | Governance/consent on cognition tables | **basic** (preferences only) | phase 2 keeps the existing preference consent model; extending row-level governance to all cognition tables is deferred to the trust-layer work | PERMISSIONS (existing posture) |

## 2. The four architecture bets in this phase

### 2.1 Skills become a living library (Voyager, upgraded)
`memory_skill` rows move through `candidate → active → retired` driven by their
own outcome ledger: a candidate is created when an episode records a repeatable
procedure, promoted after `promote_successes` consecutive successes, retired
after `retire_failures` consecutive failures. Lookup is hybrid — BM25 over the
name/description and HNSW over the description embedding — and
`fn::memory::stream_score` weights the shortlist. A skill's `steps` stay
parameterized (JSON), so a retrieved skill is a plan to execute, not prose to
imitate.

### 2.2 Summaries become a tree (multi-resolution recall)
`memory_hierarchy` gives recall a resolution knob. L1 nodes roll up episodes
inside a time window; L2 nodes roll up L1s per thread; L3 is the lifetime
distillation. Recall prefers the *highest* resolution that fits the remaining
context budget — the same content budget renders one L3 paragraph or eight L1
bullets. Dream rollups keep the tree current; FTS makes every level searchable.

### 2.3 The model gets memory tools (agentic retrieval)
`tools.rs` defines the dispatch vocabulary. The agent stops being a passive
consumer of framework-assembled context: it can search, write, forget, link,
reflect, ask for causal chains, consult its skill library, read/write its
swarm's board, and export/import memory. The framework keeps a floor (stream
scoring + graph expansion still assemble automatically), and the tools sit on
top — the pattern the industry is converging on.

### 2.4 One coordinator for the buffers (MemOS, phoenix-sized)
`os.rs` is deliberately small: a tick that (1) promotes attended sensory
entries into the working set, (2) enforces the working budget (evictions
landing as hierarchy L1 nodes so a spill is a demotion, not a loss), (3)
snapshots the ring, and (4) reports residency — what is resident, in which
buffer, at what byte cost. It is an orchestration seam, not a new store.

## 3. Schema delta (phase 2, appended to `COGNITION_SCHEMA`)

- `memory_skill` — name/name_normalized (unique per owner+scope), description,
  steps (JSON), triggers, status `candidate|active|retired`, success/failure
  counters, version, embedding (HNSW), FTS on name+description.
- `memory_hierarchy` — level 0..3, parent_id, content, covers_from/to,
  source_ids, token_count, embedding (HNSW), FTS on content.
- `memory_agent_model` — (owner, scope, subject_agent, observer_agent) unique;
  trust (EMA), skill_tags, reliability_events (JSON ledger), collaboration_count.
- `memory_calibration` — kind `recall|claim`, predicted_confidence, outcome
  (option<bool>), brier; the running mean is the agent's calibration score.
- `memory_fact_event` — an audit tombstone written by `DEFINE EVENT
  memory_fact_invalidate` whenever a fact's `t_invalid` transitions from NONE:
  invalidation becomes an *event* the database emits, not a sweep cron.
- Time-travel reads (`SELECT … VERSION`) and a live-query subscriber for the
  blackboard are repo methods; the DiskANN probe is test-only.

## 4. Config delta (`[memory.cognition]`)

New toggles, all defaulted on except the LLM-dependent ones:
`skills` (+ `skill_promote_successes: usize = 3`, `skill_retire_failures: usize = 2`),
`hierarchy` (+ `hierarchy_window_hours: u64 = 24`), `tomind`, `causality`,
`compress`, `memory_os`, `portable`. The dream orchestrator gains two stages:
skill promotion/retirement and hierarchy rollup.

## 5. Test strategy

- Unit: trust EMA math, skill status transitions, causal chain walks on a
  synthetic graph, compression fallback ranking, tool dispatch routing,
  bundle round-trip shape.
- Integration (in-memory engine): skill lifecycle end-to-end, hierarchy
  rollup + budget render, agent-model updates, calibration ledger stats,
  export → wipe → import → same counts, the fact-invalidation event firing,
  the blackboard `LIVE SELECT` stream opening, and the `VERSION` time-travel
  read (each SurrealDB 3.x feature is exercised on the real engine before it
  is trusted).
- The DiskANN probe runs as a standalone test; only a green probe would move
  it into the shipped schema.

## 6. Risks and guards

- **Event recursion**: the invalidation event's `THEN` writes to a different
  table, so it cannot re-trigger itself.
- **VERSION time-travel** is SurrealKV-specific; the repo method degrades to a
  regular read when the engine rejects the clause (config/test-gated).
- **Tool vocabulary growth** is the ratchet risk: `tools.rs` is a fixed enum +
  dispatch, so adding a verb is a compile-checked change, not a string match.
- **LLM-dependent paths** (hierarchy L3 distillation, compression) degrade to
  extractive fallbacks exactly like the phase-1 reflection/profile paths.
