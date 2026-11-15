# Advanced Multi-Agent Graph Engineering Implementation Plan for Phoenix

**Status:** Master Architecture & Implementation Plan  
**Engine:** SurrealDB `4.0.1` (`SurrealKV` + `SurrealMX`/`kv-mem` + `HNSW` + `DISKANN` + `LIVE SELECT` + `CHANGEFEED`)  
**Target Domain:** Local-First Phoenix AI Agent — Bot Mode, Swarms, Company OS, Projects, `phoenix-graph-engine`, `phoenix-memory`, `phoenix-storage-surrealdb`, and `phoenix-mcp`.

---

## 1. Vision & Architectural Synthesis

This plan unifies **Graph Engineering** (control topologies + shared knowledge graphs) with **SurrealDB 4.0**'s local-first multi-model engine so Phoenix's **Bot Mode, Swarms, Company OS, and Projects** operate as a single, self-consistent, multi-agent cognitive system on consumer hardware (6–16 GB RAM, zero cloud dependency).

### The Two Graph Layers
1. **Control & Coordination Graph (How Bots Collaborate):**
   - **Task & Dependency DAGs** (`task`, `task_dep`, `swarm`, `swarm_member`, `task_swarm`) for Supervisor-led orchestration.
   - **Typed Peer-to-Peer Handoffs** (`project_handoff` + `handoff_grounded_in`) with cycle/budget guardrails for Swarm collaboration.
   - **Reactive Blackboard & Lock Graph** (`memory_blackboard`, `project_lock`, `project_conflict`, `project_presence`) driven by `LIVE SELECT` (`db.select().live()`) push wakeups.
2. **Shared Knowledge Graph & GraphRAG (What Bots Know & Reason Over):**
   - **Entity-Resolved Knowledge Graph (ERKG)** with strict ontology constraints and continuous Entity Resolution (ER).
   - **Hierarchical Leiden Communities** (`kg_community`) for Global/Thematic search across Company OS & large codebases.
   - **HippoRAG Personalized PageRank (PPR)** for multi-hop causal reasoning over sparse graphs.
   - **Tri-Temporal Memory & Multi-Bot Consensus** (`MemorySubstrate` + `corroborated_by` + `uncertain_about` + `VERSION $at`).

---

## 2. Three-Tier Local-First Storage & Memory Stack

| Tier | Engine / Index | Tables / Scope | Purpose |
| :--- | :--- | :--- | :--- |
| **Tier 1: Hot Ephemeral** | `SurrealMX` (`mem://` / `kv-mem`) | `scratchpad`, transient `project_presence`, active swarm locks | Microsecond lock-free MVCC; zero SSD write amplification. Cleared on task end; insights promoted via `promote_to_durable`. |
| **Tier 2: Warm Active** | `SurrealKV` + `HNSW` (`F16`/`F32`) + `BM25` | `memory_item`, `memory_vector`, `kg_entity`, `project_handoff`, `swarm` | Sub-millisecond semantic + lexical recall, ACID multi-bot writes, and `VERSION $at` time-travel debugging. |
| **Tier 3: Cold / Massive** | `SurrealKV` + `DISKANN` (`F16`/`F32`) + `BM25` | `memory_item_archive`, `phoenix_company_document`, `project_decision`, `rag_node`, `kg_community` | Disk-backed ANN with bounded RAM cache (`diskann_cache_size_mb`); scales to millions of local chunks without OOM. |

---

## 3. Advanced Graph Engineering Modules (Phased Plan)

### Phase A: Rigid Ontology & Continuous Entity Resolution (ERKG)
**Problem Solved:** Prevents duplicate entities (*"Phoenix API"*, *"phoenix-api"*, *"API host"*) from fragmenting the graph and breaking multi-hop reasoning.

