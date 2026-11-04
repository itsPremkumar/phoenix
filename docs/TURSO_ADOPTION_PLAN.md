# Phoenix Turso adoption plan

**Status:** proposed. This document is a plan, not a decision. The decision is deferred to
`docs/adr/ADR-011-turso-evaluation.md`, which stays *proposed* until the Phase 1 gate is
measured. Nothing in this plan is implemented.

**Date:** 2026-10-22
**Scope:** `crates/phoenix-storage`, `crates/compat/learning/phoenix-skill-evolution`, `crates/kernel/phoenix-config`,
the `[database]` configuration section, and `crates/phoenix-storage/tests/`.

**Supersedes:** nothing. **Amends:** `docs/adr/ADR-003-sqlite-only-store.md` only if the
Phase 1 gate passes.

**Evidence:** `docs/TURSO_FEASIBILITY_REPORT.md`. Turso 0.8.3 was installed and run against
real Phoenix databases. The findings there changed this plan in four ways, marked
**[EVIDENCE]** below.

---

## Executive decision

Turso Database is a from-scratch rewrite of SQLite in Rust (MIT). It keeps the SQLite file
format and the SQLite SQL dialect, and adds an MVCC writer, native asynchronous I/O, a native
vector type, encryption at rest and a Tantivy-based full-text search. Its own README tracks
SQLite 3.50.4 and the compatibility matrix is published as `COMPAT.md`.

**The decision this plan serves is not "adopt Turso". It is "find out whether Turso is worth
adopting, cheaply, before Phoenix pays for it".** Phase 0 and Phase 1 cost about five days
and change no production code. The expensive phases only start if a measured gate says so.

There is one hard rule that shapes every phase below, and it is stated first because it
eliminates the most tempting and most dangerous plan.

---

## Rule 0 — One file, one engine. Never split.

Phoenix keeps its entire durable state in a single `phoenix.db`. That file holds roughly
seventy tables, and Phoenix's correctness depends on transactions that span several of them:

| Invariant | Where | What a split would break |
|---|---|---|
| A run and its `run_events` append commit together | `crates/phoenix-storage/src/store.rs:1683` | Run state and its replay log would diverge |
| A task claim, its lease and its `task_events` commit together | `crates/phoenix-storage/src/store.rs:1712` | Two workers could claim the same task |
| A message write and its full-text index update commit together | the three triggers in `migrations/0044_session_search.sql` | Search would miss or double-count messages |
| A provider call, its usage record and its run aggregate commit together | the usage path in `store.rs` | Budget accounting would drift |

Turso and SQLite read and write the same file format, but Turso does not support mixing the
two engines against one file. A "migrate table by table into a second file" plan is therefore
unsafe by construction: it breaks exactly the invariants above.

**Consequence:** this is an all-or-nothing cutover of one file. It is not incremental, and it
is not sliced. The only safe way to learn something before paying for it is to run the
experiment against a **separate, disposable file** in an isolated crate — which is Phase 1.

### Rule 0b — one engine *per file*, and derived indexes may cross files

**[EVIDENCE]** The rule above is stated slightly too strictly, and the precise version
matters because it decides whether Phoenix has to give up FTS5.

The rule that is actually required is:

> **One engine per file. One owner per file. No authoritative data split across files.**

The full-text index is **not authoritative data**. It is derived from `messages`, and
`crates/phoenix-storage/src/search.rs` already rebuilds it rather than patching it. So the
index may live in its own file, written by its own engine, with a reconciliation pass to
repair a missed write. Only the index becomes eventually consistent; the message and its
authoritative state never do.

That gives a legitimate third option, which the earlier draft of this plan did not have:

| Option | Core | Search index | Cost |
|---|---|---|---|
| **A** | Turso | Turso FTS, same file | One file, simplest |
| **B** | Turso | SQLite FTS5, separate file | Two files; the index is eventually consistent; needs a reconciliation pass |
| **C** | Mixed across tables | Mixed | ❌ **Unsafe.** Breaks run-and-event and claim-and-lease atomicity |

Option B is the fallback if Turso's tokenizer cannot reproduce the CJK path — which is a
live risk, because the per-column tokenizer syntax does not parse in 0.8.3. **Options A and
B are identical through Phase 3.** They diverge only at Phase 2 step 35, when `search.rs` is
ported, so the decision is deferred to roughly week four, by which point the behaviour of
Turso's FTS on a real `messages` table will have been measured rather than guessed.

---

## What Phoenix uses today

Established by reading the workspace, not by assumption.

