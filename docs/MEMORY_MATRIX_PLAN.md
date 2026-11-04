# The Phoenix Memory Matrix — a complete agentic-memory superstructure

Branch: `feature/cognition-memory` · Crate: `crates/compat/utilities/phoenix-cognition` · Store: SurrealDB 3.3.4 (SurrealKV)

## Status

Implemented and compile-verified: `cargo check` passes for `phoenix-cognition`
(lib, lib-test, and both integration-test targets), `phoenix-agent`,
`phoenix-config`, `phoenix-arch-tests`, and `phoenix-storage-surrealdb`.

* **Test execution is pending a quiet machine.** The unit and integration tests
  are written but not yet *run*: linking the test binaries was interrupted
  repeatedly by `STATUS_STACK_BUFFER_OVERRUN` rustc crashes while another
  concurrent session saturated the machine's memory. When the machine is free,
  `cargo test -p phoenix-cognition` runs everything from a warm cache in minutes.
  The `schema_cognition.rs` suite is the one to watch first: it validates the two
  riskiest storage bets — the four `fn::memory::*` custom functions and the HNSW
  index over an optional embedding.

* **Deferred: the API-site wiring.** `phoenix-api` at this branch point does not
  compile for reasons that predate this branch (routes/delegation.rs references a
  `phoenix_agent::delegation` module another in-flight session has not committed).
  The cognition service is wired into `phoenix-agent` (`with_cognition`) and both
  CLI entry points; the `router_with_extras` site lands with that session's fix —
  the call is `phoenix_cognition::service_from_config(&config, owner, agent)` →
  `runner.with_cognition(service)`.

* **Base fixes carried:** this branch ports six one-line fixes (run_repository,
  group_graph_repository, agent_message_repository, project_repository ×2,
  runtime.rs scorecards) that exist only as uncommitted changes on the main
  checkout, so the branch compiles standalone.

## 0. Why this exists

Phoenix already ships a durable memory foundation (`phoenix-memory` records + hybrid
BM25/HNSW/RRF retrieval, `memory_item` taxonomy of 24 types, consolidation proposals,
`phoenix-letta` memory blocks / MemFS / dreaming, `phoenix-epistemic` belief decay and
contradiction detection). This plan adds the systems research says are still missing so
Phoenix covers **every documented variety of agent memory**, end to end, for the normal
bot, every subagent and every swarm — using SurrealDB to its full capacity, and falling
back to in-process engines only for algorithms a database cannot run (graph propagation,
bandits, schedulers, ring buffers).

Research basis (see §7): the CoALA memory taxonomy (working / episodic / semantic /
procedural), Generative Agents (memory stream scoring + reflection), Mem0 (fact
extraction + ADD/UPDATE/DELETE reconciliation), Zep/Graphiti (bi-temporal knowledge
graph, entity + community subgraphs, fact invalidation), HippoRAG (hippocampal indexing
via personalized PageRank), A-MEM (Zettelkasten agentic linking + memory evolution),
Letta/MemGPT (core memory blocks, sleep-time compute/dreaming), Voyager (skill library),
Hermes (memory providers + caller scoping), plus the standard cognitive-science set:
sensory/echoic buffers, short-term vs long-term horizons, prospective memory, affective
memory, metacognition, Ebbinghaus forgetting and spaced repetition.

## 1. The memory matrix (what exists → what is added here)