* **Target Crates:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs`
  * `crates/plugins/memory/phoenix-graph-engine/src/er/` (new module)
* **Schema (`SurrealQL`):**
  * `kg_entity` (`SCHEMAFULL`): `record_id`, `owner_id`, `scope`, `canonical_name`, `entity_type` (`ASSERT $value IN ['person','bot','project','company','file','symbol','concept','decision','service']`), `aliases` (`array<string>`), `embedding` (`option<array<float>>` + `HNSW DIMENSION 384 DIST COSINE`), `confidence`, `source_ref`, `created_at`, `updated_at`.
  * `kg_entity_fts`: `FULLTEXT ANALYZER phoenix_prose BM25` on `canonical_name, aliases`.
  * `kg_edge` (`TYPE RELATION IN kg_entity OUT kg_entity`): `predicate` (`ASSERT` controlled vocabulary: `owns`, `depends_on`, `implements`, `contradicts`, `supports`, `supersedes`, `authored_by`, `blocks`), `confidence`, `bot_id`, `valid_from`, `valid_until`.
* **3-Stage Entity Resolution Pipeline on Ingest:**
  1. **Stage 1 (Blocking):** Query `kg_entity_fts` (`@0@`) + normalized alias exact match to get top-20 candidates.
  2. **Stage 2 (Hybrid Scoring):** Score candidates using `0.5 * cosine(emb) + 0.3 * bm25_norm + 0.2 * jaccard(1-hop_neighbors)`.
  3. **Stage 3 (Decision Gate):**
     - Score `>= 0.90`: Auto-merge into existing `kg_entity`, append new alias, reinforce `confidence`.
     - Score `0.75..0.90`: Create separate entity + `uncertain_about` edge for human/meta-agent review.
     - Score `< 0.75`: Create distinct `kg_entity`.

---

### Phase B: Hierarchical Leiden Community Detection & Global Search
**Problem Solved:** Enables **Global Search** (*"What are the overarching architectural risks across all 5 projects in this Company?"*) where local vector chunks fail.

* **Target Crates:**
  * `crates/plugins/memory/phoenix-graph-engine/src/leiden.rs` (pure Rust Leiden clustering over `kg_entity` + `kg_edge`)
  * `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs` (`kg_community` table)
* **Implementation:**
  1. **Incremental Trigger via `CHANGEFEED`:** Use `ChangefeedPipeline` (`SHOW CHANGES FOR TABLE kg_entity SINCE $cursor`) to detect dirty subgraphs instead of re-clustering the whole DB.
  2. **Multi-Level Clustering:** Run Leiden at resolutions producing Level 0 (fine-grained modules/topics), Level 1 (subsystems/teams), and Level 2 (Company/Project macro-themes).
  3. **Community Reports (`kg_community`):** Store `community_id`, `level`, `title`, `summary`, `member_ids`, `embedding` (`DISKANN DIMENSION 384 DIST COSINE TYPE F16`), and `FULLTEXT BM25`.
  4. **Global Map-Reduce Query:** Match top-$K$ ($K \le 8$) `kg_community` summaries via `search::rrf()` and synthesize a global answer without reading thousands of raw chunks.

---

### Phase C: HippoRAG Personalized PageRank (PPR) & Recursive Pathfinding
**Problem Solved:** Solves sparse multi-hop reasoning (*"How does Bug X in Crate A impact Deliverable Y owned by Bot B?"*) in milliseconds.

* **Target Crates:**
  * `crates/plugins/memory/phoenix-graph-engine/src/ppr.rs` (sparse Personalized PageRank solver)
  * `crates/platform/storage/phoenix-storage-surrealdb/src/memory_substrate.rs` (`recall_deep_context`, `shortest_memory_path`)
* **Implementation:**
  1. **Seed Extraction:** Extract entities/keywords from the agent's query and match seed `kg_entity` / `memory_item` nodes via `HNSW` + `BM25`.
  2. **2-Stage Traversal:**
     - **Fast Path (SurrealQL Native):** Use `{1..3}` recursive arrows and `{..+shortest=$target}` for bounded depth & shortest causal path queries directly in SurrealDB.
     - **Deep Associative Path (HippoRAG PPR):** Fetch the 2–3 hop weighted adjacency subgraph (`kg_edge`, `linked_to`, `decision_grounded_in`, `handoff_grounded_in`) into Rust and run 15–20 iterations of **Random Walk with Restart** ($\alpha = 0.15$) from the seed nodes.
  3. **Strict Context Budget:** Return top-$K$ ($K \le 10$) highest-PPR nodes + their connecting edges to prevent LLM context bloat.

---

### Phase D: Adaptive Agentic GraphRAG Router
**Problem Solved:** Eliminates one-size-fits-all RAG latency by routing each query to the cheapest, highest-precision retrieval strategy.

* **Target Crates:**
  * `crates/plugins/memory/phoenix-memory/src/retrieval/agentic_router.rs`
* **Routing Strategies:**
  1. **`DirectHybrid`:** Simple factual/symbol lookup → `HNSW`/`DISKANN` + `BM25` (`search::rrf()`).
  2. **`MultiHopPpr`:** Causal/dependency/impact query → Seed matching + HippoRAG PPR + `{..+shortest}`.
  3. **`GlobalCommunity`:** Broad thematic/cross-project summary → Leiden `kg_community` map-reduce.
  4. **`TemporalAudit`:** Historical/counterfactual query → SurrealKV `VERSION $at` + `supersedes` chain.
  5. **`GraphHardFilter`:** Always resolve structural constraints (`company_id`, `project_id`, `bot_id`, `is_currently_valid = true`) in the graph *before* vector/BM25 scoring.

---

### Phase E: Multi-Agent Control Graph (Bot Mode, Swarms, Company OS, & Projects)
**Problem Solved:** Coordinates multiple specialized bots (Planner, Researcher, Coder, Reviewer, Verifier) with zero race conditions, zero polling, and bounded token budgets.

* **Target Crates:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/live_hub.rs` (`BotCollaborationWatcher`)
  * `crates/platform/storage/phoenix-storage-surrealdb/src/company_project_recall.rs` (`CompanyProjectGraphStore`)
  * `crates/plugins/work/phoenix-bot/`, `phoenix-company/`, `phoenix-projects/`, `crates/plugins/delegation/phoenix-swarm/`