| Fact | Evidence |
|---|---|
| The engine is `rusqlite 0.32` with the `bundled` feature, so the SQLite C amalgamation is compiled in | `Cargo.toml:120` |
| Only two crates touch it: `phoenix-storage` (37 files) and `phoenix-skill-evolution` (2 files) | 222 `rusqlite::` references across 39 files |
| Nothing outside `phoenix-storage` and `phoenix-skill-evolution` touches `rusqlite` | verified by grep over `crates/*/src` |
| `phoenix-storage` exposes 644 public functions across 39 modules, and declares **zero** `pub trait` | verified by grep |
| The whole storage layer is a single blocking pool: 4 connections, round-robin, `WAL`, `busy_timeout = 5000`, `foreign_keys = ON` | `crates/phoenix-storage/src/store.rs:257` |
| Every public function funnels through one choke point, `Pool::with_conn` | `crates/phoenix-storage/src/store.rs:257` |
| Because `rusqlite` is blocking and the runtime is Tokio, every call is wrapped in `tokio::task::spawn_blocking` — 87 sites in `store.rs` alone | verified by grep |
| Every write opens an immediate transaction | `transaction_with_behavior(TransactionBehavior::Immediate)`, ~30 sites |
| Migrations are embedded SQL files applied in order and recorded by **name**, not position, in `schema_migrations` | `crates/phoenix-storage/src/store.rs:30` and the `migrate_to_version` body |
| Full-text search is FTS5 and it is load-bearing | `migrations/0044_session_search.sql`: an FTS5 virtual table with the `unicode61` tokenizer, three triggers, a source view that excludes tool rows, `bm25()` ranking in `crates/phoenix-storage/src/search.rs:221`, and a trigram/`LIKE` fallback for CJK |
| The session index is **derived and rebuildable**, by the project's own rule | `crates/phoenix-storage/src/search.rs:483` (`rebuild_session_index`) and the module doc: *"The index is rebuilt, never patched."* |
| Vector search is already engine-neutral: embeddings are stored as little-endian `f32` BLOBs and cosine similarity is computed in Rust | `crates/phoenix-storage/src/memory_records.rs:161` and `:170` |
| Backups are a `VACUUM INTO` snapshot with a checksummed manifest beside it | `crates/phoenix-storage/src/backup.rs:71` |
| `PRAGMA foreign_key_check` is used in exactly one place, and that place is a test | `crates/phoenix-storage/src/store.rs:6493` |
| The only PRAGMAs the code sets are `journal_mode`, `busy_timeout` and `foreign_keys` — all three are supported by Turso | `store.rs:261` and `store.rs:364` |
| The database is small: `phoenix.db` is 1.62 MB | measured |
| The existing decision is "SQLite is the only durable store" | `docs/adr/ADR-003-sqlite-only-store.md`, and `docs/STORAGE_ARCHITECTURE_PLAN.md` |
| The storage contract layer is already specified but not built | `docs/STORAGE_ARCHITECTURE_PLAN.md` names `WorkflowStore` and `MemoryStore` traits; neither exists in code |

**The most important line in that table is the second-to-last.** The project already planned
for a storage seam and has not built it. Building it is a prerequisite for *any* engine
decision, including the decision to stay on SQLite.

---

## What Turso actually offers, and what it does not

Read from the published compatibility matrix (`COMPAT.md` in the Turso repository) and the
release notes, not from the marketing page.

| Capability | Turso status | Consequence for Phoenix |
|---|---|---|
| SQLite file format | ✅ fully supported | `phoenix.db` is readable and writable by either engine |
| SQL dialect | 🚧 partial, tracking SQLite 3.50.4 | dialect drift is possible; the contract suite exists to find it |
| MVCC concurrent writes (`BEGIN CONCURRENT`) | ✅ | The main reason to consider Turso |
| Write throughput @64 connections | ✅ ~9,500 TPS vs SQLite's ~1,370 | Relevant to swarms and subagents |
| Transaction p99.9 latency @32 connections | ✅ ~2.4 ms vs SQLite's ~1.2 s | Relevant to the same |
| Native asynchronous I/O | ✅ | Removes the `spawn_blocking` tax |
| Pure Rust, no C compiler | ✅ | Removes the `cc`/MSVC build dependency of `rusqlite` `bundled` |
| FTS3 / FTS4 / **FTS5** | ❌ **not supported** | The one hard blocker; see Phase 4 |
| Full-text search | ⚠️ experimental, Tantivy-based: `CREATE INDEX ... USING fts`, `fts_match()`, `fts_score()`, `fts_highlight()` | A different API, and no `snippet()` |
| Native vector type | ✅ `vector`, `vector_distance_cos`, `vector_distance_l2` | Exact search only |
| Vector ANN / HNSW index | ⚠️ **on the roadmap, not shipped** | No second win available today |
| `PRAGMA foreign_key_check` | ❌ not supported | Test-only usage; replace with `PRAGMA integrity_check` or a Rust-side check |
| `PRAGMA optimize`, `mmap_size`, `secure_delete`, `threads`, `recursive_triggers`, `trusted_schema` | ❌ not supported | **Not used by Phoenix.** PRAGMA compatibility is a non-issue |
| `VACUUM INTO` | ✅ (since v0.6) | `phoenix backup` keeps working |
| Plain `VACUUM` | 🚧 experimental | Not used |
| `ON CONFLICT` upsert, `RETURNING` | ✅ | Fine |
| Window functions, `WITH RECURSIVE` | ✅ complete in v0.8 | Fine |
| JSON functions | ✅ | Fine |
| `CREATE TRIGGER` | ✅ | Fine |
| Savepoint while a write statement is active | ⚠️ returns `SQLITE_BUSY` | Audit for `SAVEPOINT` usage |
| A second write statement on one connection | ⚠️ returns `SQLITE_BUSY` where SQLite allows it | Covered by contract test 8 |
| Invalid UTF-8 in a TEXT value | 🔴 **replaced with U+FFFD** | Silent data mutation. Model and tool output is exactly where this bites |
| Text values must be valid UTF-8 | 🔴 SQLite allows arbitrary bytes | The same risk, read side |
| Multi-process access to one file | ⚠️ experimental `.tshm` sidecar coordination | **Real risk**: `phoenix serve` and the `phoenix exec` worker can run at the same time |
| Release status | 🚧 pre-1.0 | Same file format, so always revertible; but keep independent backups, as Turso's own FAQ instructs |
| Encryption at rest | ✅ experimental (aegis256, aes256gcm) | Optional future benefit |
| Change data capture | ✅ experimental | Optional future benefit for the event journal |
| Postgres frontend | 🚧 experimental | Irrelevant to the current local-only target |

