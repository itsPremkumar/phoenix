# SurrealDB architecture

## Overview and purpose

SurrealDB is Phoenix's only durable store. It runs as an **external server**
(default endpoint in `config/endpoints.json`) and is accessed through the Rust client SDK.
No storage engine is embedded in the Phoenix process: `mem://`, `kv-mem`,
`kv-surrealkv` and `embedded-db` are forbidden and absent from every manifest.

- Client pin: `surrealdb` (pinned; see `config/versions.json` for the version and `Cargo.toml` for the feature set) with `default-features = false`,
  features `protocol-ws`, `protocol-http`, `rustls`.
- Version authority: `config/versions.json` (`surrealdb` key).
- The `protocol-http` feature exists only because the pinned WebSocket engine
  does not implement the export/import RPCs used by backup; backup opens a
  short-lived HTTP connection to the same external server.

## Relevant source directories and crates

| Crate | Path | Role |
|---|---|---|
| `phoenix-surreal-engine` | `crates/platform/storage/phoenix-surreal-engine` | Connection, config, errors, migration runner, transactions, backup primitives, retention |
| `phoenix-storage-schema` | `.../phoenix-storage-schema` | All DDL as `.surql` migrations, checksums, schema constants |
| `phoenix-storage-records` | `.../phoenix-storage-records` | Stored row types |
| `phoenix-storage-contracts` | `.../phoenix-storage-contracts` | Repository traits, memory substrate contract |
| `phoenix-storage-*-repos` | `.../phoenix-storage-*-repos` | Domain repositories |
| `phoenix-storage-facade` | `.../phoenix-storage-facade` | Composition root and compat `Store` |
| `phoenix-storage-persistence` | `.../phoenix-storage-persistence` | Recovery coordinator |
| `phoenix-storage-backup` | `.../phoenix-storage-backup` | Backup, verify, restore, staged switch |
| `phoenix-storage-live` | `.../phoenix-storage-live` | Live-query hub and change feed |

## Important types and traits

- `Db = Surreal<Any>` and `SurrealEngine` (`connection/mod.rs:15`, `:338-355`).
- `SurrealEndpoint::{Local, Remote}` (`config.rs:244-256`); `Remote` must be
  `ws://`/`wss://` with no inline credentials; non-loopback requires `wss://`
  and a username.
- `SurrealError` (`error.rs:5-23`) with typed conflict classification.
- ~60 `*Repository` contract traits in `phoenix-storage-contracts`.

## Connection lifecycle

```mermaid
sequenceDiagram
  participant P as Phoenix process
  participant E as SurrealEngine
  participant S as External SurrealDB
  P->>E: open(config)
  E->>E: validate tuning + endpoint
  E->>S: connect (retry, backoff 100-1000ms)
  E->>S: signin (if credentials)
  E->>S: use_ns / use_db
  E->>S: schema preflight (checksums)
  E->>S: apply pending migrations
  E->>S: write engine marker
  P->>E: query / transaction
  E->>S: statements with $bind parameters
  P->>E: shutdown
  E->>S: db.shutdown()
```

- Open retries: 20 attempts remote, 6 local, exponential backoff
  (`connection/mod.rs:2067-2093`).
- There is no automatic reconnect for the main query connection; retries
  exist on open, on live streams (6 attempts) and on transaction conflicts.
- Query timeout: 30 s default (`query_timeout_ms`), enforced by the SDK and by
  an additional `tokio::time::timeout` per statement with a slow-query warning
  at 1,000 ms (`connection/mod.rs:1637-1675`).
- Local endpoints are rejected for client opens (`reject_local_client`,
  `connection/mod.rs:2036-2045`): the CLI supervises the SurrealDB server as a
  separate process, and the client always connects over `ws://`.

## Query patterns

Four patterns coexist; raw SurrealQL with bound parameters dominates:

1. Raw SurrealQL through engine helpers (`query`, `query_with`, `execute_with`).
2. Typed SDK CRUD (`.upsert(id).content(row)`, `.select(id)`,
   `.query(sql).bind(...).take(0)`).
3. Typed row decoding via `#[derive(surrealdb::types::SurrealValue)]`.
4. Repository abstraction over contract traits.

Example of hybrid recall (memory repository):

```surql
LET $lexical = (
    SELECT record_id AS id, search::score(0) AS bm25
    FROM memory_item
    WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND state = 'active' AND search_text @0@ $q
    ORDER BY bm25 DESC LIMIT $pool
);
LET $vector = (
    SELECT record_id AS id, vector::distance::knn() AS distance
    FROM memory_vector
    WHERE owner_id = $owner AND ($all_scopes OR scope = $scope) AND embedding <|128,256|> $v
    ORDER BY distance LIMIT $pool
);
RETURN search::rrf([$lexical, $vector], $limit, 60);
```

Values are always `$`-bound. Table names are interpolated only after
validation (live hub, changefeed) or come from fixed constants.

## Schema

- 51 `.surql` migration files under
  `crates/platform/storage/phoenix-storage-schema/migrations/`; latest version
  121; 48 in the boot set (46 base + checksum rebaseline + server permissions),
  4 staged consolidation files embedded but excluded by default.
- 632 `DEFINE TABLE` statements resolving to **297 unique table names**, 41
  relation tables, 621 `DEFINE INDEX`, 26 full-text, 9 HNSW, 5 DISKANN, 2
  analyzers, 8 functions.
- Mostly `SCHEMAFULL` with typed fields and `ASSERT` invariants.
- Embedding dimension is 384 everywhere (`schema/mod.rs:11`).

## Migrations