* **Mechanics:**
  1. **Hybrid Supervisor + Swarm Topology:**
     - **Supervisor (`swarm` + `task_dep`):** Enforces DAG ordering and durable `project_checkpoint` snapshots at every state transition.
     - **Swarm Handoffs (`project_handoff`):** Bots transfer control with **cycle & budget guardrails** (`hop_count <= max_handoffs`, `visited_bots` check, token budget cap).
  2. **Graph-Grounded Handoffs (Zero Bloat):**
     - Sending Bot links relevant facts via `RELATE $handoff->handoff_grounded_in->$memory`.
     - Receiving Bot wakes via `BotCollaborationWatcher` (`db.select("project_handoff").live()`) and calls `recall_handoff_context` to pull only the 1–2 hop grounded subgraph.
  3. **Atomic Resource Locks (`project_lock`):**
     - File edits and external actions acquire a `project_lock` inside a `BEGIN TRANSACTION ... COMMIT TRANSACTION` block; contention creates a `project_conflict` and wakes the orchestrator via `LIVE SELECT`.
  4. **Multi-Bot Epistemic Consensus:**
     - Individual bots write `pillar = 'experiential'` observations (`record_bot_observation`).
     - Contradictions preserve both records under an `uncertain_about` edge.
     - Independent confirmation by $N$ distinct bots (`corroborate_bot_observation`) promotes Company/Project knowledge to `pillar = 'authoritative'`.

---

### Phase F: Typed MCP Tool Surface & Local Semantic Embedder
**Problem Solved:** Ensures agents interact with the graph only through typed, owner-scoped, auditable tools and real semantic embeddings.

* **Target Crates:**
  * `crates/plugins/tools/phoenix-mcp/src/servers/memory_substrate.rs`
  * `crates/plugins/memory/phoenix-memory/src/retrieval/retrieval.rs`
* **Tools Exposed via MCP:**
  - Core Memory: `memory_remember`, `memory_recall`, `memory_recall_at` (`VERSION $at`), `memory_context`, `memory_reflect`, `memory_forget`, `memory_upload`, `memory_inspect`
  - Graph & Multi-Agent: `memory_trace_path` (`{1..N}` & `{..+shortest}`), `handoff_context`, `company_project_search` (`DISKANN` + `BM25` + `search::rrf`)
  - New Advanced Graph Tools: `kg_global_search` (Leiden communities), `kg_ppr_reason` (HippoRAG PPR), `kg_resolve_entity` (ER lookup/merge)
* **Local Semantic Embedder:** Wire a local 384-dim ONNX/GGUF/Ollama embedder in `phoenix-models` as the default production `Embedder`, reserving `HashingEmbedder` strictly for tests/offline-no-model fallback.

---

## 4. Verification & Acceptance Gates (Per `AGENTS.md`)

1. **Entity Resolution Gate:** Ingesting `"Phoenix API"`, `"phoenix-api"`, and `"API service"` with shared neighbors resolves to one `kg_entity` with 3 aliases; ambiguous pairs (`0.75–0.90`) emit an `uncertain_about` edge.
2. **Leiden & PPR Gate:** Global query hits `kg_community` summaries in <20ms; 4-hop causal query resolves via HippoRAG PPR + `shortest_memory_path` with $K \le 10$ context nodes.
3. **Multi-Bot Collaboration Gate:** Bot A writes an observation, locks a resource, and creates a `project_handoff` linked via `handoff_grounded_in`; Bot B wakes via `LIVE SELECT` in <50ms, pulls GraphRAG context, and Bot C corroborates to promote the fact to `authoritative`.
4. **Local-First Resource Gate:** Large corpus (`>50k` chunks) runs on `DISKANN` (`F16`/`F32`) within `diskann_cache_size_mb` bounds, while ephemeral presence runs on `WorkingMemoryStore` (`mem://`) with zero `SurrealKV` disk growth.