**Conclusion of the comparison:** Turso's real advantages for Phoenix are MVCC concurrency,
asynchronous I/O and the removal of the C build dependency. Its real disadvantages are FTS5,
UTF-8 strictness, pre-1.0 status and experimental multi-process coordination. Only the first
two are hard problems, and only FTS5 needs a design answer.

---

## Phase 0 — Safety net

**Duration:** ~3 days. **Touches production code:** no. **Reversible:** trivially (pure
addition).

Phase 0 exists so that every later phase has something to measure against. The workspace
already has 163 tests in `phoenix-storage` and two integration suites, but they are not
engine-parametric: they exercise SQLite directly and cannot detect a Turso divergence.

### 0.1 New files

```
crates/phoenix-storage/tests/contract.rs        # engine-agnostic contract suite
crates/phoenix-storage/tests/fixtures/          # golden .db snapshots
```

### 0.2 The twelve contract behaviours

The contract suite must exercise, at minimum, every behaviour where Turso's compatibility
matrix marks a difference, a partial or a caveat that could touch Phoenix.

| # | Behaviour | Why it is on the list |
|---|---|---|
| 1 | `INSERT ... ON CONFLICT DO UPDATE`, including `excluded.` references | Used across `kv`, bots, skills, permissions |
| 2 | `RETURNING` clause | Used in the goals and tasks paths |
| 3 | `datetime('now')` | Used by roughly twenty migrations and many defaults |
| 4 | `PRAGMA foreign_keys = ON` is actually enforced | Turso supports the pragma; the *enforcement* must be tested |
| 5 | `json_extract`, `json_each` and friends | Used by contracts and identity |
| 6 | `AUTOINCREMENT` and `last_insert_rowid()` | Run and message identifiers |
| 7 | `BEGIN IMMEDIATE` reserves the writer | ~30 write sites depend on it |
| 8 | A transaction rolls back on error | ~30 write sites depend on it |
| 9 | `CREATE TRIGGER` for `AFTER INSERT` / `UPDATE` / `DELETE` | The FTS triggers |
| 10 | `sqlite_master` introspection | `table_exists` and `trigger_exists` in `search.rs:612` and `:622` |
| 11 | `VACUUM INTO` produces a consistent copy of a live WAL database | `crates/phoenix-storage/src/backup.rs:71` |
| 12 | Foreign-key violation detection | Turso lacks `PRAGMA foreign_key_check`; substitute `PRAGMA integrity_check` (✅ supported) or a Rust-side check |

Each test must be written so that it can be run against **either** engine without
modification. That is the whole point of the file.

### 0.3 The UTF-8 scanner

Turso replaces invalid UTF-8 in a TEXT value with U+FFFD. Phoenix stores raw model output
and raw tool output in TEXT columns. A byte that is not valid UTF-8 would be silently
rewritten at cutover.

Add a check that reads every TEXT column as bytes and validates it, and expose it as:

```
phoenix doctor --check-utf8
```

It must report the table, the column and the row identifier for every offending value, and
the cutover must refuse to proceed while any are found.

### 0.4 The golden fixture

Commit a small `phoenix.db` snapshot plus a test that migrates it and asserts the row count
of every table afterwards. This is the oracle that answers "did the cutover lose data".

### Gate 0

- `contract.rs` passes on SQLite
- the golden fixture test passes
- `phoenix doctor --check-utf8` runs and reports clean on a healthy database
- CI is green

**This gate is mandatory before Phase 1.** Without it, Phase 1 has no baseline and Phase 4 has
no oracle.

---

## Phase 1 — The isolated spike

**Duration:** ~3–5 days. **Touches production code:** no. **Reversible:** trivially (the
crate is deleted).

Phase 1 answers exactly one question: *does Turso's MVCC actually fix Phoenix's write
contention, on Phoenix's workload?* Turso's published benchmarks use Turso's own harness.
That is evidence about a different system.

### 1.1 The crate

```
crates/phoenix-turso-spike/
```

- Depends on `turso = "=0.8.x"`, pinned exactly, plus `tokio` and `phoenix-core`.
- Opens a **copy** of `phoenix.db`. Never the live file.
- Runs the real workload shape: N concurrent workers, each performing claim task → write
  lease → renew lease → complete task → append `run_events` row → write a usage record.

### 1.2 The measurements

The same harness, run against both engines.

| Metric | SQLite (`rusqlite`) | Turso (MVCC) | Why it decides |
|---|---|---|---|
| p50 write latency @32 workers | | | Baseline |
| p99 write latency @32 workers | | | Tail behaviour |
| **p99.9 write latency @32 workers** | | | SQLite's tail is the entire problem |
| TPS @8 / 16 / 32 workers | | | Turso claims ~7× |
| `SQLITE_BUSY` and busy-timeout hits | | | SQLite's retry storms |
| `run_events` append throughput | | | The highest-volume table |
| Wall time for a 10,000-event replay | | | Realistic bulk load |

### 1.3 The contract suite runs here too

Run `contract.rs` against the Turso spike. It must pass all twelve behaviours, and any
failure produces the exact list of divergences that will have to be fixed later. Discovering
them here, on a disposable file, is the point.

### Gate 1 — go / no-go

**Go only if all three hold:**

