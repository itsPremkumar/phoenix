# ADR-011: Turso is evaluated behind a gate, not adopted

- Status: proposed
- Date: 2026-10-22
- Scope: `crates/phoenix-storage`, `crates/compat/learning/phoenix-skill-evolution`, the `[database]`
  configuration section, and `crates/phoenix-storage/tests/`

**Evidence:** `docs/TURSO_FEASIBILITY_REPORT.md` — Turso 0.8.3 was installed and run against
real Phoenix databases, and the findings below are observed rather than inferred.

## Context

Turso Database is a from-scratch rewrite of SQLite in Rust. It keeps the SQLite file format
and the SQLite SQL dialect, and adds an MVCC writer, native asynchronous I/O, a native vector
type, encryption at rest and a Tantivy-based full-text search. It is MIT licensed, it is
pre-1.0, and its own documentation publishes a compatibility matrix that marks several
features as partial, experimental or absent.

Three of Turso's advantages match something Phoenix is currently paying for.

1. **Concurrent writes.** SQLite has one writer. Phoenix opens an immediate transaction for
   every write, across roughly thirty sites, and runs a task scheduler that polls for claims
   while bots and subagents execute. Turso's MVCC writer measures roughly 9,500 transactions
   per second at 64 connections against SQLite's 1,370, and a p99.9 transaction latency of
   2.4 ms against SQLite's 1.2 s. That is the difference between a worker loop that stalls
   and one that does not.
2. **Asynchronous I/O.** The storage layer is synchronous because `rusqlite` is synchronous,
   so every call in a Tokio context is wrapped in `spawn_blocking` — 87 sites in `store.rs`
   alone. Turso's Rust API is asynchronous natively.
3. **No C compiler.** `rusqlite` is used with the `bundled` feature, so the SQLite
   amalgamation is compiled in. Turso is pure Rust.

Three of Turso's disadvantages match something Phoenix depends on.

1. **FTS5 does not exist in Turso.** Session search is built on an FTS5 virtual table with
   the `unicode61` tokenizer, three triggers, a source view that excludes tool rows, `bm25()`
   ranking, and a trigram and `LIKE` fallback for CJK. Turso replaces FTS with an
   experimental Tantivy-based index on a different API, and has no `snippet()`.
2. **Turso requires valid UTF-8.** SQLite text is a byte string; Turso text is a Rust
   `String`, and a conversion that produces invalid UTF-8 yields the replacement character
   instead of the original bytes. Phoenix stores raw model output and raw tool output in text
   columns, which is exactly where that bites.
3. **Turso is pre-1.0**, and its multi-process coordination of one file is experimental.

Turso's own compatibility matrix also states that the two engines must not be mixed against
one file. Phoenix's correctness depends on transactions that span several tables: a run and
its event append, a task claim and its lease and its event, a message and its index update,
a provider call and its usage record. Splitting the database across two engines would break
those invariants, so a table-by-table migration is not an option.

### What the feasibility report added

Turso 0.8.3 was installed and run against Phoenix's own databases. Four findings changed
the shape of this decision.

**1. Turso cannot open a Phoenix database at all.** It fails with
`Internal error: Missing automatic index entry for primary key on table task_runs`. The
cause is that Phoenix has 15 `WITHOUT ROWID` tables, and Turso's `WITHOUT ROWID` support is
insert-only and rejects a secondary `UNIQUE`, a secondary index, a foreign key, an update, a
delete and an upsert. Phoenix's `task_runs` violates four of those at once. Two FTS5 virtual
tables and their four shadow tables are unusable as well: 30 blockers across 21 tables in
total.

**The remediation is proven viable.** A `WITHOUT ROWID` table reconstructed as a regular
rowid table works completely under Turso — composite primary key, secondary `UNIQUE`,
secondary index, `FOREIGN KEY` with `ON DELETE CASCADE`, a rejected bad reference, `UPDATE`,
`DELETE` and upsert were all confirmed. The change is a normal SQLite table rebuild.

**2. Turso's full-text search is a viable replacement for FTS5, with two caveats.** It
auto-populates on insert and **self-maintains across update and delete**, so Phoenix's three
FTS5 triggers can be deleted rather than ported. `fts_match`, `fts_score` and `fts_highlight`
cover filtering, ranking and highlighting, but there is no `bm25()`, no `UNINDEXED` column,
no external-content table, and the documented per-column tokenizer syntax is a syntax error
in 0.8.3 — which puts Phoenix's CJK n-gram path at risk.

**3. Turso does not honour `busy_timeout`.** A second writer fails **immediately** with
`Locking error` or `database is busy` instead of waiting. Phoenix relies on the five-second
timeout to let a contended write succeed. A Turso port must implement retry-with-backoff
itself. This is new, required work.

