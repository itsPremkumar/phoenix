# Phoenix SurrealDB 4.0 & Multi-Agent Graph Engineering — Complete Master Plan

> **Scope:** 100% pure local-first SurrealDB (`surrealdb = "=4.0.1"`, `kv-surrealkv` + `kv-mem`/SurrealMX + `protocol-ws`) and Graph Engineering for Phoenix AI Agents, Bot Mode, Swarms, Company OS, and Projects.
> **Exclusions:** Cloud-only `SurrealDS` / `SurrealDB Earth`, PostgreSQL/MySQL/MongoDB wire protocols, and `Surrealism` WASM (not exposed in `surrealdb = "=4.0.1"` on crates.io).

---

## 1. Current Status on `feat/surrealdb4-agentic`

| Area | Implemented & Wired | Remaining Gap |
|---|---|---|
| **SurrealDB 4.0 Schema & Config** | `SURREALDB4_AGENTIC_SCHEMA` in `phoenix-storage-surrealdb/src/schema/mod.rs` (`DISKANN` `F32`/`F16`, `FULLTEXT BM25`, `fn::memory::hybrid_score`, `COMPUTED` fields, `DEFINE BUCKET`, `CHANGEFEED`, `graph_community_diskann`, `graph_entity_uncertain`, `SERVER_PERMISSIONS_SCHEMA`), `diskann_cache_size_mb` in `config.rs`, auto `apply_server_permissions()` on `SurrealEndpoint::Remote` | Compile & run schema tests locally (blocked in runner by `target/` lock / `0xC0000142`) |
| **Live Queries & Changefeeds** | `SharedTableLiveHub`, `BotCollaborationWatcher` (`live_hub.rs`), `ChangefeedPipeline` (`changefeed.rs`), `IncrementalMemoryWorker` (`changefeed_worker.rs`), spawned in `phoenix-cli/src/server/serve.rs` | `CHANGEFEED` consumer for `graph_entity`/`graph_edge` to trigger incremental Leiden community rebuilds |
| **Three-Tier Memory & Buckets** | `WorkingMemoryStore` (`mem://` / SurrealMX), `MemorySubstrate` (`SurrealKV` + `VERSION $at` + `{1..N}` + `{..+shortest}`), `archive_cold_memories` (`F16` `DISKANN`), `SurrealBucketStore` (`DEFINE BUCKET`), all exposed via `phoenix-mcp` | Wire `WorkingMemoryStore` turn lifecycle and `SurrealBucketStore` artifact attachment natively inside `phoenix-api` / `phoenix-bot` |
| **Graph Engineering Core** | `resolution.rs` (ER), `community.rs` (Leiden), `hipporag.rs` (PPR) in `phoenix-graph-engine`; `VectorIndexKind::DiskAnn` + `VectorScalarType::F16` in `rag/store.rs`; `CompanyProjectGraphStore` (`create_guarded_handoff`, `acquire_project_lock_atomic`, `record_bot_observation`, `corroborate_bot_observation`, `search_graph_communities_global`, `resolve_graph_entities`) | ER 3-stage write gate at ingest; `kg_ppr_reason` MCP tool; true multi-strategy dispatch in `MemoryService::search`; native plugin wiring in `phoenix-bot`, `phoenix-company`, `phoenix-projects`, `phoenix-swarm` |
| **Semantic Embedder** | `tracing::warn!` on `HashingEmbedder` fallback in `phoenix-memory/src/retrieval/retrieval.rs` | Local 384-dim semantic embedder in `phoenix-models` |

---

## 2. SurrealDB 4.0.1 Advanced Feature Matrix Used in Phoenix

1. **Dual Storage Engines (`kv-surrealkv` + `kv-mem` / SurrealMX 1.1.0):**
   * **Hot Tier (`mem://`):** Zero-disk in-memory scratchpad (`WorkingMemoryStore`) for per-turn agent reasoning, tool outputs, and ephemeral swarm state.
   * **Warm/Cold Durable Tier (`SurrealKV`):** Pure-Rust transactional ACID storage with native MVCC version history.
2. **Bitemporal Time-Travel (`VERSION $at`):**
   * Query `memory_item` and knowledge state at any historical RFC3339 timestamp (`recall_at`) alongside `valid_from` / `valid_until` / `asserted_at` tri-temporal fields.
3. **Multi-Modal Hybrid Search (`DISKANN` + `HNSW` + `FULLTEXT BM25` + `search::rrf()`):**
   * `HNSW DIMENSION 384 DIST COSINE` for hot active memory.
   * `DISKANN DIMENSION 384 DIST COSINE TYPE F16` for bounded-RAM cold archives (`memory_item_archive`) and `graph_community` summaries (`diskann_cache_size_mb`).
   * `FULLTEXT ANALYZER phoenix_prose BM25` fused via native `search::rrf()`.
4. **Native Graph Traversal (`RELATE`, `{1..N}`, `{..+shortest=$target}`):**
   * Typed edges (`decision_grounded_in`, `handoff_grounded_in`, `company_doc_memory`, `graph_entity_uncertain`, `linked_to`, `recalled`) traversed recursively in SurrealQL without N+1 round trips.