| # | Memory system | Status before | This branch |
|---|---|---|---|
| 1 | Working memory (CoALA scratch state) | ✅ `memory_working` KV | ➕ **paged** working set with capacity, pinning, spill-to-long-term (`memory_working_page`) |
| 2 | Episodic memory | ✅ `memory_episodic` | reused; episodes become KG extraction input |
| 3 | Semantic memory (SPO facts) | ✅ `memory_semantic` | linked into the entity graph |
| 4 | Procedural memory / skill library | ✅ `memory_procedural`, phoenix-skills | success-rate promotion/retirement hooks via forgetting engine |
| 5 | Prospective memory (intentions) | ✅ table | ➕ **cue engine**: time / keyword / context triggers checked per turn, `memory_cue_hit` log |
| 6 | Short-term / long-term horizons | ✅ types + decay | unified with Ebbinghaus retention below |
| 7 | Sensory / echoic buffer | type exists, no real buffer | ➕ in-process lock-free **ring buffer** with attention gate + write-behind snapshot (`memory_sensory_snapshot`) — the "own storage" piece |
| 8 | Conversational / summary / goal / task / preference / project / workspace / agent / shared / knowledge / temporal / event memory | ✅ `memory_item` types | reused as-is |
| 9 | Parametric + reflective meta classes | ✅ | reflective notes now link into the reflection tree |
| 10 | **Generative-Agents memory stream** (recency × importance × relevance) | partial (salience/importance fields) | ➕ exact composite scoring as SurrealQL `fn::memory::stream_score` + Rust reranker |
| 11 | **Reflection tree** (Park et al.) | consolidation exists, no tree | ➕ `memory_reflection` recursive tree, importance-threshold triggered |
| 12 | **Bi-temporal entity knowledge graph** (Zep/Graphiti) | edges only (`memory_rel`) | ➕ `memory_entity` nodes + `memory_fact` TYPE RELATION with `t_valid`/`t_invalid` event time vs `observed_at` ingestion time, invalidation propagation |
| 13 | **Community subgraph** (Graphiti clustering) | — | ➕ label-propagation community detection, `memory_community` with labels/summaries (own engine — no PPR/community operators in SurrealQL) |
| 14 | **HippoRAG multi-hop retrieval** | — | ➕ personalized-PageRank expansion seeded by top vector/BM25 hits, run over the fact graph (own engine) |
| 15 | **A-MEM agentic memory** (Zettelkasten links + evolution) | — | ➕ auto keywords/links on ingress, neighbor evolution on new notes |
| 16 | **Mem0-style reconciliation** | proposals exist | ➕ ADD/UPDATE/DELETE/NOOP verdicts drive fact state directly |
| 17 | **Sleep-time compute / dreaming** | letta dreaming | ➕ cognition dream orchestrator: extract → reconcile → reflect → generalize → forget, idle-time scheduled |
| 18 | **Forgetting**: Ebbinghaus decay | decay_enabled flag | ➕ full model: per-item decay rate, access-driven reinforcement, SM-2 spaced repetition scheduling, capacity eviction (LRU/K-tier), contradiction-driven refutation |
| 19 | **Adaptive retrieval (strategy bandit)** | fixed hybrid | ➕ UCB1 bandit over lexical / vector / hybrid / graph / ppr strategies from `memory_recall_trace` + usefulness feedback (`memory_recall_feedback`) |
| 20 | **Affective memory** | affect fields | ➕ per-agent mood state (`memory_affect_state`) with mood-congruent recall biasing |
| 21 | **Prospective cue engine** | — | see #5 |
| 22 | **Metamemory** | — | ➕ confidence calibration stats, known-unknown registry (`memory_unknown`), memory health report |
| 23 | **Entity / user profiles** (Mem0/Letta persona) | — | ➕ `memory_profile` distilled per entity/user/bot/project, auto-updated by dreaming, HNSW-searchable |
| 24 | **Swarm shared memory (blackboard)** | swarm message rows only | ➕ `memory_blackboard` topic board with write policies, revision/supersede, LIVE SELECT sync, CHANGEFEED replay |
| 25 | **Memory handoff to subagents** | letta-only | ➕ generic `memory_handoff` snapshots for any delegation |
| 26 | Hybrid lexical+vector retrieval | ✅ RRF in-DB | reused; now one strategy among the bandit's arms |
| 27 | Recall usefulness feedback loop | access counters | ➕ explicit feedback events feeding bandit + salience reinforcement |
| 28 | Causal memory (cause→effect links) | — | ➕ `memory_fact` edges with `kind='causes'` + direction-weighted PPR bias |
| 29 | Context budgeting | ✅ | extended to budget the new `<cognition-memory>` section |
| 30 | Time travel / versioned reads | SurrealKV versionstamps | ➕ best-effort `SELECT … VERSION` reads on blackboard/handoff replay, config-gated |

## 2. SurrealDB capacity map (what we deliberately use)

Already proven in this repo: `SCHEMAFULL` tables, `DEFINE FIELD` with `ASSERT`,
`FULLTEXT … ANALYZER phoenix_prose BM25 HIGHLIGHTS`, HNSW `DIMENSION 384 DIST COSINE`,
`TYPE RELATION` edges, `search::rrf()`, `CHANGEFEED`, record links / `RELATE`, typed SDK
queries only (no interpolated IDs), `.check()` on every statement.