1. Turso's p99.9 write latency is at least **3× better** at 32 workers.
2. Turso's throughput is at least **5× SQLite's** on the task-claim workload.
3. There is **zero** contract-test divergence.

**If any condition fails, stop.** Keep SQLite. Write the measurement up in ADR-011 and move
the trigger to a Turso milestone. The cost is five days, and the repository gains a
documented, evidence-backed reason rather than a second-hand blog post.

---

## Phase 1.5 — Schema remediation on SQLite (~1 week)

**[EVIDENCE]** This phase did not exist in the first draft of this plan. It exists because
Turso was measured against a real Phoenix database and **could not open it at all**:

```
Error: Internal error: Missing automatic index entry for primary key on table task_runs
```

The cause is that Phoenix has 15 `WITHOUT ROWID` tables, and Turso's support for them is
insert-only: a secondary `UNIQUE`, a secondary index, a foreign key, an update, a delete and
an upsert are all rejected. `task_runs` violates four of those at once. The two FTS5 virtual
tables and their four shadow tables are unusable too. **30 blockers across 21 tables** in
total.

**This phase is done on SQLite, merges on its own merits, and is not conditional on Gate 1.**
It is a prerequisite for *knowing* whether Turso is viable, and it is a normal migration that
changes no authoritative data.

### 1.5.1 Convert the fifteen `WITHOUT ROWID` tables to rowid tables

A standard SQLite table rebuild, per table:

```sql
BEGIN;
CREATE TABLE task_runs_new (
    task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
    run_id  TEXT NOT NULL UNIQUE REFERENCES runs(id) ON DELETE CASCADE,
    attempt INTEGER NOT NULL CHECK (attempt > 0),
    created_at TEXT NOT NULL,
    PRIMARY KEY (task_id, attempt)
);
INSERT INTO task_runs_new SELECT task_id, run_id, attempt, created_at FROM task_runs;
DROP TABLE task_runs;
ALTER TABLE task_runs_new RENAME TO task_runs;
COMMIT;
```

The tables to convert:

`task_deps`, `task_runs`, `task_routes`, `task_swarm_assignments`, `swarm_members`,
`bot_profile_revisions`, `thread_state`, `thread_agent_roster`, `group_members`,
`group_message_reactions`, `group_message_reads`, `group_presence`, `project_crew`,
`project_presence`, `skill_graph`.

**The cost that must be checked, not assumed:** a `WITHOUT ROWID` table has no `rowid`, so
its primary key *is* the clustering key. A rowid table will have a different physical order,
so any query that relied on the clustered order — or on the smaller footprint of a
`WITHOUT ROWID` table — may change plan or performance. The plan must be re-checked with
`EXPLAIN QUERY PLAN` on the tables that are queried the hardest, which are `task_deps` and
`task_runs` in the task-graph walk.

**The remediation is proven viable.** A `WITHOUT ROWID` table reconstructed as a regular
rowid table was run under Turso and confirmed working with a composite primary key, a
secondary `UNIQUE`, a secondary index, a foreign key with `ON DELETE CASCADE` firing, a bad
reference rejected, an `UPDATE`, a `DELETE` and an upsert.

### 1.5.2 Keep the FTS5 index on SQLite, but make the choice explicit

The FTS index is derived and rebuildable, so it does not need to move for the *core* to move.
Under the Rule 0b options, the decision is:

| If | Then |
|---|---|
| Turso's FTS reproduces Phoenix's search results on the real corpus | Option A — one file, Turso FTS, and the three FTS5 triggers are **deleted** because Turso's index self-maintains |
| Turso's FTS does not reproduce them | Option B — the index stays on SQLite in `phoenix_search.db`, with a reconciliation pass at startup |

Either way the three FTS5 triggers are the thing that has to be decided about, and Turso's
index maintaining itself across update and delete is a genuine simplification.

### 1.5.3 Measure the two FTS differences before committing

| Difference | Why it matters | How to settle it |
|---|---|---|
| Turso's FTS index stores the text; FTS5 stored only postings | `messages.parts` holds long model output, so the storage difference could be large | Build the index on a copy of a real database and compare file sizes |
| The per-column tokenizer syntax does not parse in 0.8.3 | Phoenix's CJK path uses an n-gram fallback | Test the global `WITH (tokenizer = '…')` form; if neither works, Option B is forced |

### Gate 1.5

- Every table converts, and the row count of every table is unchanged afterwards.
- The upgrade test (`crates/phoenix-storage/tests/migration_upgrade.rs`) passes against a
  database that predates the conversion.
- `cargo run -p phoenix-storage --example turso_compat -- <db>` reports **zero blockers**.
- The two FTS differences are measured and the Option A / B decision is recorded.

---

## Phase 2 — The engine seam

**Duration:** ~2–3 weeks. **Runs only if Gate 1 passes.**

This is the expensive phase, and it has to be done once, correctly.

### 2.1 The decision that must not be got wrong

Phoenix's storage layer is synchronous because `rusqlite` is synchronous. Turso's Rust API is
**asynchronous only**. If the new seam is synchronous, the Turso port has to change the
signature of all 644 public functions. If the seam is asynchronous from the start, **no
signature ever changes**: the SQLite implementation wraps `rusqlite` in `spawn_blocking`,
which the code already does in 400+ places, and the Turso implementation is natively async.

**Never introduce a synchronous seam.** This one decision is the difference between a
three-week refactor and a six-week one.

### 2.2 The new module