5. **Reactive Push & Incremental Pipelines (`LIVE` + `CHANGEFEED`):**
   * `db.select(table).live()` via `SharedTableLiveHub` and `BotCollaborationWatcher` (zero polling).
   * `CHANGEFEED` + `SHOW CHANGES` via `ChangefeedPipeline` with persisted `changefeed_cursor` checkpoints.
6. **Virtual File Buckets (`DEFINE BUCKET` + `type::file` + `file::put`/`file::get`):**
   * Store large thread artifacts, logs, and reports inside `phoenix_local_files` (`SurrealBucketStore`) instead of bloating vector/graph records.
7. **Computed Fields, Stored Functions & Multi-Process Security:**
   * `COMPUTED` fields (`is_currently_valid`, `live_recency`, `evidence_count`) evaluated on read.
   * `DEFINE FUNCTION fn::memory::hybrid_score(...)` for consistent database-side scoring.
   * `DEFINE ACCESS` + `PERMISSIONS ... WHERE owner_id = $auth.owner` enforced automatically in remote `ws://`/`wss://` server mode.
   * `BEGIN TRANSACTION ... COMMIT TRANSACTION` for atomic multi-bot resource locks (`project_lock` + `project_conflict`).

---

## 3. Phased Completion Plan (Phases 0–6)

### Phase 0: Baseline Build & SurrealDB 4.0 Schema Verification Gate
* **Goal:** Confirm all existing worktree changes compile cleanly and pass embedded SurrealDB 4.0.1 DDL checks before adding new wiring.
* **Commands (from local PowerShell in `.phoenix-worktrees/surrealdb4-agentic`):**
  ```powershell
  $env:TEMP = 'C:\Users\PREM KUMAR\Videos\phoenix\.tmp'
  $env:TMP = $env:TEMP
  $env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
  cargo check -p phoenix-storage-surrealdb -p phoenix-memory -p phoenix-graph-engine -p phoenix-mcp -p phoenix-cli --offline -j 1
  cargo test -p phoenix-storage-surrealdb --offline -j 1
  ```

---

### Phase 1: Continuous Entity Resolution Write Gate (ERKG)
* **Problem Solved:** Prevents duplicate entity fragmentation (*"Phoenix API"*, *"phoenix-api"*, *"API host"*) at ingest time.
* **Target Files:**
  * `crates/plugins/memory/phoenix-graph-engine/src/resolution.rs`
  * `crates/platform/storage/phoenix-storage-surrealdb/src/company_project_recall.rs`
* **Tasks:**
  1. Implement `CompanyProjectGraphStore::upsert_resolved_graph_entity(...)` wrapping a 3-stage pipeline:
     * **Stage 1 (Blocking):** Query `graph_entity` via `BM25` + normalized alias lookup (`resolve_graph_entities`).
     * **Stage 2 (Hybrid Scoring):** Score candidate matches using `0.5 * cosine(emb) + 0.3 * bm25_norm + 0.2 * jaccard(1-hop_neighbors)` via `phoenix-graph-engine/src/resolution.rs`.
     * **Stage 3 (Transactional Decision Gate — `BEGIN TRANSACTION ... COMMIT TRANSACTION`):**
       * Score `>= 0.90`: Auto-merge into canonical `graph_entity`, append alias, reinforce `confidence`.
       * Score `0.75..0.90`: Create distinct `graph_entity` + `RELATE $new->graph_entity_uncertain->$existing` for meta-agent/human review.
       * Score `< 0.75`: Create distinct `graph_entity`.

---

### Phase 2: Incremental Leiden Community Rebuild via `CHANGEFEED`
* **Problem Solved:** Keeps hierarchical `graph_community` summaries and `F16` `DISKANN` embeddings fresh incrementally on entity/edge mutations without scanning the entire database.
* **Target Files:**
  * `crates/plugins/memory/phoenix-graph-engine/src/community.rs`
  * `crates/plugins/memory/phoenix-memory/src/lifecycle_jobs/changefeed_worker.rs`
  * `crates/hosts/phoenix-cli/src/server/serve.rs`
* **Tasks:**
  1. Add `IncrementalGraphCommunityWorker` consuming `SHOW CHANGES FOR TABLE graph_entity` and `graph_edge` via `ChangefeedPipeline`.
  2. Group mutated records by `(owner_id, scope)`, re-run `community.rs` multi-level Leiden clustering on dirty subgraphs, synthesize Level 0/1/2 community summaries, compute 384-dim embeddings, and `UPSERT` into `graph_community` (`graph_community_diskann`).
  3. Spawn in `serve.rs` alongside `surreal_changefeed_worker` with `CancellationToken` shutdown handling.

---

### Phase 3: HippoRAG PPR MCP Tool & True Adaptive Strategy Dispatch
* **Problem Solved:** Upgrades `AgenticQueryStrategy` from a limit-expander to a true multi-engine router and exposes HippoRAG PPR over MCP.
* **Target Files:**
  * `crates/plugins/tools/phoenix-mcp/src/servers/memory_substrate.rs`
  * `crates/plugins/memory/phoenix-memory/src/core/service.rs`
  * `crates/plugins/memory/phoenix-graph-engine/src/hipporag.rs`
