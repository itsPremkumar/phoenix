# SurrealDB 4 — Full Feature Research & Phoenix Integration Plan

**Goal:** map every meaningful SurrealDB feature (especially the new 4.0 engine) onto
Phoenix's existing systems — the 25+ memory-cognition plugins, the graph engine, the
superagent pipeline, the panel — and lay out a phased plan for using them natively.

---

## 1. Research summary — what SurrealDB 4.0 is

**4.0.0 shipped late October 2026** (beta Oct 28; follow-ups + SurrealDS announced Nov 3).

### New in 4.0
| Feature | What it gives Phoenix |
|---|---|
| **Rebuilt query core** | indexed projections **22× faster**, full scans **2.3×**, CRUD **42%** faster; 240+ fixes; 3.x records stay readable on upgrade |
| **Multi-model, one query** | document + graph + vector + full-text + time-series **combined in a single query and transaction** — marketed as "the database and memory for every agent" |
| **New embedded engine** | lock-free in-memory storage replacing RocksDB; reads never touch shared memory; fully durable + transactional (the new default for SurrealKV embedded use) |
| **PostgreSQL wire protocol** | real Postgres clients (psql, Metabase, drivers) connect directly; joins, aggregates, `ON CONFLICT`, transactions, CTEs, `COPY`, `information_schema` |
| **MySQL wire protocol** | same planner over the MySQL protocol |
| **MongoDB compat (mql.js 1.0)** | Mongo Node.js driver API + Mongoose models against SurrealDB (client lib only) |
| **Vector performance** | HNSW build **7.4× faster** (1M×768-dim in 986 s); **filtered vector search 27 ms → 1.1 ms** (SIMD, exact filtered tier in-index) |
| **Full-text batching** | 200k × 4.2 KB records indexed in 9.4 min vs 24.5 min |
| **Agent Memory (product)** | learned facts with source + time, on the same engine |
| **Built-in MCP** | any MCP-speaking model/client connects directly to the database and Agent Memory |
| **SurrealDB Earth** | serverless engine on Cloudflare, ~300 ms cold start, thousands of isolated per-agent DBs, transactional fan-out queries |
| **SurrealDS** | clustered, two-zone writes, compute/storage separation over object storage |

### The classic feature set (current in docs, all available to Phoenix)
`RELATE` graph edges + traversal · `LIVE SELECT` real-time push · `CHANGEFEED` table/DB
write history · `DEFINE EVENT` triggers · vector indexes (`MTREE`/`HNSW`) · full-text
analyzers + search · **access control** (scopes, access grants, per-field/row
`PERMISSIONS`) · **file storage Buckets** (3.x) · `DEFINE TABLE ... AS` projections ·
time-series semantics · backups/exports · embedded (in-app, laptop, browser) or server.

---

## 2. What Phoenix already does with SurrealDB (today)

- **Sole durable store** via `phoenix-storage-surrealdb` (63 typed repositories, schemaful
  tables, `scoped_record` workspace/project stamping, into_json_value decoding)
- **Memory**: `memory_vector` table with **HNSW** index (vectors deliberately decoupled
  from records), `memory_rel` **RELATE** knowledge-graph edges, 25+ cognition plugins
  (hippo, zettelkasten, bandit, reflection, prospective, theory_of_mind…) doing retrieval
  mostly **application-side**
- **Superagent**: `superagent_*` tables (triggers/threads/tickets/effects/outbox), a
  **2-second pass loop** polling for due work, retrospectives
- **Graph engine**: GraphRAG + codegraph + codeintel building graphs, then traversing
  largely in Rust
- **Events/audit**: `phoenix-events` durable log + hash-chained audit; panel **polls**
  every few seconds (hidden-tab backoff)
- **Multi-project (D3)**: workspace/project stamping enforced **in application code**
- Ladder-verified: S0–S4 + L1–L3 green; v4 tested in-tree (one external blocker: `rig-surrealdb` requires ^3)

---

## 3. The integration map — every feature → Phoenix play

