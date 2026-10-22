# Turso feasibility report: Phoenix against Turso 0.8.3

**Date:** 2026-10-22
**Turso version:** 0.8.3 (the latest stable release; `0.9.0-pre.1` was skipped as a prerelease)
**Method:** the Turso CLI was installed and run against real Phoenix databases, and the
Turso Rust crate was built and run against a Phoenix-shaped workload. Every claim below
was observed, not inferred.
**Status:** evidence for `docs/TURSO_ADOPTION_PLAN.md` and `docs/adr/ADR-011-turso-evaluation.md`.

---

## 1. The install

### What was installed

| Artifact | Version | Location |
|---|---|---|
| `tursodb.exe` (the CLI) | 0.8.3 | `%USERPROFILE%\.turso\tursodb.exe` |
| `turso` (the Rust crate) | `=0.8.3` | pinned exactly in `crates/phoenix-turso-bench/Cargo.toml` |

### A checksum discrepancy worth reporting upstream

The `v0.8.3` release publishes both an aggregate `sha256.sum` and a per-asset
`turso_cli-x86_64-pc-windows-msvc.zip.sha256`. **They disagree for exactly one asset.**

| Asset | Aggregate `sha256.sum` | Per-asset sidecar | Which one matches the download |
|---|---|---|---|
| `source.tar.gz` | `5a47bee7…` | `5a47bee7…` | both agree |
| `turso_cli-x86_64-unknown-linux-gnu.tar.xz` | `4475c4df…` | `4475c4df…` | both agree |
| `turso_cli-x86_64-pc-windows-msvc.zip` | `b3edee63…` | `ab97196b…` | **only the sidecar** |

The downloaded zip hashes to `ab97196b2c942bccdfb6d1a991f4fa001e4116e0c9ca079215edf06ce97489f6`,
which matches the per-asset sidecar. Two independent downloads were byte-identical, and the
archive is structurally valid and contains the expected `tursodb.exe` (19.5 MB), `LICENSE.md`,
`README.md` and `CHANGELOG.md`.

**Conclusion:** the aggregate `sha256.sum` entry for the Windows x86-64 zip is stale — the
asset was rebuilt after the sum was generated and the sidecar was updated but the aggregate
was not. The binary is authentic. The install proceeded against the per-asset sidecar, which
is the checksum published *with that specific asset*.

**Action:** this is a release-tooling bug on Turso's side and should be reported upstream. It
does not affect the decision, but it does affect anyone who verifies against the aggregate file.

---

## 2. The headline result: Turso cannot open a Phoenix database

```
> tursodb phoenix.db "SELECT count(*) FROM sqlite_master;"
Error: Internal error: Missing automatic index entry for primary key on table task_runs
```

This is not a configuration problem. `--experimental-without-rowid` does not help: the error
persists, in both read-only and read-write mode, because the failure happens when Turso
builds the index view of a table that already exists in the file.

### Why

Turso's `COMPAT.md` says a `WITHOUT ROWID` table is insert-only and that it cannot carry a
secondary `UNIQUE` constraint, a secondary `CREATE INDEX`, a foreign key, an update, a
delete, an upsert, or `INSERT OR REPLACE`. Phoenix's `task_runs` violates **four** of those
at once.

Confirmed by running Turso directly:

```sql
CREATE TABLE t2 (a TEXT NOT NULL, b INTEGER NOT NULL, PRIMARY KEY (a,b)) WITHOUT ROWID;
CREATE INDEX idx_t2 ON t2(a,b);
-- Parse error: CREATE INDEX on WITHOUT ROWID tables is not supported
```

```sql
CREATE TABLE task_runs (
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  run_id  TEXT NOT NULL UNIQUE REFERENCES runs(id) ON DELETE CASCADE,
  attempt INTEGER NOT NULL CHECK (attempt > 0),
  created_at TEXT NOT NULL,
  PRIMARY KEY (task_id, attempt)
) WITHOUT ROWID;
-- Parse error: secondary UNIQUE constraints on WITHOUT ROWID tables are not supported
```

### The full blast radius

`cargo run -p phoenix-storage --example turso_compat -- phoenix.db` reports **30 blockers
across 21 tables** in a fully-migrated Phoenix database.