```
crates/phoenix-storage/src/engine/
├── mod.rs      # trait Engine, trait Tx, DbValue, DbRow
├── sqlite.rs   # SqliteEngine — rusqlite + spawn_blocking
└── turso.rs    # TursoEngine — native async, MVCC
```

```rust
// crates/phoenix-storage/src/engine/mod.rs

/// A database-agnostic value.
#[derive(Debug, Clone, PartialEq)]
pub enum DbValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl From<i64> for DbValue { /* ... */ }
impl From<f64> for DbValue { /* ... */ }
impl From<bool> for DbValue { /* ... */ }
impl From<String> for DbValue { /* ... */ }
impl From<&str> for DbValue { /* ... */ }
impl From<Vec<u8>> for DbValue { /* ... */ }
impl<T> From<Option<T>> for DbValue where T: Into<DbValue> { /* ... */ }

/// A database-agnostic row. The accessors replace `row.get::<_, T>(n)`.
pub struct DbRow { /* engine-neutral cell storage */ }

impl DbRow {
    pub fn get_i64(&self, index: usize) -> Result<i64>;
    pub fn get_opt_i64(&self, index: usize) -> Result<Option<i64>>;
    pub fn get_f64(&self, index: usize) -> Result<f64>;
    pub fn get_string(&self, index: usize) -> Result<String>;
    pub fn get_opt_string(&self, index: usize) -> Result<Option<String>>;
    pub fn get_blob(&self, index: usize) -> Result<Vec<u8>>;
    pub fn get_bool(&self, index: usize) -> Result<bool>;
}

/// The engine. Every method is asynchronous so that the port to an
/// asynchronous engine does not change a single caller.
#[async_trait]
pub trait Engine: Send + Sync + 'static {
    /// Run a statement that returns no rows.
    async fn execute(&self, sql: &str, params: &[DbValue]) -> Result<u64>;

    /// Run a query and materialise the rows.
    async fn query(&self, sql: &str, params: &[DbValue]) -> Result<Vec<DbRow>>;

    /// Begin an immediate, write-reserving transaction.
    async fn begin(&self) -> Result<Box<dyn Tx>>;

    /// Apply the embedded migrations and record them by name.
    async fn migrate(&self) -> Result<()>;

    /// The engine's identity, written to the `storage_engine` marker table.
    fn kind(&self) -> EngineKind;

    async fn health_check(&self) -> Result<()>;
}

#[async_trait]
pub trait Tx: Send {
    async fn execute(&self, sql: &str, params: &[DbValue]) -> Result<u64>;
    async fn query(&self, sql: &str, params: &[DbValue]) -> Result<Vec<DbRow>>;
    async fn commit(self: Box<Self>) -> Result<()>;
    async fn rollback(self: Box<Self>) -> Result<()>;
}
```

`Store` holds `Arc<dyn Engine>`. `Pool` becomes a thin, engine-agnostic wrapper.

### 2.3 Two behaviours SQLite provided implicitly become explicit code

**[EVIDENCE]** Two things that SQLite does for free have to be written by hand, and both are
worth having under SQLite too.

#### Lock-contention retry with backoff

Phoenix sets `busy_timeout = 5000` and relies on it: a writer that finds the lock held
**waits up to five seconds** and usually succeeds. Under Turso, the second writer **fails
immediately** — measured at 235 ms and 501 ms — with `Locking error: Failed locking file` or
`database is busy`. The lock itself is correct and no data is lost, but the retry behaviour
`busy_timeout` provided does not exist.

**The engine adapter owns the retry**, so no repository has to know:

```rust
// crates/phoenix-storage/src/engine/mod.rs

/// The lock-contention error an engine may raise.
pub fn is_lock_contention(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("locking error")
        || lower.contains("database is busy")
        || lower.contains("sqlite_busy")
}

/// Retry a write under lock contention, with exponential backoff.
///
/// SQLite's `busy_timeout` did this for us. Turso does not, so the adapter does it
/// instead, and the repositories above it never learn which engine they are talking to.
pub async fn with_lock_retry<F, Fut, T>(operation: F) -> Result<T>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    const MAX_ATTEMPTS: u32 = 8;
    const BASE_DELAY: std::time::Duration = std::time::Duration::from_millis(5);

    let mut delay = BASE_DELAY;
    for attempt in 1..=MAX_ATTEMPTS {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(error) if is_lock_contention(&error.to_string()) && attempt < MAX_ATTEMPTS => {
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(std::time::Duration::from_millis(500));
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("the loop returns on the final attempt")
}
```

The backoff ceiling of 500 ms with eight attempts gives a worst case of roughly 1.5 s, which
sits inside Phoenix's existing five-second budget. The `busy_timeout` pragma stays set for
the SQLite implementation, so the two engines behave the same way from the caller's point of
view.

#### A single writer per database file

`phoenix serve` and the `phoenix exec` worker can hold the same file at the same time.
Under SQLite that is safe — WAL plus `busy_timeout` handles it. Under Turso,
multi-process WAL coordination is **experimental**, and on Windows it is not available with
the default I/O backend at all:

```
Error: experimental multiprocess WAL is not supported by the active IO backend
```

The flag's own help says *"on Windows, use `--vfs experimental_win_iocp`"*. With that
combination a second writer still gets an immediate `database is busy` rather than a wait,
and `experimental_win_iocp` does not support an in-memory database.

**The fix is to stop relying on it.** A lock file makes a second process refuse to start
rather than race:

```text
phoenix.db          the database
phoenix.db.lock     the writer lock: pid + start time
```

