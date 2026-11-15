# SurrealDB 4.0 Local-First Agentic Implementation Plan for Phoenix

**Status:** Proposed Implementation Plan  
**Target Engine:** SurrealDB `4.0.1` (100% Native SurrealDB / SurrealQL / SurrealKV / SurrealMX — zero external SQL/PostgreSQL/MySQL/MongoDB protocols)  
**Scope:** Local-first single-node & multi-process Phoenix runtime, Bot Mode, Company OS, Projects, Swarms, Memory Substrate, and RAG.

---

## 1. Executive Summary & Design Goals

Phoenix is already pinned to `surrealdb = "=4.0.1"` in `Cargo.toml` (`kv-surrealkv`, `kv-mem`, `protocol-ws`, `rustls`, `parse`, `cjk`) and has built a strong foundation in `phoenix-storage-surrealdb`, `phoenix-memory`, `phoenix-graph-engine`, `phoenix-superagent`, and `phoenix-mcp`.

However, an audit of the workspace shows:
1. **Unwired or broken realtime subscriptions** in memory/blackboard (`db.query("LIVE SELECT ... WHERE ...")` instead of `db.select(table).live()`).
2. **No `DISKANN` indexes** (all vector indexes are RAM-bound `HNSW`), and **64-bit default float embeddings** instead of quantized `f16`/`f32` types.
3. **Default `HashingEmbedder` fallback** in memory and RAG crates when no local embedding model is configured.
4. **`CHANGEFEED` declared on 30+ tables, but `SHOW CHANGES` only consumed on `run_event`**—missing incremental background reflection, decay, and Company/Project indexing.
5. **Zero usage of `HNSW`/`DISKANN`, `LIVE SELECT`, `SHOW CHANGES`, or `MemorySubstrate` provenance edges in Bot Mode, Company OS, and Project collaboration tables** (`bot`, `swarm`, `project`, `phoenix_company_document`, `project_decision`, `project_handoff`, etc.).
6. **No `SurrealMX` hot working-memory separation**, **limited `VERSION $at` time-travel**, and **no `Surrealism` WASM in-DB scoring**.

This plan upgrades Phoenix into a **local-first, multi-agent powerhouse** where individual bots and multi-bot **Company** and **Project** teams collaborate over one unified, reactive, disk-scalable, time-travelable SurrealDB 4.0 engine.

---

## 2. Hard Constraints (Architecture Boundaries)

1. **100% Pure SurrealDB:** Do **not** enable or depend on PostgreSQL, MySQL, MongoDB, or any external SQL wire protocol or parallel database. All persistence, vector search, full-text search, graph edges, pub/sub, and time-travel stay in SurrealDB / SurrealQL.
2. **Local-First Resource Discipline:** Design for consumer hardware (6–16 GB RAM, local SSD). Offload cold/large vector corpora to `DISKANN`, quantize embeddings to `f16`/`f32`, and keep ephemeral scratchpads off `SurrealKV` disk writes.
3. **Canonical Ownership (`AGENTS.md`):**
   - `phoenix-storage-surrealdb` owns all SurrealDB schemas, migrations, and typed repositories.
   - `MemorySubstrate` (`memory_item` + `linked_to` / `corroborated_by` / `uncertain_about` / `recalled`) remains the single canonical memory store—no parallel memory tables.
   - Every newly added serde field must carry `#[serde(default)]`.

---

## 3. Feature-to-Domain Mapping (Right Feature in the Right Place)