Added by this branch:

* **Custom SurrealQL functions** — `fn::memory::recency`, `fn::memory::stream_score`,
  `fn::memory::ebbinghaus`, `fn::memory::affect_bias`: the decay/scoring math runs
  *inside* the engine so reranking crosses the wire once.
* **`TYPE RELATION` with bitemporal fields** — `memory_fact` edges carry event time
  (`t_valid`/`t_invalid`) and ingestion time (`observed_at`); invalidation is a write,
  never a delete, so history is queryable.
* **`LIVE SELECT`** on the swarm blackboard for cross-agent sync (same pattern the
  memory store already uses).
* **`CHANGEFEED`** on every new cognition table for replay/audit.
* **Second HNSW indexes** over entity and profile embeddings (separate tables, same
  384-dim cosine contract).
* **Composite indexes** for every hot read path (owner+scope+state, in+kind, parent).
* **`PERMISSIONS NONE`** kept consistent with the existing memory tables (Phoenix scopes
  by `owner_id` in the query layer, as today).

What SurrealDB cannot do, Phoenix runs as **its own in-process engines** (per the storage
rule in `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs`: SurrealDB stores the data, custom
code computes what SurrealQL cannot express):

1. Personalized PageRank (`hippo.rs`) — reads the fact graph in one query, walks in Rust.
2. Label-propagation communities (`communities.rs`) — same.
3. UCB1 bandit (`bandit.rs`) — stats live in `memory_bandit`, selection is Rust.
4. Ebbinghaus/SM-2 schedulers (`forgetting.rs`) — pure math, durable state on records.
5. Sensory ring buffer (`sensory.rs`) — bounded in-process memory with attention gating;
   durable snapshots land in `memory_sensory_snapshot`.
6. Trigram fuzzy entity matching (`graph.rs`) — no risky new analyzer syntax; Rust
   trigram similarity over names fetched by normalized-prefix candidates.

## 3. Crate layout: `crates/compat/utilities/phoenix-cognition`

```
phoenix-cognition/
  Cargo.toml            deps: phoenix-core, phoenix-config, phoenix-memory, phoenix-models,
                        phoenix-storage-surrealdb, surrealdb 3.3.4 (same feature set), chrono,
                        serde, serde_json, sha2, thiserror, tokio, tracing, uuid, async-trait
  src/lib.rs            CognitionService facade + docs
  src/types.rs          shared records (EntityRecord, FactRecord, ReflectionRecord, …)
  src/graph.rs          bi-temporal entity KG: upsert_entity, assert_fact, invalidate_fact,
                        extract (heuristic SPO + optional LLM), fuzzy entity match
  src/hippo.rs          personalized PageRank multi-hop retrieval
  src/communities.rs    label propagation + community summaries
  src/zettel.rs         A-MEM linking + evolution
  src/stream.rs         memory-stream scoring (recency×importance×relevance) + reranker
  src/reflection.rs     reflection tree growth + importance threshold
  src/forgetting.rs     Ebbinghaus retention, SM-2 scheduling, eviction sweeps
  src/bandit.rs         UCB1 strategy selection + feedback updates
  src/affect.rs         mood state, congruence bias
  src/metamemory.rs     calibration, known-unknowns, health report
  src/prospective.rs    cue engine (time/keyword/context triggers)
  src/blackboard.rs     swarm shared memory with write policies + live sync
  src/profiles.rs       entity/user profile distillation
  src/sensory.rs        ring buffer + attention gate
  src/working.rs        paged working set
  src/handoff.rs        subagent memory snapshots
  src/dream.rs          sleep-time orchestrator (extract→reconcile→reflect→generalize→forget)
  src/service.rs        CognitionService: on_turn_start / on_turn_end / recall / sleep
  src/repo.rs           typed SurrealDB access for all cognition tables
  src/tests/…           unit tests; tests/ integration with SurrealEngine::open_in_memory
```

Dependency-boundary entries are added to `crates/kernel/phoenix-arch-tests/boundaries.toml`
(`phoenix-cognition → phoenix-config, phoenix-core, phoenix-memory, phoenix-models,
phoenix-storage-surrealdb`) and `phoenix-agent` gains `phoenix-cognition`.

## 4. Runtime integration (minimal blast radius)

