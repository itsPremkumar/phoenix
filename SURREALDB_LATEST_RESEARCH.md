# SurrealDB Latest Version — Research & Analysis for Phoenix

Sources (checked 2026-11-21): official release index, 4.0.1 release notes, SurrealDB 4 launch/blog, Agent Memory announcement, and official Performance Best Practices (last modified 2026-11-19).

## 1. Latest version — Phoenix is already current

| Fact | Value |
|---|---|
| Latest stable | **SurrealDB 4.0.1**, released **Nov 9, 2026** |
| Current 4.x line | only 4.0.x (3 releases: beta.1, 4.0.0, 4.0.1) |
| Phoenix SDK | `surrealdb = "=4.0.1"` ✅ |
| Phoenix server binary | `surreal.exe` / `surreal-db.exe` 4.0.1 ✅ |

**No upgrade is needed or available.** 4.0.1 is the first patch and is mostly index fixes; 3.3.x is the older maintained line. Anything claiming 4.1/4.2 is not released.

## 2. What is genuinely new and "best" in 4.0

### Query engine
- **One executor** replaces multiple planners: each statement compiles to cached bytecode. Table `SELECT` permissions are planned with `WHERE`.
- **Parallel scans** for selective filters (e.g. brute-force KNN, 1-in-100 filters) — `SURREAL_MORSEL_PLACES` limits threads, `SURREAL_MORSEL_SPLIT_PASS_PPM` sets split threshold.
- **Disk spill** for sorts, GROUP BY, DISTINCT, joins past `SURREAL_MEMORY_LIMIT` (default ~2 GiB). Relevant to this low-RAM machine.
- `WHERE id IN [a,b]` is now a `RecordIdScan` (4.0), not a table scan.
- Named parts of array record IDs (`TYPE [city: string, time: datetime]`) turn equality+range into key-range scans.

### Vector / full-text / graph
- `ORDER BY vector::distance::cosine(embedding, $q) LIMIT k` answered by HNSW/DiskANN with pre-filtering.
- HNSW SIMD scoring; DiskANN 8-bit quantized codes; filtered KNN scores from the index.
- Ranked full-text with block skipping and a postings cache.
- Vector + full-text + graph traversal + filters in **one query, one transaction**.
- `SPATIAL` index; `MATERIALIZE INTO` stored back-references.

### Schema and operations
- `ALTER FIELD ... MIGRATE EXISTING ROWS AS <name> USING <expr> FALLBACK <v>` — named, one-time, re-runnable data migrations.
- `DEFINE TYPE` named types; sized integers/floats; `UNIQUE NULLS NOT DISTINCT`.
- Client-side transactions (begin → add → commit in app code).
- Stable file buckets + presigned URLs (no experimental flag).
- `DEFINE EXTENSION` (signed Wasm) replaces 3.x Surrealism modules.
- PostgreSQL and MySQL wire protocols with pgvector compatibility.
- Automatic retry of standalone statements that lose a write conflict.

### Managed Agent Memory (separate product, built on 4.0)
Persistent structured memory with: entity/attribute/relation extraction, reconciliation (add/update/supersede/uncertain), tri-temporal model (valid time / known time / DB time), provenance, hybrid retrieval, scopes (`org/x/user/y`), contexts, lifecycle (supersession/decay/forget), and traces. Published BEAM 1M: 77.2% mean, 57.1% strict, 82.9% ≥0.5 — weakest category is event ordering (49.7%).

## 3. Official performance best practices (what actually matters for Phoenix)

1. **Direct record access instead of `WHERE id = ...`** — `SELECT * FROM task:abc`, or in 4.0 `WHERE id IN [...]`. A `WHERE id = <number>` still scans.
2. **Boolean fields in `WHERE`** — `WHERE is_short` beats `WHERE data.len() < 10`; precompute `VALUE` booleans in schema.
3. **`UPSERT` + unique index** — both finds the record via the index and creates if absent; ideal for Phoenix's ledger/receipt upserts.
4. **`EXPLAIN`** — verify `IndexScan` / `RecordIdScan` instead of `TableScan` on hot queries.
5. **Index remote fields** — index both `access.user` and `user.role` for `WHERE user.role = 'admin'` index joins (relevant to company/project scope filters).
6. **`--log info|warn|error` only** — Phoenix already uses `warn` ✅.
7. **Embedded Rust**: enable `allocator` feature, and release profile `codegen-units=1, lto=true, opt-level=3, panic=abort, strip=true`; multi-thread Tokio with 10 MiB stack. Phoenix's embedded feature exists but the runtime is remote, so lower priority.
8. **Worker threads** default = CPU cores; one query ≈ one core. Low CPU under light load is expected — send independent queries concurrently.

## 4. Phoenix gap analysis — what to adopt (ranked)

| Priority | Item | Phoenix today | Action |
|---|---|---|---|
| P0 | Real embeddings | ✅ just enabled Ollama `all-minilm` 384-dim | Verify with `EXPLAIN` that recall uses HNSW; re-embed old records |
| P0 | `EXPLAIN` audit on hot queries | unknown | Run `EXPLAIN` on recall, ledger, kanban filters; add indexes/boolean fields where `TableScan` appears |
| P0 | Direct record access | many `WHERE id = $id` queries | Convert hot ones to record-ID lookups / `WHERE id IN [...]` |
| P1 | `UPSERT` + unique index | manual upserts in repositories | Where a unique index exists, switch to `UPSERT` |
| P1 | `MATERIALIZE INTO` back-links | 0 usages | Company/project back-links (needs record links first) |
| P1 | Named migrations for JSON `payload` | 0 usages, 295 payload mentions | Pilot on `task` with `MIGRATE EXISTING ROWS` |
| P1 | `SURREAL_MEMORY_LIMIT` | not set | Set to bound query memory on this low-RAM box |
| P2 | File buckets | 4 buckets, 1 `file::put` | Move custom attachment store to buckets + presigned URLs |
| P2 | Client-side transactions | not used | Ledger/outbox multi-step writes |
| P2 | `DEFINE API` | 0 | A few read-only aggregates (business logic stays in Rust) |
| P3 | Managed Agent Memory | custom memory substrate | Evaluate against Phoenix's memory; it may replace significant custom code, but it's a separate managed product |

## 5. What NOT to chase

- Upgrading to a newer version — 4.0.1 is latest.
- `BEGIN ISOLATION LEVEL SERIALIZABLE` — SurrealKV refuses it.
- SurrealML / Surrealism modules — removed in 4.0.
- Full PostgreSQL/MySQL parity work — Phoenix uses Rust SDK over WS; not needed.

## 6. Recommended next actions (storage only)

1. Run `EXPLAIN` on the 5 hottest queries (recall, ledger, kanban list, task lookup, memory put) and fix any `TableScan`.
2. Convert hot `WHERE id = $id` to direct record access.
3. Set `SURREAL_MEMORY_LIMIT` and restart the DB with `surrealkv://` (removes the last deprecation warning).
4. Re-embed existing memory with Ollama `all-minilm`.
5. Pilot `MATERIALIZE INTO` and `MIGRATE EXISTING ROWS` on a copy of the datastore first.