| SurrealDB 4.0 Feature | Where to Use It in Phoenix | Why It Belongs Here |
| :--- | :--- | :--- |
| **`HNSW` (`F16`/`F32`)** | Hot `memory_item`, `memory_vector`, `message_search` | Sub-millisecond in-RAM recall for active conversations & recent episodic memory. |
| **`DISKANN` (`F32`/`F16`)** | `rag_node` (codebases/PDFs), `phoenix_company_document`, `project_decision`, `project_event`, cold `memory_item` archive | Scales to millions of chunks on disk with bounded RAM cache; prevents local OOM. |
| **`FULLTEXT BM25` + `search::rrf()`** | `phoenix_company_document`, `project_decision`, `project_handoff`, `memory_item`, `rag_node` | Single-query hybrid lexical + semantic + graph retrieval across Company & Project knowledge. |
| **`LIVE SELECT` (`db.select().live()`)** | `memory_item`, `memory_blackboard`, `swarm`, `swarm_member`, `project_handoff`, `project_lock`, `project_presence`, `project_conflict`, `bot_routine` | Zero-polling, <1ms wakeup when bots post handoffs, acquire locks, or update shared Company/Project state. |
| **`CHANGEFEED` + `SHOW CHANGES`** | `memory_item`, `memory_fact`, `phoenix_company_document`, `project_event`, `memfs_file`, `bot_profile_revision` | Incremental background "Dreaming", entity extraction, Ebbinghaus decay, and incremental `DISKANN` indexing without full-table scans. |
| **Native `RELATE` Graph + Provenance** | `bot` ↔ `swarm` ↔ `project` ↔ `phoenix_company_document` ↔ `memory_item` (`corroborated_by`, `linked_to`, `recalled`) | Multi-bot consensus promotion (`experiential` → `authoritative`), GraphRAG context on task handoff, and traceable decisions. |
| **`SurrealKV` `VERSION $at`** | `memory_item`, `memory_block`, `project_checkpoint`, `bot`, `memory_blackboard` | Zero-copy point-in-time belief inspection, counterfactual debugging, and state rollback. |
| **`SurrealMX` (In-Memory MVCC)** | Ephemeral agent working memory, active tool-loop scratchpads, token budgets, transient `project_presence` heartbeats | Lock-free ACID speed without `SurrealKV` disk write amplification during high-frequency multi-bot loops. |
| **`Surrealism` WASM Extensions** | Hot `recall_hybrid` multi-signal scoring, GraphRAG neighborhood aggregation, PII/secret redaction | Runs inside the storage engine with zero row-serialization overhead across the Rust↔DB boundary. |
| **Engine `PERMISSIONS` + `$auth`** | Local multi-process server mode (`ws://127.0.0.1`) across untrusted plugins & external MCP clients | Defense-in-depth row/owner/company/project isolation enforced by SurrealDB itself. |

---

## 4. Phased Implementation Plan

### Phase 1: Fix & Expand `LIVE SELECT` Real-Time Push for Multi-Agent Collaboration
**Goal:** Replace polling and broken `LIVE SELECT ... WHERE` queries with working `db.select(table).live()` streams across Memory, Swarms, Bot Mode, Company, and Projects.

* **Target Crates & Files:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/repositories/memory.rs` (`SurrealMemoryStore::subscribe`)
  * `crates/plugins/memory/phoenix-memory/src/cognition_engine/storage/repo.rs` (`subscribe_blackboard`)
  * `crates/plugins/proactive/phoenix-superagent/src/realtime.rs` (extract reusable `LiveWatcher` pattern)
  * `crates/plugins/work/phoenix-company/`, `crates/plugins/work/phoenix-projects/`, `crates/plugins/delegation/phoenix-swarm/`, `crates/plugins/work/phoenix-bot/`
* **Implementation Steps:**
  1. **Fix `SurrealMemoryStore::subscribe` & `subscribe_blackboard`:** Migrate from `db.query("LIVE SELECT ... WHERE ...").await?.stream(0)` (which does not wire `subscribe_live` in `surrealdb 4.0.1`) to `db.select(table).live().await` with Rust-side filtering on `owner_id`, `scope`, and `swarm_id`.
  2. **Create a shared `LiveHub` / `RealtimeRouter` in `phoenix-storage-surrealdb`:** Multiplex single-table `db.select(table).live()` streams per table (`memory_blackboard`, `project_handoff`, `project_lock`, `project_conflict`, `project_presence`, `swarm_member`, `task_swarm`) and fan out filtered events via `tokio::sync::broadcast` to active bots.
  3. **Wire Bot Mode Event Wakeups:** When Bot A writes a `project_handoff`, raises a `project_conflict`, or posts to `memory_blackboard`, Bot B's runtime loop wakes immediately via the live stream instead of waiting on a poll interval.
* **Acceptance Gate:** Integration tests on `kv-mem` and `kv-surrealkv` proving a write to `memory_blackboard`, `memory_item`, and `project_handoff` delivers a typed notification to another bot's listener within <50ms with zero polling.

---

### Phase 2: Quantized Vectors (`F16`/`F32`), Real Local `Embedder`, and `DISKANN`
**Goal:** Eliminate RAM OOMs on large local corpora and replace `HashingEmbedder` fallback with true semantic embeddings.

* **Target Crates & Files:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs`
  * `crates/plugins/memory/phoenix-graph-engine/src/rag/store.rs`
  * `crates/plugins/memory/phoenix-memory/src/lib.rs`, `src/retrieval/retrieval.rs`
  * `crates/plugins/models/phoenix-models/` (local ONNX / GGUF / Ollama embedder adapter)