**4. Multi-process access is experimental, and unavailable on Windows by default.** Phoenix's
`phoenix serve` and the `phoenix exec` worker can hold the same file at once.

The two options were therefore: adopt Turso now, or do nothing. Neither is good. Adopting
now means a multi-week rewrite of 644 public functions across 39 modules, on the strength of
another project's benchmark, with a full-text search layer to redesign, a schema to
remediate, a lock-retry policy to write, and no measurement of Phoenix's own workload. Doing
nothing means accepting a known ceiling on concurrent writes on the exact axis Phoenix is
built to stress.

`docs/TURSO_ADOPTION_PLAN.md` describes the third option.

## Decision

**Turso is not adopted now, and not rejected. It is gated.**

### 1. The evaluation is cheap, and it comes first

A contract suite that can run against either engine is written **on SQLite**, before anything
else. It covers the twelve behaviours where the compatibility matrix marks a difference that
could touch Phoenix, and a UTF-8 scanner is added to `phoenix doctor`. Both are valuable
whether or not Turso is ever adopted, so they are not speculative work.

A disposable crate then benchmarks Turso against SQLite on Phoenix's real workload — workers
claiming tasks, renewing leases, completing them, appending run events and writing usage
records — at 1, 4, 8 and 32 workers. It touches no production code and reads only a copy of
the database.

Two tools came out of that work and stay in the repository:
`crates/phoenix-storage/examples/turso_compat.rs` audits any database file for constructs
Turso cannot use, and `crates/phoenix-storage/examples/turso_probe.rs` builds a
Turso-readable variant of a Phoenix database so the remediation question can be answered
with evidence.

### 2. The gate is numeric, and it is a stop, not a nudge

Turso is adopted only if all three hold:

1. p99.9 write latency at 32 workers is at least **3× better** than SQLite.
2. Throughput on the task-claim workload is at least **5× SQLite's**.
3. There is **zero** divergence in the contract suite.

If any condition fails, the answer is SQLite, the measurement is written up here, and the
trigger moves to a Turso milestone: the 1.0 release, the HNSW vector index, or a stable
full-text search.

### 3. The schema is remediated deliberately, not during a cutover

The fifteen `WITHOUT ROWID` tables are converted to regular rowid tables **in a migration,
under SQLite, before any engine decision is acted on.** The conversion is a normal SQLite
table rebuild: create the new table, copy the rows, drop the old one, rename. It changes no
authoritative data, it is reversible, and it is a normal migration that would be worth making
regardless of the engine.

The same migration rebuilds the two FTS5 indexes as Turso FTS indexes, and drops the three
FTS5 triggers, because Turso's index maintains itself. **The search index is derived, so
rebuilding it is not a data migration.**

This work is done on SQLite first and merges on its own merits. It is not a Turso
prerequisite; it is a prerequisite for *knowing* whether Turso is viable, and it removes the
largest blocker from the critical path.

### 4. The lock-retry policy and the single-writer rule are explicit

Two behaviours that SQLite provided implicitly become explicit code.

- **Lock-contention retry with backoff.** Turso fails immediately where SQLite waited for
  `busy_timeout`. The engine adapter owns the retry, so no repository has to know.
- **A single writer per database file.** A lock file makes a second process refuse to start
  rather than race. This is correct under either engine, and it removes the experimental
  multi-process requirement entirely.

### 5. If the gate passes, the seam is asynchronous from the first line

`phoenix-storage` gains an `Engine` trait whose every method is asynchronous. The SQLite
implementation wraps `rusqlite` in `spawn_blocking`, which the code already does. The Turso
implementation is natively asynchronous.

A synchronous seam is explicitly rejected. Turso's Rust API is asynchronous only, so a
synchronous trait would force a signature change across all 644 public functions at the port,
whereas an asynchronous one requires none.

This also implements the `WorkflowStore` and `MemoryStore` traits that
`docs/STORAGE_ARCHITECTURE_PLAN.md` already specifies and that no code implements yet. The
seam is required by the storage plan regardless of the engine.

### 6. The engine is chosen by configuration, and the file records its engine

`[database] engine = "sqlite" | "turso"`, defaulting to `sqlite`. A rollback is a
configuration change, not a rebuild. A `storage_engine` marker table records which engine
wrote the file, and an engine that does not match the marker refuses to open it, so a
Turso-written file is never opened by SQLite with a full-text index it cannot read.

### 7. The full-text index is the one derived artifact, and it is rebuildable

The FTS index is derived from `messages` and the project already rebuilds it rather than
patching it. The cutover drops the FTS5 table and builds a Turso FTS index from `messages`;
the rollback does the reverse. No user data is at risk in either direction, which is what
makes the cutover reversible rather than a one-way door.

