# SurrealDB 4.x Storage Analysis — Phoenix

## 1. Where Phoenix stands today (measured)

| Item | Current value |
|---|---|
| Rust SDK | `surrealdb = "=4.0.1"` (workspace), `default-features = false`, features `protocol-ws`, `rustls` |
| Server binary | `C:\Program Files\SurrealDB\surreal.exe` → **4.0.1 for windows x86_64** |
| Connection | external server at `ws://127.0.0.1:8000`, namespace/database `phoenix/phoenix` |
| Embedded engine feature | `embedded-db` is **optional** (`default = []`); adds `kv-surrealkv`, `kv-mem`, `parse`, `cjk` |
| Storage crate size | `phoenix-storage-surrealdb`: **90,480 lines / 257 files**, 1.4 GB build artifacts |
| Schema | 264 `DEFINE TABLE`, 2,464 `DEFINE FIELD`, 460 `DEFINE INDEX`, 240 `SCHEMAFULL` |
| Already adopted | 26 FULLTEXT (BM25 + custom analyzers), 18 HNSW + 9 DISKANN (DIMENSION 384 DIST COSINE), 102 `REFERENCE`, 18 `COMPUTED` mentions across source (5 in schema), 5 `DEFINE FUNCTION`, 4 `DEFINE BUCKET`, 1 `file::put` |
| Not yet adopted | `MATERIALIZE INTO` = 0, `DEFINE API` = 0, `DEFINE TYPE` = 0, `ALTER FIELD ... MIGRATE EXISTING ROWS` = 0, `BEGIN ISOLATION LEVEL` = 0, `ORDER BY vector::distance` = 0 |
| Legacy patterns | 295 `payload` mentions in storage source (JSON blob columns); custom attachment store at `phoenix-storage-surrealdb/src/attachment_store` |
| Known weak spot | retrieval still falls back to `HashingEmbedder` (deterministic token hashing) — vector indexes exist but the embeddings are not semantic |

**Bottom line: Phoenix is already on the newest SurrealDB (4.0.1) and already uses most of the powerful 3.x features. The remaining wins are about *how* it uses them, not upgrading.**

## 2. What changed in SurrealDB 3.0 and 4.0 (official)

### 3.0 — architecture and developer experience
- **Computed fields replace `future`** — `DEFINE FIELD can_drive ON person COMPUTED age > 18`. Logic defined once in schema, evaluated at query time; no per-record evaluation.
- **Record references** — `TYPE record<person> REFERENCE`, bidirectional traversal with `<~`.
- **Client-side transactions** — begin → add operations across requests → commit/cancel in application code, still ACID.
- **`DEFINE API`** — custom endpoints and middleware inside the database; `--deny-arbitrary-query` for guests.
- **New indexing foundation** — compound indexes with prefix+range, descending order, LIMIT-aware scans, normalized numeric keys, full-text `OR` (`@OR@`), concurrent index builds.
- **File support** — `DEFINE BUCKET`, file pointers `f"bucket:/path"`, `.put()/.get()/.head()`.
- **Surrealism** → renamed to **extensions** in 4.0 — Rust/Wasm logic inside the DB, signed with capabilities.
- **Agent-memory focus** — vectors, graph, full text, multi-modal in one engine.

### 4.0 — new query core and agent features
- **One executor** — statement compiled to cached bytecode; table permissions planned with `WHERE`; parallel scans; sorts/group-by/join spill to disk (`SURREAL_MEMORY_LIMIT`).
- **PostgreSQL and MySQL wire protocols** — `--postgres-bind`, `--mysql-bind`; `psql`/`mysql`/Prisma/Drizzle work unchanged; pgvector compatible.
- **Extensions with signatures and capabilities** — `DEFINE EXTENSION ... SIGNER {...} CAPABILITIES {...}`.
- **`ALTER FIELD ... MIGRATE EXISTING ROWS AS <name> USING <expr> FALLBACK <v>`** — schema type changes also convert existing records, once, in background.
- **Sized numbers** — `u8/u16/f32/...`, CBOR v2.
- **`BEGIN ISOLATION LEVEL SERIALIZABLE`, `BEGIN READ ONLY`** — Serializable transactions (in-memory/SurrealDS; **SurrealKV refuses it**).
- **SurrealKV is the only on-disk engine** — RocksDB/IndexedDB removed; `rocksdb://` paths open via SurrealKV with `SURREAL_EXPERIMENTAL_UPGRADE_FROM_3X=true`. Dead blocks out of cache; one benchmark peak memory 35.7 GiB → 8.0 GiB.
- **Vector/full-text speedups** — HNSW SIMD scoring, DiskANN 8-bit quantized codes, `ORDER BY vector::distance::cosine(embedding, $q) LIMIT k` answered by index, ranked full-text with block skipping, pre-filtered KNN.
- **Stored back-references** — `REFERENCE ... MATERIALIZE INTO table.field` keeps incoming links on the record itself.
- **Stable file storage** — buckets no longer experimental, presigned URLs, `/bucket` HTTP routes.
- **Named types** (`DEFINE TYPE`), **spatial index**, **unique nulls**, **automatic retries** on write conflicts, **shaped results**, **query graph tracing**, **scoped URLs**.

## 3. Concrete opportunities for Phoenix (ranked)