* **Implementation Steps:**
  1. **Wire a Real Local `Embedder`:** Configure `phoenix-models` to provide a local 384-dim semantic embedder (e.g., `bge-small-en-v1.5` / `all-MiniLM-L6-v2` via local runtime) as the primary `Embedder`, keeping `HashingEmbedder` strictly for unit tests or explicit offline-no-model fallback with a startup diagnostic warning.
  2. **Quantize Hot `HNSW` Indexes:** Update hot vector fields and HNSW definitions (`memory_item_hnsw`, `memory_vector`, `message_search_vector_hnsw`) to use `TYPE F16` (or `F32` where high precision is required) to halve RAM/disk usage.
  3. **Add `DISKANN` for Large/Archival Corpora:**
     * Add `embedding` (`option<array<float>>`) + `DISKANN DIMENSION 384 DIST COSINE TYPE F32` (and `FULLTEXT ANALYZER phoenix_prose BM25`) to:
       * `rag_node` (when corpus exceeds configurable in-RAM threshold, e.g., >50k chunks)
       * `phoenix_company_document` (Company OS policies, SOPs, docs)
       * `project_decision` and `project_event` (Project architectural decisions & history)
     * Configure `SURREAL_DISKANN_CACHE_SIZE` cleanly from `DatabaseSettings` (`config.rs`).
* **Acceptance Gate:** Benchmark test indexing 50k+ chunks under `DISKANN` verifying bounded RSS memory and <15ms filtered KNN + BM25 `search::rrf()` retrieval.

---

### Phase 3: Incremental `CHANGEFEED` (`SHOW CHANGES`) Background Cognition & Sync
**Goal:** Turn passive `CHANGEFEED` definitions into an active, incremental processing pipeline with zero full-table scans.

* **Target Crates & Files:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs` (add `changefeed_cursor` table)
  * `crates/plugins/memory/phoenix-memory/src/lifecycle_jobs/` & `src/letta/`
  * `crates/plugins/work/phoenix-company/` & `crates/plugins/work/phoenix-projects/`
* **Implementation Steps:**
  1. **Persist Changefeed Cursors:** Add a `changefeed_cursor` table (`consumer_id`, `table_name`, `last_versionstamp`, `updated_at`) so background workers resume cleanly across restarts.
  2. **Incremental Memory Consolidation ("Dreaming"):** Update `phoenix-memory` lifecycle jobs to read `SHOW CHANGES FOR TABLE memory_item SINCE $cursor LIMIT $batch`—running entity extraction, `linked_to` graph edge discovery, contradiction detection (`uncertain_about`), and Ebbinghaus decay only on newly added/modified records.
  3. **Incremental Company & Project Indexer:** Consume `SHOW CHANGES` on `phoenix_company_document`, `project_decision`, and `memfs_file` to incrementally chunk, embed, and update `DISKANN` + `memory_rel` edges whenever a bot edits a Company doc or Project file.
  4. **Prune Unused `CHANGEFEED`s:** Audit tables in `schema/mod.rs` that have `CHANGEFEED` but no planned replay consumer, reducing unnecessary `SurrealKV` disk retention.
* **Acceptance Gate:** Restart test confirming a background worker resumes from `changefeed_cursor`, processes only post-checkpoint writes, and updates `linked_to` / embeddings idempotently.

---

### Phase 4: Multi-Agent Bot, Company & Project Graph + Tri-Temporal Consensus
**Goal:** Connect Bot Mode, Company OS, and Projects to `MemorySubstrate` using SurrealDB's native graph edges (`RELATE`) and tri-temporal trust model.

* **Target Crates & Files:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/memory_substrate.rs`
  * `crates/platform/storage/phoenix-storage-surrealdb/src/repositories/company_os.rs`, `project_repository.rs`, `swarm_repository.rs`
  * `crates/plugins/work/phoenix-bot/`, `crates/plugins/work/phoenix-company/`, `crates/plugins/work/phoenix-projects/`
* **Implementation Steps:**
  1. **Bot-Scoped Provenance & Collective Corroboration:**
     * Every bot in a Company or Project writes observations to `MemorySubstrate` tagged with `bot_id`, `company_id`/`project_id` scope, and `pillar = 'experiential'`.
     * When a second/third bot independently verifies the fact, call `MemorySubstrate::corroborate` (`corroborated_by` edge) and `promote_if_corroborated` to elevate shared Company/Project knowledge to `pillar = 'authoritative'`.
  2. **Graph-Linked Project Handoffs & Decisions:**
     * Define `TYPE RELATION` edges linking `project_decision` / `project_handoff` → `memory_item` and `rag_node` (`grounded_in`, `supersedes_decision`).
     * When Bot B picks up a `project_handoff` from Bot A, a single SurrealQL GraphRAG query traverses `->grounded_in->memory_item->linked_to->memory_item` + `search::rrf()` to assemble the exact context packet.
  3. **Unified Hybrid Search Across Company & Project Knowledge:**
     * Expose a `CompanyProjectRecall` query in `phoenix-storage-surrealdb` combining `phoenix_company_document`, `project_decision`, and scoped `memory_item` via `search::rrf([$lex, $vec], $limit, 60)` + `valid_until > time::now()` tri-temporal filtering.