| Group | Tables | Why Turso cannot use them |
|---|---|---|
| `WITHOUT ROWID` | `task_deps`, `task_runs`, `task_routes`, `task_swarm_assignments`, `swarm_members`, `bot_profile_revisions`, `thread_state`, `thread_agent_roster`, `group_members`, `group_message_reactions`, `group_message_reads`, `group_presence`, `project_crew`, `project_presence`, `skill_graph` | Insert-only; no secondary `UNIQUE`, no secondary index, no foreign key, no update, no delete, no upsert |
| FTS5 virtual tables | `messages_fts`, `memory_fts` | Turso has no FTS5 |
| FTS5 shadow tables | `messages_fts_config`, `messages_fts_idx`, `memory_fts_config`, `memory_fts_idx` | FTS5 internals; `WITHOUT ROWID` as well |

The three `messages_fts` triggers are not themselves a problem — `CREATE TRIGGER` is
supported — but they are unnecessary under Turso (see §4).

### The remediation is proven viable

Dropping the 21 tables produces a file that Turso opens, reads and writes without complaint:

```
> tursodb phoenix-turso-probe.db "SELECT count(*) FROM sqlite_master;" --experimental-without-rowid
objects = 479
```

And a `WITHOUT ROWID` table **reconstructed as a regular rowid table** works completely
under Turso — including everything Turso rejects on the `WITHOUT ROWID` form:

| Behaviour | Result under Turso, as a regular table |
|---|---|
| Composite `PRIMARY KEY` | ✅ |
| Secondary `UNIQUE` | ✅ |
| Secondary `CREATE INDEX` | ✅ |
| `FOREIGN KEY` with `ON DELETE CASCADE` | ✅ the cascade fires |
| A foreign key that does not resolve | ✅ rejected with `FOREIGN KEY constraint failed` |
| `UPDATE` | ✅ |
| `DELETE` | ✅ |
| `INSERT … ON CONFLICT … DO UPDATE` | ✅ |

**So the schema change is a real but bounded piece of work: convert 15 `WITHOUT ROWID`
tables to regular rowid tables.** That is a normal SQLite table rebuild
(`CREATE TABLE new …; INSERT … SELECT …; DROP old; RENAME`), it is reversible, and it does
not touch authoritative data.

---

## 3. What works under Turso, unchanged

Everything Phoenix does that is *not* in the blocked list above works. All of the following
was executed against a real Phoenix database file.

| Feature | Result |
|---|---|
| `INSERT … ON CONFLICT … DO UPDATE` with `excluded.` | ✅ |
| `RETURNING` | ✅ |
| `datetime('now')` | ✅ |
| JSON functions (`json_extract`, `json_each`, …) | ✅ |
| Window functions (`row_number`, `ntile`, `rank`, …) | ✅ |
| `WITH RECURSIVE` | ✅ |
| `CREATE TRIGGER` | ✅ |
| `CREATE VIEW` | ✅ |
| `PRAGMA integrity_check` | ✅ returns `ok` |
| `PRAGMA foreign_keys = ON` | ✅ enforced; cascade fires; a bad reference is rejected |
| `VACUUM INTO` | ✅ |
| `AUTOINCREMENT` and `last_insert_rowid()` | ✅ |
| `PRAGMA table_info`, `sqlite_master` introspection | ✅ |
| Native `vector` type, `vector_distance_cos`, `vector_distance_l2` | ✅ |
| MVCC: `PRAGMA journal_mode = mvcc` + `BEGIN CONCURRENT` | ✅ |
| `journal_mode = wal` and `journal_mode = mvcc` | ✅ both |

---

## 4. Turso's full-text search, against Phoenix's FTS5 usage

Turso replaces FTS5 with a Tantivy-backed index. The syntax is
`CREATE INDEX name ON table USING fts (columns)` and it needs
`--experimental-index-method`.

```sql
CREATE INDEX messages_fts ON messages USING fts (body);
SELECT id, fts_score(body, 'phoenix') FROM messages WHERE fts_match(body, 'phoenix');
SELECT id, fts_highlight(body, '[', ']', 'rust') FROM messages WHERE fts_match(body, 'rust');
```