### P0 — Compile-time and binary-size win (no behavior change)
**Drop `embedded-db` from the default CLI build.** Phoenix connects to an external server over `ws://`; the embedded `kv-surrealkv`/`kv-mem`, `parse` and `cjk` features are not needed for that path. Building without them removes a large part of the `surrealdb` dependency tree — likely the single biggest lever on the ~30–77 min cold builds. Keep `embedded-db` as an opt-in feature for the embedded/desktop use case. (Verify no code path calls embedded-only APIs unconditionally first.)

### P0 — Use 4.0 query executor to help the low-RAM machine
- Parallel scans and disk spilling (`SURREAL_MEMORY_LIMIT`) mean large aggregates no longer blow up memory.
- Add explicit `ORDER BY` wherever code relies on row order — 4.0 parallel scans return rows in **any order** without it. This is a correctness fix, not just optimization.
- Rebuild any old HNSW indexes using `JACCARD`/`PEARSON` and BM25 full-text indexes to get the new faster layouts.

### P1 — Real semantic memory (the biggest product gap)
Phoenix already has 6 HNSW + several DISKANN indexes at 384 dimensions, but retrieval warns `no local/remote embedding model configured; falling back to HashingEmbedder`. Semantic recall is therefore fake.
- Configure a real embedding provider (local model or API) producing 384-dim vectors.
- Switch queries to 4.0's index-accelerated form: `ORDER BY vector::distance::cosine(embedding, $q) LIMIT k` (works with HNSW/DiskANN and pre-filtering).
- Add a full-text + vector hybrid in one query (4.0 supports vector + fulltext + graph + filters in one ACID query) — directly upgrades agent recall.

### P1 — Replace JSON payload blobs with typed schema fields
Many Phoenix tables still keep a `payload option<string>` JSON document (Kanban `CardPayload` is one example). 4.0 makes this cheap to fix safely:
```
ALTER FIELD payload ON task TYPE ... MIGRATE EXISTING ROWS AS task_fields USING <...> FALLBACK ...;
```
Named migrations run once and are safe to re-run. Benefits: indexable columns, real constraints, no manual serde bridges, fewer repository lines.

### P1 — Use `MATERIALIZE INTO` instead of manual back-reference queries
Phoenix already uses 102 `REFERENCE` definitions. 4.0's `MATERIALIZE INTO table.field` stores the incoming links on the referenced record, so "all cards for this company/project" becomes a single field read instead of a reverse query. Directly relevant to the company/project mapping work just shipped.

### P1 — Computed fields for derived values
Only 5 `COMPUTED` fields today. Move derived values (overdue/stale flags, completion ratios, scope labels, effective permissions) into schema `COMPUTED` fields so they cannot drift between API and UI. Guardrails: top-level only, cannot combine with `VALUE`/`DEFAULT`/`ASSERT`.

### P2 — Client-side transactions for multi-step ledger writes
Phoenix's capability ledger, proactive state saves, and outbox/receipt writes are multi-step. 3.0 client-side transactions let that decision logic live in Rust while keeping ACID. (Note: `SERIALIZABLE` is refused by SurrealKV, so use snapshot isolation + retries.)

### P2 — Native file buckets for attachments
Phoenix has a custom attachment store. 4.0 file storage is stable (no experimental flag), supports buckets, presigned URLs and `/bucket` HTTP routes. Could replace custom file handling for card attachments and artifacts.

### P2 — `DEFINE API` for read-only dashboard endpoints
0 `DEFINE API` today; Phoenix has 118,200 lines in `phoenix-api` with hundreds of routes. Simple read-only aggregations could move into the DB with `SECURITY INVOKER`, reducing Rust code and network round-trips. Keep business logic in Rust.

### P3 — Database-level AI (extensions / Spectron)
`DEFINE EXTENSION` (signed Wasm) can run embedding, classification or policy logic inside a transaction. SurrealDB's managed **Agent Memory / Spectron** service offers typed memory, knowledge graph, provenance and temporal recall as a separate product — evaluate only if Phoenix wants to outsource memory.

## 4. Migration risks and required checks

1. **One-way upgrade** — a 4.0-upgraded datastore cannot be opened by 3.x. Take an export first.
2. **Opt-in required** — 4.0 refuses a 3.x datastore unless started with `SURREAL_EXPERIMENTAL_UPGRADE_FROM_3X=true` (or embedded `experimental_upgrade_from_3x`).
3. **SDK before server** — already satisfied (4.0.1 SDK + 4.0.1 server).
4. **Remove SurrealML models** before upgrading (4.0 refuses to start if any remain).
5. **Rebuild indexes** — HNSW `JACCARD`/`PEARSON`, BM25 full-text with deletes, DiskANN `TYPE I8/U8` above 33025 dimensions.
6. **Row order** — add `ORDER BY` wherever relied upon.
7. **`--allow-experimental files`** now refused; `DEFINE BUCKET` needs a `BACKEND`.
8. **RocksDB path** — currently started with `rocksdb://…`; 4.0 opens it through SurrealKV. Prefer an explicit `surrealkv://` path and `skv migrate` for a clean conversion.

## 5. Suggested execution order

1. Add explicit `ORDER BY` where needed (correctness on 4.0).
2. Verify no embedded-only API usage; make `embedded-db` opt-in in the CLI → measure build time drop.
3. Configure a real 384-dim embedding provider; switch recall queries to `vector::distance::cosine` + hybrid full-text.
4. Pilot `MATERIALIZE INTO` on the company/project mapping and `COMPUTED` on one derived field.
5. Migrate one JSON `payload` table to typed fields with a named `MIGRATE EXISTING ROWS`.
6. Evaluate client-side transactions and file buckets for the ledger and attachment store.