| # | SurrealDB feature | Phoenix system(s) it upgrades | The play | Priority |
|---|---|---|---|---|
| 1 | **Hybrid single query** (vector+graph+FTS+document in one) | `memory.retrieval`, `memory.cognition.search/hippo/zettelkasten`, GraphRAG | Replace app-side merge pipelines with **one SurrealQL recall query** (HNSW KNN + graph traversal + `@@` full-text in one statement/transaction) | **P0** |
| 2 | **Filtered vector search (1.1 ms)** | memory recall, RAG, code-index | Owner/project filters **inside the index** (`WHERE workspace = $w` + KNN) — no post-filtering, no separate scope tables | **P0** |
| 3 | **`LIVE SELECT`** | Panel (all tabs), superagent needs-human feed, board | Replace HTTP polling with **LIVE subscriptions** → axum SSE/WebSocket fan-out; the panel updates the instant a ticket changes | **P0** |
| 4 | **`CHANGEFEED`** | `phoenix-events`, audit chain, **superagent pass loop** | Feed-driven wakeups: effects/effects-due/ticket tables feed changes → **event-driven passes** instead of the 2 s tick; replayable history for audit | **P1** |
| 5 | **Access control + row `PERMISSIONS`** | D3 multi-project, API auth, ledger scoping | Push workspace/project isolation **into the database**: `PERMISSIONS FOR select WHERE workspace = $scope` — app bugs can no longer leak cross-project rows; Surreal access grants map to Phoenix identities | **P1** |
| 6 | **Graph `RELATE` + traversal** | graph-engine, codegraph, codeintel, swarm/delegation lineage, ticket↔thread | Move hot traversals into SurrealQL (`->wrote->`, `->calls->`, `->parent_of->`); code-graph ingestion writes edges once, queries traverse natively; delegation lineage as graph | **P1** |
| 7 | **Full-text analyzers** | global panel search, trigger search (`find`), journal/memory search | `DEFINE ANALYZER` + search indexes on triggers/transcripts/memory — real ranked FTS replacing LIKE scans | **P1** |
| 8 | **Agent Memory (native)** | the whole memory.cognition family | Adopt native learned-facts records (fact + source + time + confidence) as the **canonical tier** under the cognition plugins — plugins become strategies over native memory, not 25 parallel schemas | **P2** |
| 9 | **Built-in MCP** | `phoenix-mcp`, every agent | Expose the DB + Agent Memory as an **MCP server**: any agent (Phoenix or external) gets memory recall/store as MCP tools — no custom glue | **P2** |
| 10 | **Postgres/MySQL wire** | operator tooling, BI, parity integrations | Point psql/Metabase/dbt-style tooling at Phoenix data; Postgres-flavored parity adapters read the same store | **P2** |
| 11 | **File storage Buckets** | attachment store, artifacts, L2/L4 evidence | Move blob-ish attachments into DB-managed Buckets with the same access control as records | **P2** |
| 12 | **New embedded engine (SurrealKV rewrite)** | everything; 6 GB RAM machines | Faster boots, lower footprint — direct benefit for the laptop-first local deployment; re-test the `phoenix exec` vs `serve` single-process lock | **P1 (upgrade enabler)** |
| 13 | **`DEFINE EVENT`** | projections, derived indexes | DB-level triggers for derived columns (e.g. stage recompute), reducing Rust-side write fan-out | **P3** |
| 14 | **Time-series semantics** | vitals, cost ledger, usage, telemetry | Native TS-shaped tables for metrics instead of JSON rows | **P3** |
| 15 | **Earth / SurrealDS** | roaming, fleet, multi-device agent memory | Future: per-agent isolated Earth DBs; DS two-zone writes for the always-on supervisor | **P3 (ops) / P4** |
| 16 | **Studio** | developer/ops UX | Query + schema design against the live local DB during validation and debugging | **P3** |
| 17 | **Backups / EXPORT** | S6-style drills, upgrade safety | Scheduled exports as the backup/restore gate (also the **v3→v4 datastore migration** path: export from 3, import into 4) | **P1 (upgrade)** |

---

## 4. The big plays in detail

### Play 1 — One-query hybrid memory recall (the headline)
Today recall spans multiple plugins that each query, then merge in Rust. SurrealDB 4 does
it in **one statement**:

```surql
-- memory.recall: hybrid vector + graph + full-text, owner/project-scoped
SELECT
  id, text, source, at,
  vector::distance::knn(embedding, $query_vec, 20) AS vec_score,
  <-memory_rel->memory_fact.*.<-derived_from->trigger.text AS graph_context,
  search::score(1) AS text_score
FROM memory_fact
WITH HNSW, INDEX memory_fts
WHERE workspace = $workspace
  AND project  = $project
  AND (text @@ $query OR embedding <|20|> $query_vec)
ORDER BY (vec_score * $w_vec + text_score * $w_fts) DESC
LIMIT 20;
```
- One transaction, one round-trip; filters inside the vector index (1.1 ms class)
- `memory.cognition.search/hippo/zettelkasten/…` become **strategies that parameterize
  this query** (weights, depth, time-windows) instead of independent data owners —
  the consolidation the memory plan already wanted
- Recall results keep provenance (source, at) — matching Agent Memory's model

### Play 2 — Live panel (kill the poll)
`LIVE SELECT` on the hot tables (`superagent_ticket`, `superagent_effect`, goals/tasks,
approvals) → the axum server holds the subscriptions and fans out over the existing SSE
surface. The panel's hidden-tab backoff polling disappears; needs-human tickets appear
in the same instant the row commits. The 2 s panel poll and `usePoll` backoff code path
becomes a fallback for non-Surreal event sources only.

