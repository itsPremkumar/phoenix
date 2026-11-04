# ADR-012: SurrealDB is Phoenix's primary database

- Status: accepted
- Date: 2026-10-22
- Scope: `crates/platform/storage/phoenix-storage-surrealdb`, the `[database]` configuration section,
  `crates/phoenix-storage`, and the durability of every Phoenix record

**Supersedes:** `docs/adr/ADR-003-sqlite-only-store.md`, for the *primary* store. SQLite
remains the migration source and the store for the repositories that have not been
ported yet, and `docs/adr/ADR-003` is not withdrawn until the last of them has moved.

**Evidence:** `docs/TURSO_FEASIBILITY_REPORT.md` and the schema and feature validation
recorded in `crates/platform/storage/phoenix-storage-surrealdb/src/schema.rs`. Every claim below was
executed against SurrealDB 3.3.4.

---

## Context

Phoenix keeps its durable state in one SQLite file: 126 tables, roughly 700 hand-written
SQL queries, an FTS5 full-text index with three triggers, fifteen `WITHOUT ROWID`
tables, and a vector index that Phoenix builds itself.

That store was chosen for good reasons, and `docs/adr/ADR-003-sqlite-only-store.md`
records them: one engine, one failure mode, one backup story, a local-only install with
no service to run.

It also has a ceiling, and the ceiling is on the axis Phoenix is built to stress.

### The ceiling is one writer

SQLite allows a single writer. Phoenix opens an immediate transaction for every write
across roughly thirty sites, runs a task scheduler that polls for claims, and lets
bots, swarms and subagents run concurrently up to a configured `max_concurrency` of 128.
Every one of those writers queues behind the same lock, and the only thing softening
the queue is `busy_timeout`.

### The ceiling is also a vocabulary

Two of Phoenix's subsystems were built by hand because SQLite could not do them.

* **Semantic search.** Embeddings are stored as little-endian `f32` BLOBs and cosine
  similarity is computed in Rust over every record, on every query. There is no index.
  At the store's current scale — a 1.62 MB database, which could hold at most about
  1,100 vectors — brute force is the right choice, and Phoenix's own `STORAGE_ARCHITECTURE_PLAN.md`
  says so explicitly. The plan is to move to an approximate index when local
  measurements justify it, and to evaluate a vetted extension when they do.
* **Hybrid retrieval.** A keyword index and a vector index are ranked separately and
  fused with reciprocal rank fusion, in Rust, in `crates/plugins/memory/phoenix-memory`.

Both were written knowing the engine would not do them.

### The options

Three engines were installed and run against Phoenix's real databases.

| | SQLite | Turso 0.8.3 | SurrealDB 3.3.4 |
|---|---|---|---|
| Language | SQL | SQL | SurrealQL |
| File format | — | the same as SQLite | its own |
| Approximate vector search | none | exact only; HNSW on the roadmap | **HNSW and DISKANN** |
| Hybrid fusion | in Rust | in Rust | **`search::rrf()` in the database** |
| Graph traversal | a join | a join | **native record links and `RELATE`** |
| Referential integrity | hand-written | hand-written | **`DEFINE FIELD … REFERENCE … ON DELETE CASCADE`** |
| Retrieval traces | a log of the hits | a log of the hits | **candidates, per-signal contributions, duration** |
| Live updates | polling | polling | **`LIVE SELECT`, with `DIFF`** |
| Change replay | a hand-rolled journal | CDC, experimental | **`CHANGEFEED` and `SHOW CHANGES`** |
| Row permissions | hand-built in `phoenix-identity` | hand-built | **`PERMISSIONS` expressions** |
| Concurrent writers | one | MVCC | snapshot isolation with conflict detection |
| Licence | public domain | MIT | BSL 1.1, Apache 2.0 from 2030-01-01 |

Turso was measured first and in depth, and the report is in
`docs/TURSO_FEASIBILITY_REPORT.md`. Two of its findings were decisive.

**Turso cannot open a Phoenix database.** Fifteen `WITHOUT ROWID` tables and the FTS5
virtual tables and their shadow tables are unusable, which is 30 blockers across 21
tables, and the engine answers `Internal error: Missing automatic index entry for
primary key on table task_runs` before it reads a single row. The remediation is
bounded and has been proven viable, but it is remediation.

**Turso has no approximate vector search.** The native vector type is exact only, and
the HNSW index is on the roadmap. So the one subsystem where a better engine would help
most, Turso does not help.

SurrealDB has both, and its graph, trace, live-query and reference-integrity features
close the other gaps in the table.

### The cost of a port

This is a port, not a swap. SurrealQL is not SQL: `CREATE TABLE` becomes `DEFINE TABLE`
and `DEFINE FIELD`, `ON CONFLICT` becomes `UPSERT`, `datetime('now')` becomes
`time::now()`, `MATCH` becomes the `@0@` operator, and there is no `PRAGMA` and no
`sqlite_master` introspection. Every one of Phoenix's 126 tables and roughly 700
queries has to be rewritten, and the row types need `SurrealValue` rather than `serde`.