* **Tasks:**
  1. **Expose `kg_ppr_reason` MCP Tool:**
     * Match seed `graph_entity` / `memory_item` nodes via `HNSW`/`BM25`.
     * Fetch 2–3 hop weighted adjacency subgraph (`linked_to`, `decision_grounded_in`, `handoff_grounded_in`, `graph_edge`).
     * Execute `hipporag.rs` Personalized PageRank ($\alpha = 0.15$, 15–20 iterations) and return top-$K$ ($K \le 10$) ranked nodes + connecting edges.
  2. **Upgrade `MemoryService::search` / `retrieve_context_scoped`:**
     * `GlobalCommunity` → route to `CompanyProjectGraphStore::search_graph_communities_global` first, falling back to `MemoryRepository` if empty.
     * `TemporalAudit` → route to `MemorySubstrate::recall_at` (`VERSION $at`) + `supersedes` chain when a temporal anchor is present.
     * `MultiHopPpr` → combine seed hybrid hits with `recall_deep_context` / PPR expansion.
     * `DirectHybrid` → apply `GraphHardFilter` (`owner_id`, `scope`, `is_currently_valid = true`) before `search::rrf` scoring.

---

### Phase 4: Native Control Graph & Storage Wiring in Host & Plugin Crates
* **Problem Solved:** Makes multi-bot handoffs, locks, epistemic consensus, `WorkingMemoryStore`, and `SurrealBucketStore` automatic in Phoenix's runtime loops instead of MCP-only.
* **Target Crates:**
  * `crates/plugins/work/phoenix-bot/`
  * `crates/plugins/work/phoenix-company/`
  * `crates/plugins/work/phoenix-projects/`
  * `crates/plugins/delegation/phoenix-swarm/`
  * `crates/hosts/phoenix-api/src/routes/core/threads.rs`
* **Tasks:**
  1. **Guarded Handoffs:** Wire bot-to-bot and swarm transfers through `CompanyProjectGraphStore::create_guarded_handoff` (`hop_count <= max_handoffs`, `visited_bots` cycle check, `RELATE $handoff->handoff_grounded_in->$memory`) and pull receiving context via `recall_handoff_context`.
  2. **Atomic Resource Locks:** Call `acquire_project_lock_atomic` before shared file edits or side-effecting project actions; on contention, emit `project_conflict` and wake supervisors via `BotCollaborationWatcher`.
  3. **Epistemic Consensus:** Have worker bots log `pillar = 'experiential'` findings via `record_bot_observation` and verifier/reviewer bots call `corroborate_bot_observation` to promote confirmed knowledge to `pillar = 'authoritative'`.
  4. **Turn-Scoped Hot Memory & Bucket Artifacts:**
     * Bind `WorkingMemoryStore` (`mem://`) per active bot turn and call `promote_to_durable` + `clear_agent` at turn completion.
     * Wire `SurrealBucketStore` into `phoenix-api` artifact upload/download (`put_artifact` / `get_artifact`) so large payloads live in `phoenix_local_files` with `thread_artifact.file_ref`.

---

### Phase 5: Production Local 384-Dim Semantic Embedder
* **Problem Solved:** Eliminates reliance on `HashingEmbedder` lexical hashing in production while staying 100% local-first.
* **Target Crates:**
  * `crates/platform/models/phoenix-models/`
  * `crates/plugins/memory/phoenix-memory/src/retrieval/retrieval.rs`
* **Tasks:**
  1. Implement a local 384-dim `Embedder` provider in `phoenix-models` (e.g., loopback Ollama `/api/embeddings`, local OpenAI-compatible embedding endpoint, or feature-gated local ONNX/candle runtime).
  2. Wire it as the default production `Embedder` when configured, reserving `HashingEmbedder` strictly for tests and explicit offline-no-model fallback.

---

### Phase 6: End-to-End Acceptance & Architecture Gates
* **Verification Suite (per `AGENTS.md`):**
  1. **ERKG Gate:** Ingesting `"Phoenix API"` and `"phoenix-api"` merges into one canonical `graph_entity` (`>= 0.90`); ambiguous similarity (`0.75..0.90`) creates a `graph_entity_uncertain` edge.
  2. **Temporal Audit Gate:** Updating a `memory_item` and querying `recall_at` before the update returns the exact prior SurrealKV `VERSION $at` state.
  3. **Concurrency Lock Gate:** Two parallel `acquire_project_lock_atomic` calls on the same `(project_key, resource)` yield exactly 1 lock and 1 `project_conflict`.
  4. **Handoff Cycle Gate:** `create_guarded_handoff` rejects cyclic `visited_bots` and `hop_count > max_handoffs`.
  5. **Bucket & Changefeed Gate:** `SurrealBucketStore` round-trips bytes via `type::file` and `ChangefeedPipeline` resumes cleanly from persisted `changefeed_cursor` after restart.
  6. **Architecture Guard:** `cargo test -p phoenix-arch-tests --offline -j 1` passes with zero boundary or plugin-ownership violations.