The process that holds the lock is the only writer. A second process fails with a clear
message naming the holder's pid. This is correct under either engine, it removes the
experimental multi-process requirement entirely, and it converts a silent race into a clear
error.

### 2.4 The mechanical conversion

`Pool::with_conn` is the single choke point, and all 644 public functions pass through it.
That is the whole migration surface, and it is a good surface.

| Before | After |
|---|---|
| `pool.with_conn(\|c\| c.query_row(sql, params, \|r\| r.get(0)))` inside `spawn_blocking` | `engine.query(sql, &params).await?` |
| `conn.transaction_with_behavior(Immediate)` with a closure | `let tx = engine.begin().await?;` … `tx.commit().await?` |
| `params![a, b]` | `&[a.into(), b.into()]` |
| `row.get::<_, i64>(0)` | `row.get_i64(0)` |
| `row.get::<_, Option<String>>(3)` | `row.get_opt_string(3)` |

### 2.5 The order of conversion

Ordered by blast radius, smallest and least coupled first.

| Order | Module | Public functions | Note |
|---|---|---|---|
| 1 | `queue.rs` | 3 | Proves the pattern |
| 2 | `rsi.rs` | 4 | |
| 3 | `tool_permissions.rs` | 4 | |
| 4 | `board.rs` | 4 | |
| 5 | `audit.rs` | 7 | |
| 6 | `ownership.rs` | 7 | |
| 7 | `estop.rs` | 7 | |
| 8 | `capability.rs` | 7 | |
| 9 | `artifacts.rs` | 5 | |
| 10 | `backup.rs` | 4 | `VACUUM INTO` must keep working |
| 11 | `audit_recorder.rs` | 8 | |
| 12 | `engines.rs` | 8 | |
| 13 | `harness.rs` | 7 | |
| 14 | `contracts.rs` | 8 | |
| 15 | `scheduled.rs` | 10 | |
| 16 | `mods.rs` | 11 | |
| 17 | `operations.rs` | 12 | |
| 18 | `epistemic.rs` | 13 | |
| 19 | `effects.rs` | 13 | |
| 20 | `automations.rs` | 14 | |
| 21 | `goals.rs` | 14 | |
| 22 | `threads.rs` | 29 | |
| 23 | `workflow.rs` | 26 | |
| 24 | `skills.rs` | 25 | |
| 25 | `batches.rs` | 7 | |
| 26 | `identity.rs` | 21 | |
| 27 | `cognition.rs` (`cognitive.rs`) | 22 | |
| 28 | `cross_session.rs` | 15 | |
| 29 | `evolution.rs` | 19 | |
| 30 | `workforce_surface.rs` | 14 | |
| 31 | `workforce.rs` | 42 | Large |
| 32 | `groups.rs` | 45 | Large |
| 33 | `projects.rs` | 42 | Large |
| 34 | `memory_records.rs` | 46 | Large; owns the vector side |
| 35 | `search.rs` | 5 | **Last** — FTS5 is the one module whose shape changes |
| 36 | `store.rs` | 99 | The pool, the migrations, the backup, the foreign-key check |

### 2.6 The rule that makes this reviewable

**Never change behaviour while porting.** The SQL string is copied verbatim. Any behaviour
change is a separate, individually reviewed commit. A commit that changes both the SQL
semantics and the engine makes it impossible to tell which one caused a regression.

### Gate 2

- All 163 `phoenix-storage` tests pass on SQLite through the new seam.
- `contract.rs` passes on SQLite.
- `cargo test --workspace` is green.
- For each of the 39 modules, the SQL string is byte-identical to the previous version.
  This is verified by review, and should be automated in CI where practical.

---

## Phase 3 — Dual engine, runtime-selectable

**Duration:** ~1 week. **Runs only if Gate 2 passes.**

### 3.1 A configuration flag, not a compile-time feature

A rollback must be a configuration change, not a rebuild.

```toml
# crates/kernel/phoenix-config/src/lib.rs — extends DatabaseConfig (line 1812)

/// Which engine opens the database file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Sqlite,
    Turso,
}

impl Default for EngineKind {
    fn default() -> Self { Self::Sqlite }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseConfig {
    #[serde(default = "default_database_url")]
    pub url: String,
    /// Which engine opens the file. Defaults to "sqlite".
    #[serde(default)]
    pub engine: EngineKind,
    /// Use Turso's MVCC writer (BEGIN CONCURRENT) instead of BEGIN IMMEDIATE.
    #[serde(default)]
    pub mvcc: bool,
}
```

```toml
# phoenix.toml.example
[database]
url = "phoenix.db"
engine = "sqlite"   # "sqlite" | "turso"
mvcc = false
```

### 3.2 The engine marker

Turso's file is readable by SQLite, *except* for the full-text index: a Turso FTS index is
not an FTS5 virtual table, and SQLite would see it as a broken one. So the engine that wrote
the file has to be recorded in the file.

```sql
-- migrations/0053_engine_marker.sql
CREATE TABLE IF NOT EXISTS storage_engine (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    engine      TEXT NOT NULL,
    schema      INTEGER NOT NULL,
    switched_at TEXT NOT NULL DEFAULT (datetime('now'))
);
```

On open:

| Marker says | Config says | Action |
|---|---|---|
| `sqlite` | `turso` | Allowed. Turso reads SQLite files natively; the FTS index is rebuilt |
| `turso` | `sqlite` | **Refuse**, with a message naming `phoenix restore` |
| no marker | either | Treat as `sqlite` |