* `AgentRunner` already assembles `memory_context` per step (`phoenix-agent/src/lib.rs`,
  `recall_context` ~line 3641) and runs turn-end work (`remember_turn` ~3821,
  `run_dream` ~2744). This branch adds an `Option<CognitionService>` field:
  * **per step**: `cognition_context()` appends a fenced `<cognition-memory>` block —
    top memory-stream records, expanded multi-hop facts (PPR), active profile lines,
    due prospective cues, mood note, known-unknowns — budgeted through the existing
    context budgeter and framed as untrusted reference data like today's memory text.
  * **per turn end**: `on_turn_end()` records the episode, extracts entities/facts
    (heuristic first, LLM if configured), links Zettel notes, updates profiles, fires
    prospective cues, updates affect from turn outcome, logs recall feedback.
  * **sleep time**: after N turns or idle, `dream()` runs the orchestrator
    (reconcile → reflect above the importance threshold → communities → forget sweeps →
    bandit stats refresh). Reuses the existing `DreamCounter` cadence.
* Config: new `[memory.cognition]` section (`phoenix-config::MemoryConfig::cognition`)
  with per-subsystem toggles, all defaulted **on** for pure-Rust subsystems and **off**
  for LLM-dependent ones, weights for stream scoring, half-life defaults, bandit `c`,
  blackboard policies.

## 5. Storage schema delta (SurrealQL, appended in `schema.rs`)

New tables (all `SCHEMAFULL`, `CHANGEFEED`, `PERMISSIONS NONE`, owner-scoped):
`memory_entity`, `memory_fact` (RELATION IN memory_entity OUT memory_entity),
`memory_reflection`, `memory_community`, `memory_profile`, `memory_affect_state`,
`memory_blackboard`, `memory_bandit`, `memory_recall_feedback`, `memory_unknown`,
`memory_cue_hit`, `memory_sensory_snapshot`, `memory_working_page`, `memory_handoff`.

New indexes: entity `(owner_id, scope, name_normalized) UNIQUE` + FTS on `name_normalized`;
fact `(in, kind)`, `(out, kind)`, `(t_valid)`; reflection `(owner_id, scope, depth)` +
`(parent)`; profile `(owner_id, scope, kind, subject) UNIQUE` + HNSW on `embedding`;
blackboard `(swarm_id, topic, key) UNIQUE` + `(swarm_id, updated_at)`; bandit
`(owner_id, scope, strategy) UNIQUE`; feedback `(trace_id)`; unknown `(owner_id, scope, state)`.

New functions: `fn::memory::recency(ts, half_life_days)`,
`fn::memory::stream_score(recency, importance, relevance, w_r, w_i, w_rv)`,
`fn::memory::ebbinghaus(strength, last_reinforced, now, decay_rate)`,
`fn::memory::affect_bias(score, item_valence, mood_valence, bias)`.

## 6. Test strategy

* Pure-Rust unit tests: stream scoring, Ebbinghaus/SM-2, bandit UCB1, PPR on synthetic
  graphs, label propagation, trigram match, ring-buffer gating, affect bias — no DB.
* Integration tests against `SurrealEngine::open_in_memory()` (the established
  `surreal_*.rs` pattern): schema applies, entity/fact upsert + invalidation history,
  PPR end-to-end on a seeded graph, blackboard revision + supersede, profiles, cue
  firing, handoff round-trip, dream orchestrator on a seeded corpus.
* Arch gates must pass: boundary matrix + declared-crate completeness.

## 7. Research references

* CoALA — Sumers et al., *Cognitive Architectures for Language Agents*, arXiv:2309.02427
* Generative Agents — Park et al., arXiv:2304.03442 (memory stream, reflection)
* Zep/Graphiti — Rasmussen et al., arXiv:2501.13956 (bi-temporal KG, communities)
* HippoRAG — Gutiérrez et al., arXiv:2405.14831 (PPR retrieval)
* A-MEM — Xu et al., arXiv:2502.12110 (Zettelkasten agentic memory)
* Mem0 — Chhikara et al., arXiv:2504.19413 (fact reconciliation)
* MemGPT/Letta — Packer et al., arXiv:2310.08560 (core memory, sleep-time compute)
* Voyager — Wang et al., arXiv:2305.16291 (skill library)
* Letta sleep-time compute — arXiv:2504.13171
* Memory benchmarks/awesome lists: LongMemEval, awesome-agent-memory-papers