- Runner: `apply_schema_with_policy` in `phoenix-surreal-engine`
  (`connection/mod.rs:819-864`).
- Ledger: `schema_version` and `schema_backfill` tables bootstrapped in code.
- Checksums: SHA-256 of raw file bytes; preflight verifies every embedded file
  and refuses on drift; a one-shot rebaseline requires
  `PHOENIX_MIGRATION_REBASELINE=1`.
- Data backfills are recorded pending and executed only by `phoenix db migrate`.
- Atomicity model is "idempotency by invariant", not a server transaction
  (documented at `connection/mod.rs:974-984`).
- `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` refuses to start with pending
  migrations.
- `surrealkit.toml` is for static analysis only and is not a second migration
  authority.

## Indexes and vector search

- HNSW (9): memory vector/item, entity, profile, skill, hierarchy, graph
  chunks/entities/relations; all dimension 384, cosine, default build
  parameters.
- DISKANN (5): company docs, project decisions, memory archive, graph
  community, skill docs.
- Full-text (26): BM25 over `phoenix_prose` and `memory_text_analyzer`.
- Index-usage regression tests assert `EXPLAIN` plans name the expected index
  and contain no `TableScan` for hot queries
  (`tests/integration/phoenix-storage-surrealdb/explain_plans.rs`).

## Transactions, persistence and recovery

- `transaction` retries begin-conflicts only; `transaction_with_retry` retries
  begin and commit by re-running the body factory
  (`connection/mod.rs:1714-1821`), 4 attempts by default with jittered backoff.
- Many write paths use in-statement `BEGIN TRANSACTION; ... COMMIT
  TRANSACTION;`.
- Durability evidence: engine marker, `checkpoint()` writing a monotonic
  checkpoint row in a transaction (an auditable barrier, explicitly not a WAL
  truncation), restart-persistence tests that drop and reopen the engine.
- Recovery: `RecoveryCoordinator` over checkpoints plus an idempotency ledger.

## Backup and restore

`phoenix-storage-backup`:

1. checkpoint → export to a temp snapshot over HTTP → table row counts from
   `INFO FOR DB` → manifest with SHA-256, size, namespace/database/owner,
   schema revision and timestamp.
2. verify: reject symlinks/non-regular files, re-hash with size/mtime
   stability, refuse truncated or edited snapshots, refuse a newer schema
   revision.
3. restore: verify target identity, refuse an active target, reserve a **new**
   database, import, compare row counts with the manifest, then apply schema
   and health-check.
4. staged switch (plan → verify staged → atomic switch) so a restore never
   overwrites the live store.

## Data isolation (tenancy)

Identity is namespace/database; production defaults `phoenix`/`phoenix`, tests
use namespace `phoenix_test` with a unique database per open. The application
signs in as root, so SurrealDB table permissions are defense-in-depth; owner
scoping is enforced by the repositories binding the configured owner in every
query. Only 20 reviewed tables keep an owner predicate; the rest are
`PERMISSIONS NONE`.

## Testing

### Static SurrealQL checks

The blocking offline check is `powershell/qa/gates/check-surrealql.ps1`. It
checks the pinned official SurrealDB CLI version, validates checked-in
`.surql` files with `surreal validate`, and enforces the formatter ratchet. The
validator does not connect to a database. Phoenix migration files can contain
Phoenix statement markers, so the gate keeps a narrow parser allowlist for
cases where the standalone parser sees a whole file while Phoenix sends
separate statements.

The official SurrealQL LSP can run `surreal lsp check` with a workspace and
emit schema diagnostics. LSP 0.6.4 tested against Phoenix's pinned SurrealDB
4.1.0 code emitted 5 parser errors and 99 warnings across the existing
migration corpus, including version-compatibility findings. Keep it advisory
until its parser and schema model match Phoenix's migration format and server
version.

The installed official SurrealKit 1.0.0-rc.3 component does not provide the
historical `surrealkit check` command. `surreal kit compile` rejects the old
`[analyze]` configuration and then encounters Phoenix's marker-separated
migration statements. SurrealKit's declarative test flow also applies its own
schema synchronization, so it cannot be added as a blocking test without
creating a second schema authority. The checked-in `surrealkit.toml` is a
research-only schema map. Do not run `sync`, `rollout`, or `test` against
Phoenix's migration corpus.

DB-backed tests require `PHOENIX_TEST_SURREAL_ENDPOINT` and fail hard when
unset; they are driven by `powershell/tests/Run-IsolatedDbTests.ps1`, which
starts a second SurrealDB on `127.0.0.1:18000` with scratch data and removes
age-bounded `test_*` databases. `phoenix-storage-surrealdb` declares 63 test
targets; many additional test files under `tests/` are not registered and
never run.

Official tool references: [SurrealDB CLI `validate`](https://surrealdb.com/docs/reference/cli/surrealdb-cli/commands/validate),
[SurrealQL editor and LSP support](https://surrealdb.com/docs/integrate/integrations/editors),
[SurrealKit schema tests](https://surrealdb.com/docs/manage/schema-migration/testing),
and [SurrealKit sync behavior](https://surrealdb.com/docs/manage/schema-migration/sync).

## Current limitations and doc-vs-code mismatches

- Runtime error strings still mention an "embedded datastore".
- Multiple independent connection factories exist across crates.
- 140 `unavailable()` compat operations remain in the facade.

## Related documentation

- [`MEMORY_SYSTEM.md`](MEMORY_SYSTEM.md)
- [`CORE_ENGINE.md`](CORE_ENGINE.md)
- [`../ARCHITECTURE.md`](../ARCHITECTURE.md) (model configuration authority)