* **Acceptance Gate:** Multi-bot integration test where Bot A and Bot B collaborate on a Project, Bot A hands off a task with linked decisions, and Bot C corroborates a finding to promote it to `authoritative`.

---

### Phase 5: `SurrealKV` `VERSION $at` Time-Travel & `SurrealMX` Hot Working Memory
**Goal:** Enable zero-copy agent state debugging/rollback and eliminate disk write amplification during intense multi-bot reasoning loops.

* **Target Crates & Files:**
  * `Cargo.toml` (add `kv-surrealmx` or equivalent SurrealDB 4.0 in-memory MVCC feature if available in `surrealdb = "=4.0.1"`, alongside `kv-mem`)
  * `crates/platform/storage/phoenix-storage-surrealdb/src/connection/mod.rs` & `memory_substrate.rs`
* **Implementation Steps:**
  1. **Extend `VERSION $at` Time-Travel:** Add `recall_at(owner, query, at_rfc3339)` and `checkpoint_diff(from_ts, to_ts)` to `MemorySubstrate` and `project_checkpoint` repositories (following the pattern in `board_history_at`), allowing operators and meta-agents to inspect exact agent beliefs before a failure.
  2. **Dual-Engine Split (`SurrealMX` / `kv-mem` Hot + `SurrealKV` Durable):**
     * Route high-frequency ephemeral state—active CoT scratchpads, tool-loop step counters, transient `project_presence` heartbeats, and intermediate swarm voting—to an in-memory MVCC store (`SurrealMX` / `kv-mem`).
     * Flush only committed milestones, `project_decision`s, `memory_item`s, and `run_event`s to durable `SurrealKV`.
* **Acceptance Gate:** Verify high-frequency presence/scratchpad writes incur zero `SurrealKV` disk growth while `VERSION $at` accurately reconstructs prior `memory_item` states.

---

### Phase 6: `Surrealism` WASM In-DB Functions & Local Server `PERMISSIONS`
**Goal:** Push compute-heavy scoring into the database engine and enforce DB-level isolation when running local multi-process mode.

* **Target Crates & Files:**
  * `crates/platform/storage/phoenix-storage-surrealdb/src/schema/mod.rs`
  * `crates/platform/storage/phoenix-storage-surrealdb/src/recall.rs`
  * New optional crate or module for `Surrealism` WASM functions (compiled to `wasm32-unknown-unknown`)
* **Implementation Steps:**
  1. **`Surrealism` WASM Scoring & Redaction:** Move the Rust-side `recall_hybrid` weighted blend (`0.6 * vector + 0.3 * text + 0.1 * graph` + Ebbinghaus recency/trust) and secret/PII pattern scrubbing into a `Surrealism` WASM extension registered in SurrealDB, returning only the top-`K` ranked records across the DB boundary.
  2. **Activate `PERMISSIONS` in Local Server Mode:** When `DatabaseSettings::endpoint` is configured (`ws://127.0.0.1:...`), apply `DEFINE ACCESS` + `PERMISSIONS FOR select, create, update, delete WHERE owner_id = $auth.owner` on `memory_item`, `phoenix_company_document`, and `project` tables so external MCP clients and sandboxed plugins cannot bypass owner/company/project boundaries.
* **Acceptance Gate:** Verify `Surrealism` WASM scoring matches Rust `recall_hybrid` output within `1e-6`, and verify an unauthorized `$auth` token is rejected at the SurrealDB engine layer in `ws://` mode.

---

## 5. Verification Workflow (Per `AGENTS.md`)

Run targeted checks after each phase on Windows (`x86_64-pc-windows-gnu`, ~6 GB RAM):

```powershell
$env:TEMP = 'C:\Users\PREM KUMAR\Videos\phoenix\.tmp'
$env:TMP = $env:TEMP
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'

cargo check -p phoenix-storage-surrealdb --offline -j 1
cargo test -p phoenix-storage-surrealdb --offline -j 1
cargo clippy -p phoenix-storage-surrealdb --all-targets --offline -j 1

cargo check -p phoenix-memory -p phoenix-graph-engine -p phoenix-superagent --offline -j 1
cargo test -p phoenix-memory -p phoenix-graph-engine --offline -j 1
```