Two costs are structural rather than incidental.

**The datastore is a directory, not a file.** Phoenix's backup is a `VACUUM INTO`
snapshot beside a checksummed manifest, and its restore refuses a snapshot whose digest
does not match. The same contract is kept, with SurrealDB's own export format.

**One process owns the datastore.** SurrealKV and RocksDB lock their directory, and a
second process that opens the same path fails. Phoenix's CLI commands — `doctor`,
`auth`, `exec`, `apply` — each open the database in their own process, and they run
alongside the server. So Phoenix either owns the datastore outright, in one process, or
talks to a SurrealDB server over the loopback interface.

---

## Decision

**SurrealDB is Phoenix's primary database.** The engine is SurrealDB 3.3.4, the query
language is SurrealQL, and the storage engine is `SurrealKV`, which is pure Rust and
needs no C compiler.

### 1. The port is staged, and it starts where the engine's advantage is largest

The order is not a matter of taste. It follows the data.

| Stage | What moves | Why here |
|---|---|---|
| 0 | The asynchronous `Engine` seam | The prerequisite for every later stage. It also implements the `WorkflowStore` and `MemoryStore` traits that `docs/STORAGE_ARCHITECTURE_PLAN.md` specifies and no code implements yet |
| 1 | A shadow-read harness: every repository test runs against both engines | Parity is proven before a production path moves |
| 2 | The agent memory and retrieval store | The most document-shaped data, and the largest gain: HNSW, `search::rrf()`, the graph, and the retrieval traces |
| 3 | The task graph and the workforce | The task dependency graph and the swarm membership become traversals rather than joins |
| 4 | The event journal and the usage records | Become a versionstamped changefeed rather than a hand-rolled one |
| 5 | The relational core: threads, messages, runs, identity, approvals | The highest-risk, lowest-gain part. **Last** |
| 6 | Cut over, and drop SQLite | Only after every stage is green |

### 2. The schema is defined once, in SurrealQL, and it is idempotent

`crates/platform/storage/phoenix-storage-surrealdb/src/schema.rs` is the only place a table, a field or
an index is declared. Every statement is idempotent, because the schema is applied on
every open.

Three properties of the schema were established by running it, not by reading about it.

**A record's identifier is not stored in the `id` field.** SurrealDB reserves `id` for
the record identifier, so Phoenix's own identifier lives in a `record_id` field beside
it.

**An edge table is schemaless and does not constrain `in` or `out`.** A `SCHEMAFULL`
edge table, or a `TYPE record` constraint on `in`, turns SurrealDB's *relation* record
into a normal record, and the engine then answers "found record, which is a relation,
but expected a NORMAL" whenever the edge is read. The edge's own fields — the kind, the
weight, the validity window — are declared normally.

**A record identifier is never written into a query string.** Phoenix's identifiers are
UUIDs, and a hyphen is also SurrealQL's graph arrow, so `memory_item:6f1c…-…` does not
parse. The implementation uses the SDK's typed entry points, which escape correctly.

**A changed definition does not reach an existing datastore.** `IF NOT EXISTS` makes the
schema safe to re-apply, but it also means that editing an event, a field or an index
here changes new datastores only. The file is therefore append-only until a recorded
migration mechanism exists: changing an existing definition requires an explicit
`OVERWRITE` (or `REMOVE` followed by `DEFINE`) applied once by a migration.

### 3. The vector lives apart from the record

`memory_vector` carries the embeddings and the HNSW index. `memory_item` carries the
record. The record is authoritative; the vector is derived and can be rebuilt.

This is the rule Phoenix already applies to its full-text index — *"the index is
rebuilt, never patched"* — and it is why the embedding model can be changed without
touching a single record, and why the HNSW index can be declared at a fixed dimension
without the record being coupled to an embedding model.

### 4. The retrieval trace is a first-class record

Every recall writes a `memory_recall_trace`: the query, the strategy, the signals that
were consulted, the candidates that were considered, the per-signal contribution of
each, and how long the search took.

Phoenix's own rule is that *"a search that can lie about what was said"* is a broken
search, and that a search must return real rows. A trace is what makes a search
auditable, and it is the capability Phoenix's own memory store was missing.

### 5. SQLite remains, as the migration source and the fallback

SQLite is not deleted. It is the source the migration reads, and it holds the
repositories that have not been ported. The `[database] engine` setting chooses between
them, and the default is `surreal`.

A `storage_engine` marker records which engine wrote a datastore, so the wrong engine
refuses to open it rather than discovering the mismatch halfway through a write.

### 6. The licence is accepted, with the terms recorded

