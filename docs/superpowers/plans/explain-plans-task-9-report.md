# Task 9 - EXPLAIN regression tests for the hot queries

> Point-in-time report (2026-12-12) for `docs/superpowers/plans/2026-12-07-surrealdb-full-potential.md`, Task 9.

## Status

COMPLETE - all ten EXPLAIN cases pass against the isolated external SurrealDB store.

## Deliverables

| File | Change |
|---|---|
| `tests/integration/phoenix-storage-surrealdb/explain_plans.rs` | New integration test: one `#[tokio::test]` (`hot_queries_are_planned_as_index_scans`) with ten cases, each seeding representative rows and asserting the `EXPLAIN` plan names the index the planner chose (helper `assert_uses_index(engine, query, params, index_name)`), plus `assert_no_table_scan` on every case. |
| `crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml` | `[[test]] name = "explain_plans" path = "../../../../tests/integration/phoenix-storage-surrealdb/explain_plans.rs"`. |

## Cases and pinned plans

All plans are `IndexScan`/`FullTextScan` over the named index; none contains a `TableScan`.

| Case | Query source | Pinned index |
|---|---|---|
| run list | `run_repository.rs` (`WHERE owner_id ORDER BY created_at DESC LIMIT`) | `run_owner_created` |
| thread list | `core.rs` `list_threads_page` | `thread_owner_created` |
| message by thread | `core.rs` `list_messages_for_owner` | `message_thread_owner_created` |
| task claim candidates | `core.rs` claim loop candidate select | `task_assignee` |
| usage rollup | `bot_repository.rs` `bot_usage_totals` | `usage_record_owner_created` |
| memory recall (lexical arm) | `memory.rs` `LEXICAL_RECALL` | `memory_item_fts` (`FullTextScan`) |
| audit cursor | `audit_repository.rs` owner cursor | `audit_event_owner_seq` |
| proactive inbox | `proactive_repository.rs` owner inbox | `proactive_signal_inbox_owner_updated` |
| agent message inbox | `agent_message_repository.rs` unread inbox | `agent_message_group` |
| graph lookup | `graph_repository.rs` `find_entity` | `graph_entity_name` |

## Commands and results (exact)

All runs: `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`, wrapped by
`powershell\tests\Run-IsolatedDbTests.ps1 -Port 18002`.

1. `cargo test -p phoenix-storage-surrealdb --test explain_plans -j 1` - exit 1.
   5 passed / 5 failed: the first draft asserted indexes the planner does not
   choose, and the thread fixtures were rejected (`thread` has no `created_at`
   on a boot-only store - see concerns).
2. Same command after corrections - exit 1. 9 passed / 1 failed: the memory
   recall seed hit `The engine dropped the request without answering`; the test
   store log for that window shows `There is not enough space on the disk
   (os error 112)`.
3. Isolated rerun of the failing case - exit 1. Schema application itself failed
   with the same `no storage space` error, confirming an environment fault, not
   a plan regression.
4. Same command with disk space available again - test binary reported
   `test result: ok. 10 passed; 0 failed`, but the wrapper process still
   returned 1.
5. `powershell ... -Command "exit 0"` - wrapper exit 0, so the wrapper propagates
   exit codes correctly.
6. Same full command again - exit 1 with 6 cases failing on
   `The engine dropped the request without answering`. Cause: the cases shared
   one engine across separate `#[tokio::test]` runtimes; when the first tests
   finished, their runtimes shut down and tore down the shared connection. The
   suite was restructured to one test on one runtime.
7. Final run after the restructure - see "Final verification" below.

## Concerns and follow-ups

- **No missing index was found for the ten pinned shapes** - every plan uses an index.
  No follow-up migration is required from this task.
- **Planner choices worth a review (not regressions):**
  - task claim: the candidate select uses `task_assignee` (owner prefix) instead of
    `task_proactive_stall_scan_v2` (owner, state, updated_at).
  - usage rollup: the outer aggregate uses `usage_record_owner_created` (0107 dropped
    `usage_record_owner_run`); `usage_record_owner_run_created` exists but is not chosen.
  - agent message inbox: the OR-heavy inbox shape uses `agent_message_group`
    (owner prefix) rather than `agent_message_inbox`.
- **`thread` DDL is deferred on a boot-only store.** The 0004 thread table/field
  definitions share statement group 1 with `UPDATE thread SET history_seq = 0`, and
  `(4, 1)` is registered in `migrations::DATA_BACKFILL_GROUPS`, so a normal boot
  (without the release-step data backfills) leaves `thread` with only the
  `owner_id` field that 0110 re-adds. The thread fixtures therefore seed only
  `owner_id`. Follow-up: split the DDL from the data statement in a new migration
  (applied files are append-only; `migrations.rs` was on the do-not-edit list for
  this task).
- **Commit sweep:** while this task was running, a concurrent session's broad
  commit `70f6f217` swept up `explain_plans.rs` and the `Cargo.toml` [[test]]
  target. I did not author that commit and nothing else of mine was in it;
  `Cargo.lock` was not touched. The final version of the test file and this
  report are committed separately by explicit path.

## Final verification

Command (from the repository root):

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
powershell -NoProfile -ExecutionPolicy Bypass -File powershell\tests\Run-IsolatedDbTests.ps1 `
    -Port 18002 -Command "cargo test -p phoenix-storage-surrealdb --test explain_plans -j 1"
```

Result: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 151.34s`,
`wrapper-exit=0` (cargo/test exit code 0).

The test store was the isolated external SurrealDB service on `127.0.0.1:18002`
(`ws://127.0.0.1:18002`); no embedded engine or production store was used.