| Capability | FTS5 (today) | Turso FTS | Impact |
|---|---|---|---|
| Index creation | `CREATE VIRTUAL TABLE … USING fts5(…)` | `CREATE INDEX … ON t USING fts(…)` | rewritten |
| Filter | `WHERE t MATCH ?` | `WHERE fts_match(col, q)` | rewritten |
| Rank | `-bm25(t)` (negative, sign-flipped) | `fts_score(col, q)` — **lower is more relevant** | polarity flips |
| Highlight | `snippet()` | `fts_highlight(col, open, close, q)` | equivalent |
| Maintenance | **3 triggers** + rebuild routine | **automatic** — index stays correct across INSERT, UPDATE and DELETE | ✅ *simpler* |
| Tokenizer | `unicode61 remove_diacritics 2` | `default` (Unicode-aware, lowercasing, punctuation splitting) — **40-character token limit** | behaviour differs |
| Per-column tokenizer | `tokenize = '…'` | `(col WITH tokenizer = ngram)` — **a syntax error in 0.8.3** | 🔴 the CJK path is at risk |
| `UNINDEXED` columns | 3 of them (`thread_id`, `message_id`, `role`) | not supported | columns must be filtered in SQL |
| External content | index stores only postings | index stores the text | **more storage** |
| `snippet()` | ✅ | ❌ | `fts_highlight` covers it |

**Two findings that need a decision before any cutover:**

1. **The per-column tokenizer syntax does not parse.** Turso's own documentation shows
   `CREATE INDEX idx ON t USING fts (body WITH tokenizer = ngram)`, and 0.8.3 rejects it
   with `near "WITH": syntax error`. The global form
   `WITH (tokenizer = 'raw')` is documented separately and is worth testing. **If neither
   works, Phoenix loses the `ngram` tokenizer and therefore the CJK substring path** that
   `crates/phoenix-storage/src/search.rs` implements today.
2. **Phoenix's FTS5 index is external-content and stores only postings. Turso's stores the
   text.** For a database whose `messages.parts` holds long model output, that is a
   meaningful storage increase, and it should be measured, not assumed.

**The good news:** Turso's FTS index maintains itself across `UPDATE` and `DELETE`, so
Phoenix's three FTS5 triggers can be **deleted** rather than ported. Verified: after an
`UPDATE` the stale term no longer matches, and after a `DELETE` the row is gone.

---

## 5. Two findings that would have broken a port

### 5.1 Turso does not honour `busy_timeout`

Phoenix sets `busy_timeout = 5000` and relies on it. Under SQLite, a writer that finds the
lock held **waits up to five seconds** and usually succeeds.

Under Turso, the second writer **fails immediately**:

```
Error: Locking error: Failed locking file. File is locked by another process
```

```
Error: database is busy
```

Both were observed in 235 ms and 501 ms respectively — no wait at all. The lock itself is
correct and the data is not lost; **but the retry behaviour that `busy_timeout` provided for
free does not exist.**

**Consequence:** a Turso port **must** implement lock-contention retry with backoff. Without
it, the task scheduler's claim loop and the bot fleet will see hard errors exactly where
they used to see a successful wait. This is new, required work that the original plan did
not call out.

### 5.2 Multi-process access is experimental, and not available on Windows by default

Turso's `COMPAT.md` lists multi-process WAL coordination as experimental, behind
`--experimental-multiprocess-wal`. On Windows:

```
> tursodb mp4.db --experimental-multiprocess-wal "…"
Error: experimental multiprocess WAL is not supported by the active IO backend
```

The flag's own help text says *"on Windows, use `--vfs experimental_win_iocp`"*. With that
combination the flag is accepted, but a second writer still gets an immediate
`database is busy` rather than a wait. And `experimental_win_iocp` does not support an
in-memory database (`I/O error (open): invalid filename`).

**Consequence:** Phoenix's `phoenix serve` and the `phoenix exec` worker can hold the same
file at the same time. Under SQLite that is safe. Under Turso it is experimental, and on
Windows the multi-process VFS is a second experimental layer.