This removes the worst failure mode: silently opening a Turso-written file with SQLite and
ending up with a corrupt search index.

### 3.3 The remaining Phase 3 work

- `TursoEngine`: `Builder::new_local(path).build().await?`, MVCC transactions,
  `BEGIN CONCURRENT` when `mvcc` is set.
- `phoenix doctor` reports the active engine, whether MVCC is on, which full-text flavour the
  file uses, and runs the UTF-8 scan.
- `crates/compat/learning/phoenix-skill-evolution/src/registry.rs` opens its **own** database file through its
  own `rusqlite` connection. It is isolated and can stay on `rusqlite` through the
  transition. Port it later, as its own change.

### Gate 3

- `contract.rs` is green on **both** engines.
- All 163 `phoenix-storage` tests are green on both engines.
- `phoenix doctor` correctly refuses a mismatched engine and marker pair.
- A full backup → restore → verify → restore drill passes on both engines.

---

## Phase 4 — The cutover

**Duration:** ~3–5 days. **Runs only if Gate 3 passes.**

Because the file format is shared, the cutover is not a data migration. It is a controlled
change of which engine opens the file, plus one index rebuild.

| Step | Action | Rollback |
|---|---|---|
| 1 | `phoenix backup phoenix-pre-turso.db` — already a `VACUUM INTO` snapshot with a checksummed manifest | The artifact exists |
| 2 | Stop the server **and** the CLI worker. Both processes hold the file | — |
| 3 | **Pre-flight:** UTF-8 validity, `PRAGMA integrity_check`, per-table row counts against the golden fixture | Abort |
| 4 | Set `[database] engine = "turso"`, `mvcc = true` | Revert the configuration |
| 5 | On first open, drop the FTS5 virtual table and its three triggers, and build a Turso FTS index from `messages` | See step 8 |
| 6 | Re-run the search contract: the same query set must produce the same ranked result set | |
| 7 | Smoke test: a chat turn, a task claim through to completion, `phoenix memory recall`, `phoenix sessions search`, `phoenix backup` | |
| 8 | Record the FTS rebuild in the rollback notes | |

### 4.1 The FTS5 to Turso FTS swap

This is the one real content change in the whole plan, and it is the one that decides
whether the cutover is reversible.

`crates/phoenix-storage/src/search.rs` already knows how to rebuild the index correctly, and
states the rule in its own module documentation: *"The index is rebuilt, never patched."*
`rebuild_session_index` at `search.rs:483` drops the triggers, deletes the rows, backfills
from the source view, and recreates the triggers.

So the swap is symmetric, and both directions are rebuildable from `messages`:

| Direction | Action |
|---|---|
| SQLite → Turso | `DROP TRIGGER messages_fts_ai`, `messages_fts_ad`, `messages_fts_au`; `DROP TABLE messages_fts`; create the Turso FTS index over the same columns; backfill from `messages`; recreate the triggers in Turso syntax |
| Turso → SQLite (rollback) | Drop the Turso FTS index; recreate the FTS5 virtual table exactly as `migrations/0044_session_search.sql` defines it; backfill from `messages`; recreate the three FTS5 triggers |

**Because `messages` is the source of truth and the index is derived, no user data is at
risk.** Only the index changes, and it can be rebuilt in either direction. This is the
property that makes the cutover reversible rather than a one-way door.

Two details must be preserved in the Turso FTS index: the tokenizer behaviour of
`unicode61 remove_diacritics 2`, and the exclusion of tool rows from the source view.

### 4.2 The CJK fallback

`search.rs` falls back to a trigram pass and then to a `LIKE` scan for CJK text, and reports
which path produced the result. The Turso FTS index must reproduce that behaviour, or the
fallback has to be re-implemented on top of Turso's FTS. This is a Phase 1 contract-suite
item, not a cutover surprise.

---

## Phase 5 — Steady state

- Track Turso upstream. The triggers worth watching for are: the **1.0 release**, the **HNSW
  vector index**, and a **stable** Tantivy full-text search.
- When the HNSW vector index ships, re-evaluate the semantic half of
  `crates/plugins/memory/phoenix-memory`. The current implementation computes cosine similarity in Rust over
  stored BLOBs (`memory_records.rs:170`); an approximate index would be an independent win.
- Add Turso to `THIRD_PARTY_NOTICES.md`. Turso is MIT, the same licence as SQLite, so
  licensing is not an obstacle.

---

## Risk register

Severity is `BLOCKER`, `HIGH`, `MEDIUM` or `LOW`. Rows marked **[EVIDENCE]** were observed
against Turso 0.8.3 and a real Phoenix database, not inferred.

