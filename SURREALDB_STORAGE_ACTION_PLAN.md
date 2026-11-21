# SurrealDB & Storage — Dedicated Action Plan

Scope: **SurrealDB / storage only**. No UI, no Kanban features, no agent logic.

## 0. Baseline (verified 2026-11-21)

| Area | Current |
|---|---|
| SDK | `surrealdb = "=4.0.1"`, `default-features=false`, features `protocol-ws`, `rustls` |
| Server | `surreal.exe` 4.0.1, external at `ws://127.0.0.1:8000`, namespace/db `phoenix/phoenix` |
| Storage crate | `phoenix-storage-surrealdb`: 90,480 lines / 257 files, 1.4 GB build artifacts |
| Schema | 264 tables, 2,464 fields, 460 indexes, 240 SCHEMAFULL |
| Search | 26 FULLTEXT (BM25 + custom analyzers), 18 HNSW + 9 DISKANN (384-dim cosine) |
| Links | 102 `REFERENCE`, 18 `COMPUTED`, 4 `DEFINE BUCKET`, 1 `file::put` |
| Gaps | 0 `MATERIALIZE INTO`, 0 `DEFINE API`, 0 `DEFINE TYPE`, 0 `ALTER FIELD ... MIGRATE`, 0 `ORDER BY vector::distance`, 295 `payload` JSON-blob mentions |
| Data path | Server started with `rocksdb://…` → 4.0 opens it via SurrealKV (deprecation warning observed) |

---

## Phase 1 — Safety and correctness (do first, no schema changes)

**1.1 Take a full export before anything else**
```
surreal export --conn http://127.0.0.1:8000 --user root --pass <store.pass> \
  --ns phoenix --db phoenix /backup/phoenix-before-storage-changes.surql
```
Reason: 4.0 datastore upgrades are one-way. Nothing below should start without this.

**1.2 Normalize the storage path**
- Replace `rocksdb://…` startup with an explicit `surrealkv://…` path.
- Pre-convert offline with `skv migrate <rocksdb-dir> <surrealkv-dir>` to keep the original.
- Remove `SURREAL_ROCKSDB_*` settings (ignored with warnings in 4.0).

**1.3 Set memory limits for this machine**
- `SURREAL_MEMORY_LIMIT` so 4.0 spills large sorts/group-bys to disk instead of failing under low RAM.
- Keep `SURREAL_TEMPORARY_DIRECTORY` on the large C: volume.

**1.4 Rebuild indexes for 4.0 layouts**
- `REBUILD INDEX` on HNSW using JACCARD/PEARSON and on BM25 full-text indexes with deleted records.
- Benefit: SIMD vector scoring, block-skipping full-text, quantized DiskANN.

**1.5 Verify row-order assumptions**
- Audit already done: top-N recall queries have `ORDER BY`; `LIMIT 1` lookups are unique-key.
- Action: add a regression test asserting `ORDER BY` remains on the recall queries.

---

## Phase 2 — Schema modernization (after backup, one table at a time)

**2.1 Typed fields pilot on `task`**
- Today: rich card data lives in `payload option<string>` JSON.
- Use 4.0 named migration:
```sql
ALTER FIELD payload ON task TYPE <typed-shape>
  MIGRATE EXISTING ROWS AS task_payload_v1
  USING <expr> FALLBACK {};
```
- Named migration runs once and is re-runnable. Verify on a copy first.
- Success criteria: fields queryable/indexable; Kanban reads still work; row count unchanged.

**2.2 Computed fields for derived values**
- Move derived values (overdue/stale flags, completion ratios, effective scope labels) from Rust into schema `COMPUTED` fields.
- Guardrails: top-level only, cannot combine with `VALUE`/`DEFAULT`/`ASSERT`.
- Start with one field; measure before/after query cost.

**2.3 Company/project back-links — DECISION REQUIRED**
- Current `task.company_id`/`project_id` are `option<string>`, so `REFERENCE ... MATERIALIZE INTO` cannot be used.
- Option A: convert to `record<phoenix_project>` / `record<phoenix_company>` (large, enables one-field-read rollups).
- Option B: keep strings and accept reverse queries (no change).
- Recommended: A, but only after 2.1 succeeds.

**2.4 Named types**
- `DEFINE TYPE` for repeated unions (status enums, scopes) so constraints live in one place.

---

## Phase 3 — Vector and retrieval (needs provider decision)

**3.1 Real embeddings — DECISION REQUIRED**
- Option A: `embedding_provider = "openai"` + key → `text-embedding-3-small` (1536-dim, requires index resize).
- Option B: local Ollama (free, no key) → choose a 384-dim model to match existing HNSW/DISKANN indexes.
- Option B recommended: no external dependency, matches current `DIMENSION 384` indexes.

**3.2 Re-embed existing memory**
- Batch re-generate `embedding` for `memory_item`/`memory_vector` with the chosen model.
- Verify cosine distances are meaningful (related texts score closer than unrelated).

**3.3 Switch recall queries to 4.0 index-accelerated form**
```sql
ORDER BY vector::distance::cosine(embedding, $q) LIMIT k
```
- Add hybrid in one query: vector + `search::score` fulltext + graph traversal + field filters.
- Keep the current KNN operator queries as fallback until the new path is verified.

---

## Phase 4 — Optional upgrades (only if phases 1–3 are stable)

| Feature | Use for Phoenix |
|---|---|
| Client-side transactions | Capability ledger / outbox multi-step writes (snapshot isolation; SurrealKV refuses SERIALIZABLE) |
| File buckets (stable in 4.0) | Replace custom `attachment_store`, presigned URLs for UI uploads |
| `DEFINE API ... SECURITY INVOKER` | A few read-only aggregate endpoints; keep business logic in Rust |
| Spatial index | Only if location queries are added |
| Automatic write-conflict retries | Verify config; 4.0 retries standalone statements up to 10 times |
| Shaped results / query graph tracing | Optional performance and debugging wins |

**Do not do:** 3.x→4.x datastore upgrade (already 4.0.1), SurrealML migration (none present), TiKV changes (unused), SERIALIZABLE on SurrealKV.

---

## Phase 5 — Verification and rollout

After each phase:
1. `surreal export` again and diff record counts per table.
2. Run `/api/health` and storage integration tests.
3. Check server logs for index-build or migration warnings.
4. Keep the pre-change export for rollback until the next phase is signed off.

## Decision requests

1. Embeddings: **local Ollama (recommended)** or API key?
2. Typed payload pilot: **approve `task` table**?
3. Back-links: **convert IDs to record links** or **keep strings**?
4. May I run the export/backup and index rebuilds on the live DB now?