Turso's index maintains itself across insert, update and delete, so the three FTS5 triggers
are dropped rather than ported. The two behavioural differences that remain — the ranking
function's polarity, and the tokenizer — are covered by the search contract, which must
produce the same ranked result set for the same query set.

### 8. Full-text search is not moved until the index is stable

The session search layer stays on FTS5 for now. The Tantivy-based index is experimental, has
no `snippet()`, and the documented per-column tokenizer syntax does not parse in 0.8.3. This
is recorded rather than hidden: the search layer is the module that changes shape, and it
changes last.

## Consequences

- **SQLite remains Phoenix's database** until a measurement says otherwise. ADR-003 stands
  unamended.
- **The cost of finding out is about five days**, most of it in tests and tools that improve
  the codebase regardless of the outcome. The audit tool, the probe tool and the benchmark
  are all permanent.
- **The expensive work is conditional.** No refactor of 644 functions is committed until the
  gate is measured.
- **A rollback path exists at every stage.** Before the seam: delete the crate. After the
  seam: the SQLite implementation is the only one. After the cutover: the pre-cutover backup
  plus a full-text index rebuild.
- **The plan adds a `spawn_blocking` removal that is worth having on its own.** A native
  asynchronous engine removes 400+ blocking wrappers from the request path.
- **The UTF-8 constraint is a real constraint, not a theoretical one.** It is checked before
  the cutover rather than discovered afterwards.
- **The lock-retry policy and the single-writer rule are worth having under SQLite too.**
  Making them explicit removes an invisible dependency on `busy_timeout` and removes the
  two-process hazard entirely, whichever engine is in use.
- **The schema remediation is a normal migration.** Converting fifteen `WITHOUT ROWID`
  tables to rowid tables changes no authoritative data and merges on its own merits. It is
  not a Turso prerequisite; it is a prerequisite for *knowing* whether Turso is viable.
- **The single-writer problem is not solved by this decision.** If the gate fails, the
  single-writer ceiling stands, and the alternative — several SQLite files, one per worker
  domain, with an explicit ownership boundary — is a separate proposal that has not been
  written down.
- **Phoenix gains a dependency it does not need yet.** The `turso` crate is pinned exactly
  and confined to the evaluation crate, so the default build does not carry it.
- **Turso 0.8.3 is not 1.0.** The same file format means the revert is always available, but
  the upstream release also ships a stale aggregate checksum for one Windows asset, so
  verification should use the per-asset sidecar until that is fixed.

## Alternatives considered

| Alternative | Why not |
|---|---|
| Adopt Turso now | A multi-week rewrite of 644 functions on another project's benchmark, with a search layer to redesign, 30 schema blockers to remediate, a lock-retry policy to write, and a UTF-8 constraint to absorb. No measurement of Phoenix's own workload |
| Stay on SQLite and stop | Accepts a known ceiling on the exact axis Phoenix stresses: swarms, subagents and a polling task scheduler against a single-writer engine |
| libSQL instead of Turso | libSQL is the older fork and is being superseded; it requires a C compiler for its local core, which forfeits the pure-Rust benefit, and it has no MVCC writer |
| DuckDB or a server database | `docs/STORAGE_ARCHITECTURE_PLAN.md` rules these out for a local-only, zero-service installation |
| A dedicated vector database | The semantic half of the memory store is already engine-neutral: embeddings are stored as BLOBs and ranked in Rust. A second database service would be added for a problem that is not yet a problem |
| Two databases, one per domain | Breaks run-and-event, claim-and-lease, and message-and-index atomicity, and the two engines must not share a file in any case |
| A synchronous engine trait | Forces a signature change across all 644 public functions at the port, where an asynchronous one requires none |
| Keep `WITHOUT ROWID` and skip Turso's affected tables | The tables are in the core workflow: `task_deps`, `task_runs`, `task_routes` and `task_swarm_assignments` are the task graph and the swarm assignment. They cannot be left behind |
| A search sidecar on SQLite while the core moves to Turso | A valid fallback if Turso's tokenizer cannot reproduce the CJK path, and it is the *last* decision point in the plan rather than the first. It costs eventual consistency between a message and its index, so it is a fallback, not a plan |

## Related documents

- `docs/TURSO_FEASIBILITY_REPORT.md` — the measured evidence behind this decision
- `docs/TURSO_ADOPTION_PLAN.md` — the phased plan, the gates, the risk register
- `docs/adr/ADR-003-sqlite-only-store.md` — the decision this does not yet change
- `docs/STORAGE_ARCHITECTURE_PLAN.md` — the storage inventory and the traits Phase 2 implements
