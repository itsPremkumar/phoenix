# SurrealDB Optimization Plan

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: adopted · Created: 2026-12-06 · Owner: engineering

Scope: Phoenix's external SurrealDB store (server component), the Rust client SDK, and every
query/repository Phoenix runs against it. External server only - never embed a storage engine.

## 1. Version state (verified from crates.io and the component store, 2026-12-06)

| | Version | Source |
|---|---|---|
| Latest published `surrealdb` crate | **4.0.2** (2026-12-02) | crates.io API |
| Phoenix workspace pin | 4.0.1 | root `Cargo.toml` |
| Installed server component | 4.0.1 | `.surrealdb/components/db/4.0.1` |

The 4.x line is the current major: a rebuilt query core (indexed queries ~22x faster than 3.x,
full scans 2.3x, CRUD ~42%), SurrealKV as the only persistent engine, and vector-index gains.
4.0.2 is a patch on that line.

### Upgrade procedure (client and server together)
1. Stop the store; take a file-level backup of `surreal-data` (the verified method; logical
   export over ws is not supported by this build).
2. Update the server component to 4.0.2 via the component manager (`surreal upgrade` or the
   pinned component install).
3. Bump the workspace pin `surrealdb` to 4.0.2 (manifest only; never hand-edit `Cargo.lock`).
4. Start the store, then Phoenix; verify `/health`, `/api/ready`, LIVE SELECT updates, a schema
   read, and one agent prompt.
5. Run the storage-crate Cargo gates. Rollback: restore the 4.0.1 component and the backup.

## 2. Index audit (highest value)

For every repository query with a `WHERE`, run `EXPLAIN` and confirm an index is chosen.

Rules from the official performance guide:
- Define indexes on the exact `WHERE` shape; a slightly different condition falls back to a
  full scan.
- Index high-cardinality fields; do not index everything (indexes cost storage and writes).
- `UPDATE`/`UPSERT`/`DELETE ... WHERE` use indexes the same way as `SELECT`.
- Use a count index for frequent counts, HNSW/DISKANN for vector search.
- Define on a live database with `CONCURRENTLY` and monitor with `INFO FOR INDEX`.
- After upgrading across vector-index fixes, `REBUILD INDEX` any affected vector index.

Deliverable: `docs/consolidation/audits/surrealdb-index-audit.md` - one row per repository
query: SurrealQL shape, table, index chosen (yes/no), missing index recommendation, severity.

## 3. Client and query discipline

- One connection pool, clients reused; never build a client per request.
- Bound every query with a timeout; expose the slow-query threshold
  (`PHOENIX_SLOW_QUERY_MS`) as runtime configuration.
- Projections instead of `SELECT *`; paginate large reads.
- Avoid N+1 over ws: batch related reads into one statement or transaction.
- One transaction per logical unit (the runtime-config repository already does version-check +
  write + audit in one retried transaction).
- Retry only on retryable errors (transaction conflict is retryable; auth/validation is not).

## 4. Server tuning for this host

- `SURREAL_RUNTIME_WORKER_THREADS`: default is cores (min 4); on the ~6 GB host cap at 2-4 so
  Phoenix keeps memory.
- `SURREAL_MORSEL_PLACES` / `SURREAL_MORSEL_SPLIT_PASS_PPM`: 4.0 parallel scans; leave defaults
  until `crud-bench` says otherwise.
- Keep `--log warn`; capture store output to a dated file (launcher fix designed).
- Keep SurrealKV (`surrealkv://`); it is the only persistent engine in 4.0 and has the lowest
  resting memory of the benchmarked engines.

## 5. LIVE SELECT hygiene

- Each subscription must have a real consumer; drop unused ones.
- Review table permissions for every live-subscribed table (historical LIVE-query data
  exposure advisories on older lines).
- Watcher termination now propagates (storage-live fix), so a dead subscription triggers a
  visible supervised restart instead of a silent wedge.

## 6. Durability and operations

- Verified backup: stop the store, copy `surreal-data`, verify hashes, restart.
- Restore drill performed at least once and documented.
- One supervised store; task restart-on-failure, unlimited runtime (applied 2026-12-06).
- Isolated test store for DB-backed suites (applied: port 18000, temp data dir).
- Node-registration conflict noise is internal retry pressure; the isolated test store removes
  the dominant amplifier. If it persists while idle, treat as an upstream engine issue.

## 7. Schema practices

- `DEFINE FIELD` types/assertions for invariants the database must never violate; business
  validation stays in Rust.
- Per-table permissions reviewed.
- Migrations append-only, checksum-verified, startup-applied; validate-vs-apply remains a boot
  policy (`PHOENIX_SCHEMA_MIGRATE_ON_START`).

## 8. Measurement

Use `crud-bench` (the vendor harness) or the slow-query log before/after each change; keep only
changes that move latency or error rate. Record results in the index audit document.

## 9. Execution order

1. Upgrade to 4.0.2 (backup first) - or defer until the Cargo gate is idle.
2. `EXPLAIN` audit + missing indexes.
3. Worker-thread cap + store log capture at the next store restart.
4. Query timeout/slow-query runtime settings + pool discipline.
5. LIVE SELECT consumer/permission review.
6. Restore drill.
7. `crud-bench` before/after measurement.

## Definition of done

Every repository query has a documented plan (indexed or justified scan); the version is
current and aligned; store output is captured; timeouts and slow-query logging are runtime
configurable; a restore drill is recorded; and the measured before/after numbers are stored in
the audit document.