SurrealDB is licensed under the Business Source License 1.1 and becomes Apache 2.0 on
2030-01-01. The additional use grant forbids using the work *as a database service*,
which Phoenix does not do: it is an application, not a database product. The licence
text is retained in `licenses/` and the notice is recorded in `THIRD_PARTY_NOTICES.md`,
alongside the MIT and Apache texts already there.

### 7. The database enforces two invariants itself

Two rules are enforced by `DEFINE EVENT`, inside the same commit as the write that would
otherwise break them, rather than by application code that a second writer could bypass.

- **A keyed memory record supersedes the record it replaces.** Creating a record with a
  `key` marks the previous live record with that `scope` and `key` as `superseded`, with
  `superseded_by` pointing at the replacement. No reader can observe two live records for
  one key.
- **A terminal run event closes its run.** Appending a `completed`, `failed` or
  `cancelled` event to a run's journal sets the run's `state` and `finished_at`. The
  journal is the source of truth; the run row is a projection of it.

Both are covered by tests that run against a real engine, not by inspection. A trigger
that only wrote a log line was rejected: an event is earned only when something depends
on it.

## Consequences

- **Phoenix gains the capabilities it was missing**: approximate vector search, hybrid
  fusion inside the database, a native graph, enforced referential integrity, retrieval
  traces, live queries, versionstamped change replay, row-level permissions, and
  multi-tenancy.
- **Phoenix loses the single file.** The datastore is a directory, the backup is an
  export with a checksummed manifest rather than a `VACUUM INTO` snapshot, and
  `crates/phoenix-storage/src/backup.rs` and the restore drill are rewritten.
- **Phoenix gains a process boundary.** Either one process owns the datastore, or
  Phoenix talks to a SurrealDB server over the loopback interface. The second is the
  recommended shape, because it is what the CLI commands already assume.
- **The port is weeks of work, not days.** The staged plan above is the mitigation, and
  SQLite stays in place until the last stage is green.
- **`SurrealValue` replaces `serde` on the record types.** The derive does not read
  `#[serde(…)]` attributes, so a field that was flattened needs `#[surreal(flatten)]`.
  This is mechanical, and it is done in stage 0 rather than discovered in stage 2.
- **The `kv-surrealkv` engine is a beta.** It is the pure-Rust choice and it is what
  Phoenix uses. If it proves unstable, the fallback is RocksDB, which is mature and
  needs a C++ compiler.
- **SurrealDB 3.x is eight months old and releases monthly.** A patch release can
  change behaviour, as 3.3.4's own notes show. Phoenix pins the version exactly and
  keeps SQLite as the fallback for that reason.
- **The single-writer ceiling is gone.** Snapshot isolation with write-conflict
  detection is what makes a hundred concurrent agents a supported shape rather than a
  queue.
- **The two "advanced" retrieval subsystems Phoenix wrote by hand come back
  engineered.** Approximate search and rank fusion were workarounds for a missing
  feature. They are now the engine's job, and Phoenix's code is smaller.

## Alternatives considered

| Alternative | Why not |
|---|---|
| Stay on SQLite | Accepts a known ceiling on the exact axis Phoenix stresses, and keeps two subsystems Phoenix wrote by hand because the engine could not do them |
| Turso | Measured in depth. It cannot open a Phoenix database without a schema remediation, it has no approximate vector search, and it is pre-1.0. It remains a credible fallback, and the tooling in `docs/TURSO_FEASIBILITY_REPORT.md` applies to it too |
| libSQL | The older fork, being superseded by Turso. It needs a C compiler for its local core, which forfeits the pure-Rust benefit, and it has no MVCC writer |
| DuckDB, Postgres, or a server database | `docs/STORAGE_ARCHITECTURE_PLAN.md` rules these out for a local-only, zero-service installation |
| A dedicated vector database | The memory store is one of several Phoenix subsystems, not a separate service. Splitting it out adds a second datastore, a second consistency story and a second backup, for a problem the primary engine now solves in one place |
| SurrealDB Agent Memory, the product | It is an application tier that runs as an HTTP service in front of SurrealDB, and there is *no* supported in-process API. Phoenix's own memory crate is a peer of it, not a subset of it: Phoenix has 24 memory types against its 6 categories, a local embedder that needs no API key, and offline operation. The **database's** features are adopted; the **product** is not |
| Port the whole thing at once | The staged plan exists so that a regression is found by a test, in one stage, with SQLite still in place. A big-bang port has neither property |

## Related documents

- `docs/TURSO_FEASIBILITY_REPORT.md` — the measured evidence for the comparison
- `docs/TURSO_ADOPTION_PLAN.md` — the staged plan, and the seams it defines
- `docs/STORAGE_ARCHITECTURE_PLAN.md` — the storage inventory this decision revises
- `crates/platform/storage/phoenix-storage-surrealdb/src/schema.rs` — the schema, and the three
  properties that were established by running it