| # | Risk | Severity | Mitigation |
|---|---|---|---|
| R1 | **[EVIDENCE]** Turso cannot open a Phoenix database: 30 blockers across 21 tables (15 `WITHOUT ROWID`, 2 FTS5 virtual tables, 4 FTS5 shadow tables) | BLOCKER | Phase 1.5 converts the 15 tables to rowid tables and rebuilds the FTS index. **The remediation is proven viable** |
| R2 | **[EVIDENCE]** Turso does not honour `busy_timeout`; lock contention fails immediately (235 ms) instead of waiting 5 s | HIGH | The engine adapter owns a retry-with-backoff (Phase 2.3). Without it the scheduler sees hard errors where it used to see a successful wait |
| R3 | **[EVIDENCE]** Multi-process access is experimental and unavailable on Windows with the default I/O backend | HIGH | A single-writer lock file (Phase 2.3). Correct under either engine, and it removes the experimental requirement entirely |
| R4 | **[EVIDENCE]** Invalid UTF-8 is silently rewritten to U+FFFD | BLOCKER | `phoenix doctor --check-utf8` before the cutover; refuse to start if any invalid TEXT is found |
| R5 | **[EVIDENCE]** The per-column tokenizer syntax is a syntax error in 0.8.3, so the CJK n-gram path may be unavailable | MEDIUM | Measured in Phase 1.5.3. If it cannot be reproduced, Option B keeps the index on SQLite in a sidecar file |
| R6 | **[EVIDENCE]** Turso's FTS index stores the text; FTS5 stored only postings | MEDIUM | Measured in Phase 1.5.3 on a real `messages` table |
| R7 | **[EVIDENCE]** `PRAGMA foreign_key_check` silently returns nothing rather than erroring | MEDIUM | Test-only usage at `store.rs:6493`, but it would pass while checking nothing. Substitute `PRAGMA integrity_check` or a Rust-side check |
| R8 | A second write statement on one connection returns `SQLITE_BUSY` | MEDIUM | Contract test 8; audit for any `INSERT ... RETURNING` left open |
| R9 | A savepoint while a write statement is active returns `SQLITE_BUSY` | LOW | Grep for `SAVEPOINT`; likely unused |
| R10 | Turso is pre-1.0 | MEDIUM | The same file format means the revert is always available. Keep independent backups, as Turso's own FAQ requires |
| R11 | A regression across 644 functions during the port | HIGH | The Phase 0 contract suite, the verbatim-SQL rule, and one module per review |
| R12 | `phoenix-skill-evolution` still on `rusqlite` while storage is Turso | LOW | A separate database file, so no conflict. Port later, on its own |
| R13 | The FTS index shape diverges and search results change silently | MEDIUM | The Phase 4 contract: the same query set must produce the same ranked result set |
| R14 | **[EVIDENCE]** The `v0.8.3` release's aggregate `sha256.sum` is stale for the Windows x86-64 asset | LOW | Verify against the per-asset sidecar. Report upstream. It does not affect the decision |
| R15 | Converting a `WITHOUT ROWID` table changes its physical order, so a query plan or a hot path may regress | MEDIUM | `EXPLAIN QUERY PLAN` before and after, on `task_deps` and `task_runs` in particular |

---

## What this plan deliberately does not do

| Not done | Why |
|---|---|
| Migrating tables one at a time into a second file | Breaks run+event, claim+lease and message+FTS atomicity |
| Introducing a synchronous `Engine` trait | Doubles the work; the Turso port would have to change 644 signatures |
| Changing SQL semantics during the port | A commit that changes both the SQL and the engine makes regressions untraceable |
| Making Turso the default in the same change that adds it | One bad day becomes a broken installation |
| Porting `phoenix-skill-evolution` in the same phase | Unrelated risk, a separate database, no benefit to bundling it |
| Trusting Turso's published benchmarks | They measure Turso's harness. Measure Phoenix's workload instead |
| Treating ADR-003 as superseded before the measurement exists | ADR-003 stands until ADR-011 is accepted on evidence |

---

## Effort summary

| Phase | Duration | Risk | Reversible | Conditional on Gate 1 |
|---|---|---|---|---|
| 0 — Contract suite, UTF-8 scanner, golden fixture | ~3 days | 🟢 None | Yes — pure addition | No |
| 1 — Isolated spike and benchmark | ~3–5 days | 🟢 None | Yes — the crate is deleted | No |
| 1.5 — Schema remediation on SQLite | ~1 week | 🟡 Low | Yes — a normal migration | No — it stands on its own merits |
| 2 — Asynchronous `Engine` seam | ~2–3 weeks | 🟡 Medium | Yes — SQLite-only implementation | Yes |
| 3 — Dual engine and the marker | ~1 week | 🟡 Medium | Yes — a configuration flag | Yes |
| 4 — Cutover | ~3–5 days | 🟠 Managed | Yes — backup, restore, index rebuild | Yes |
| 5 — Steady state | ongoing | 🟢 | — | — |

**About five to six weeks in total, with a decision available on day five and a full safety
net by day three.** Phase 1.5 is worth doing regardless: it is a normal migration, it
removes the largest blocker, and it merges on its own merits.

---

## Related documents

- `docs/TURSO_FEASIBILITY_REPORT.md` — the measured evidence: the install, the checksums,
  and every finding in this plan marked **[EVIDENCE]**
- `docs/adr/ADR-003-sqlite-only-store.md` — the decision this plan does not yet change
- `docs/adr/ADR-004-entity-data-in-sqlite.md` — one persistence implementation per entity
- `docs/adr/ADR-011-turso-evaluation.md` — the proposed decision and its gate
- `docs/STORAGE_ARCHITECTURE_PLAN.md` — the storage inventory, and the `WorkflowStore` and
  `MemoryStore` traits that Phase 2 finally implements
- `crates/phoenix-storage/src/search.rs` — the FTS5 index, its rebuild rule, and the CJK
  fallback
- `crates/phoenix-storage/src/store.rs` — the pool, the migration runner, the transaction
  discipline
- `crates/phoenix-storage/examples/turso_compat.rs` — the schema audit tool
- `crates/phoenix-storage/examples/turso_probe.rs` — the remediation probe
- `crates/phoenix-turso-bench/` — the concurrency benchmark