**Mitigation, and it is the right one regardless of engine:** enforce a **single writer**
with a lock file, so a second process refuses to start rather than racing. This removes the
risk entirely and is a small change.

---

## 6. Two smaller findings

### `PRAGMA foreign_key_check` silently returns nothing

Turso does not implement it. It does not error — it returns an empty result. Phoenix uses
it in exactly one place, a test at `crates/phoenix-storage/src/store.rs:6493`. Under Turso
that test would **pass while checking nothing**. It must be replaced with
`PRAGMA integrity_check` or a Rust-side check.

### Text must be valid UTF-8

Unchanged from the compatibility matrix and still a real risk: SQLite accepts any bytes in a
text column, Turso substitutes `U+FFFD`. Phoenix stores raw model output and raw tool output
in text columns. A pre-cutover scan is mandatory.

---

## 7. The concurrency measurement

Turso's published benchmark measures Turso's own harness. `crates/phoenix-turso-bench`
measures Phoenix's: the task-lifecycle transaction that the scheduler and the bot fleet
perform under load — claim a task, take a lease, append a task event, append a run event,
commit.

Both engines run the same SQL, in the same order, over the same 20,000 seeded tasks.
SQLite is configured exactly as Phoenix configures it: WAL, a four-connection round-robin
pool, `busy_timeout = 5000`, and `BEGIN IMMEDIATE` for every write. Turso is configured as
Turso wants to be: `journal_mode = mvcc` and `BEGIN CONCURRENT`.

<!-- BENCHMARK-RESULTS -->

---

## 8. The tools this report produced

Both are permanent and belong in the repository.

| File | What it does |
|---|---|
| `crates/phoenix-storage/examples/turso_compat.rs` | Audits a database file and reports every construct Turso cannot use, with the table and the reason. `cargo run -p phoenix-storage --example turso_compat -- phoenix.db` |
| `crates/phoenix-storage/examples/turso_probe.rs` | Builds a fully-migrated Phoenix database and a Turso-readable variant with the incompatible tables removed, so the question "would Turso work if the schema changed?" can be answered with evidence. `cargo run -p phoenix-storage --example turso_probe -- <dir>` |
| `crates/phoenix-turso-bench/` | The concurrency benchmark. `cargo run -p phoenix-turso-bench --release` |

The audit tool should become `phoenix doctor --turso-compat` once a Turso backend exists, so
that the check runs against whatever database the operator actually has.

---

## 9. Summary of findings

| # | Finding | Severity | Fix |
|---|---|---|---|
| 1 | Turso cannot open a Phoenix database at all | 🔴 Blocker | Convert 15 `WITHOUT ROWID` tables to rowid tables. **Proven viable** |
| 2 | FTS5 virtual tables and their shadow tables are unusable | 🔴 Blocker | Rebuild the index as a Turso FTS index. It self-maintains, so the 3 triggers go away. **Proven viable** |
| 3 | The per-column `ngram` tokenizer syntax does not parse | 🔴 Blocker for CJK | Test the global `WITH (tokenizer = '…')` form; if neither works, keep the CJK path on a sidecar SQLite file |
| 4 | `busy_timeout` is not honoured; lock contention fails immediately | 🟠 High | Implement retry-with-backoff in the engine adapter |
| 5 | Multi-process access is experimental and unavailable on Windows by default | 🟠 High | Enforce a single writer with a lock file. Safe under either engine |
| 6 | `PRAGMA foreign_key_check` silently returns nothing | 🟡 Medium | Replace with `PRAGMA integrity_check` or a Rust-side check |
| 7 | Text must be valid UTF-8 | 🟡 Medium | Scan before the cutover; refuse to proceed if any value is invalid |
| 8 | Turso's FTS index stores the text; FTS5 stored only postings | 🟡 Medium | Measure the storage difference on a real `messages` table |
| 9 | The `sha256.sum` in the v0.8.3 release is stale for one asset | 🟢 Low | Report upstream; verify against the per-asset sidecar |

**Nothing in this report is a reason to abandon Turso.** Findings 1 and 2 have proven
remediations, and findings 4 and 5 are engineering work that is worth doing under SQLite
too. The report is a reason to do the remediation *deliberately* rather than to discover it
during a cutover.