### Play 3 — Event-driven superagent (the pass loop, re-thought)
Today `run_pass_cycle` wakes every 2 s to find due effects. With `CHANGEFEED` on
`superagent_effect` (+ `LIVE` on tickets), the runtime wakes **when work exists**:
- tick loop stays as the safety net (slowed to 30 s)
- changefeed events enqueue the same `run_pass` — latency drops from ≤2 s to ms
- the feed doubles as a replayable journal of every effect transition (audit bonus)
This keeps the pass semantics (at-most-once claims, ordering) — only the *wake-up*
becomes push-based.

### Play 4 — In-database tenancy
D3 currently trusts application stamping. Surreal `PERMISSIONS` moves the wall:
```surql
DEFINE TABLE superagent_ticket SCHEMAFULL
  PERMISSIONS FOR select, update, create, delete
    WHERE workspace = $auth.workspace AND project = $auth.project;
```
- API tokens bind `$auth` via Surreal access grants mapped from Phoenix identities
- Cross-project leakage becomes impossible even on an app bug; project_tests gains
  "attempt cross-project read via raw client → refused" as a gate
- Also unlocks safe multi-operator deployments later

### Play 5 — Graph-native code intelligence
`graph-engine`/`codegraph` already model code entities. SurrealDB 4's traversals make the
DB do the walking: `symbol <-defines- file -imports-> symbol -calls-> symbol`, blast-radius
queries (`->affects->tests`), and GraphRAG retrieval mixing graph hops with vector scores —
one query for "what code + what docs relate to this change". Ingestion stays in Rust;
traversal moves to SurrealQL.

### Play 6 — v4 adoption, unblocked (the rig-surrealdb problem)
The v4 blocker was `rig-surrealdb 0.46.0` requiring `surrealdb ^3.2.5`. Two paths:
1. **Preferred:** implement the vector store natively on v4 in
   `phoenix-rig-agent/src/vector_store.rs` (rig's `VectorStoreIndex` + insert over a
   `documents` table — bounded module), then re-pin `surrealdb = "=4.0.0"`.
2. **Alternative:** SurrealDB 4's built-in **MCP / Agent Memory** surface can back the
   recall/store tools without rig's SurrealDB integration at all — the rig agent keeps
   its model loop, memory moves to native SurrealDB tools.
Either path removes the last v3 dependency; then export from the 3.x datastore → import
into 4.x (the documented upgrade path), keeping ladder history.

---

## 5. Phased roadmap

| Phase | Content | Exit gate |
|---|---|---|
| **U1 — Upgrade ground** | Move to SurrealDB 4 (native v4 vector store per Play 6 path 1; export/import datastore migration), keep all tests green | 435+35 suite green on v4; doctor green on a migrated datastore |
| **U2 — Read-side wins** | Play 1 (hybrid recall) + Play 7 (FTS) + Play 2 (filtered vectors) | memory recall = 1 query; panel search uses FTS; benchmarks recorded |
| **U3 — Realtime** | Play 2 (LIVE SELECT → SSE), Play 3 (changefeed wakeups) | panel updates without polling; pass latency ≤ changefeed delivery |
| **U4 — Security** | Play 4 (PERMISSIONS + access grants) | cross-project raw-client read refused by the DB (new test) |
| **U5 — Consolidation** | Play 8 (Agent Memory canonical tier), Play 6 (graph traversals in-DB), Play 9 (MCP), Play 11 (Buckets) | cognition plugins as strategies over native memory; attachments in Buckets |
| **U6 — Ops/future** | exports/backups, time-series, Studio, Earth/DS evaluation | backup/restore drill green |

---

## 6. Risks & notes

- **v4 datastore migration**: export/import, not in-place — ladder history re-imported
  (or accepted as fresh) at U1; keep a v3 export before upgrade
- **rig ecosystem**: pinning `rig-*` at 0.46 is fine — only its SurrealDB integration is
  replaced, the model-loop crates stay
- **LIVE SELECT fan-out**: server-side subscriptions must be dropped on client
  disconnect (watch for leaked sessions in tests)
- **PERMISSIONS + `scoped_record`**: keep the application stamping (defense in depth);
  DB permissions are the second wall, not a replacement
- **Free-tier validation**: the ladder's rate limits are OpenRouter's, unrelated to the
  storage upgrade — upgrade work is fully testable offline (in-memory + SurrealKV)

---

## 7. Sources

- SurrealDB 4.0 overview: https://surrealdb.com/4
- 4.0 release notes: https://surrealdb.com/releases/4.0
- SurrealDS announcement (Nov 3, 2026): https://surrealdb.com/blog
- Live queries: https://surrealdb.com/docs/surrealdb/real-time/live-queries
- Changefeeds: https://surrealdb.com/docs/surrealdb/real-time/changefeeds
- RELATE: https://surrealdb.com/docs/surrealql/statements/relate
- Vector search: https://surrealdb.com/docs/surrealdb/querying/vector-search
- File storage: https://surrealdb.com/docs/surrealdb/file-storage
- Access control: https://surrealdb.com/docs/surrealdb/security/access-control
