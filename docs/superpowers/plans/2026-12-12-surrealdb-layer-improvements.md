# SurrealDB Layer Improvements Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the correctness, isolation, schema-authority, performance and test-coverage gaps found in the 2026-12-12 end-to-end SurrealDB analysis without weakening any existing gate.

**Architecture:** The work is organized as nine independently shippable tracks (A-I). Each track ends with working, testable software: A = data isolation/correctness, B = backup/restore, C = realtime, D = migration discipline, E = query performance, F = concurrency safety, G = error handling, H = schema hygiene, I = tests/QA. Execute one track per branch; tracks are ordered by severity.

**Tech Stack:** Rust 1.99.1 (pinned), SurrealDB 4.0.1 client/server (external service only), SurrealQL migrations, PowerShell QA gates, GitHub Actions.

**Spec:** `docs/consolidation/audits/surrealdb-query-patterns.md`, `docs/consolidation/audits/surrealdb-index-audit.md`, `docs/consolidation/audits/surrealkit-static-analysis-2026-12-09.md` and this plan's own findings section (see each task's rationale).

## Global Constraints

- External SurrealDB only. Never add `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://` or a local-file datastore to any manifest, feature or test. DB-backed tests run only through `powershell/tests/Run-IsolatedDbTests.ps1` (isolated namespace `phoenix_test` on the service at `PHOENIX_TEST_SURREAL_ENDPOINT`, never the live store).
- Migrations are append-only: never edit a file that may have been applied. Next free version is `0114`; each task that needs DDL takes the next number and bumps `migration_statement_counts_are_stable` in `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`.
- No lint suppression, no `unsafe`, no `unwrap`/`expect`/`panic!`/`unreachable!` in production code, no disabled tests, no weakened assertions (root `AGENTS.md`, Phoenix Guard).
- Gates run one Cargo command at a time with `-j 1` and a short space-free target dir (`$env:CARGO_TARGET_DIR = 'C:\phx-t'` on this host):
  - `cargo check --workspace --all-targets -j 1`
  - `cargo rustc --workspace --all-targets -j 1 -- -D warnings`
  - `cargo clippy --workspace --all-targets -j 1 -- -D warnings`
  - `$env:RUSTDOCFLAGS='-D warnings'; cargo doc --workspace --no-deps -j 1`
  - `cargo check -p phoenix-cli --no-default-features -j 1`
  - DB tests: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "<cargo test command> -j 1"`
- Every DB-backed test opens its own isolated database (`SurrealEngine::open_isolated()` / `SurrealConfig::isolated_for_tests()`); never hardcode namespace/database `phoenix`/`phoenix` in a test.
- Commit per task with Conventional Commits; run `cargo fmt` before every commit.

## Review Focus

The failure modes a user could plausibly hit that the audit implies but no single task's tests naturally cover (each is pinned by a test in the task named in parentheses):

1. Two processes writing the same row concurrently: the later writer silently drops the earlier writer's fields (F1, F3).
2. A second owner's rows leak into a first owner's reads, updates or deletes (A1, C1).
3. The datastore restarts mid-stream or mid-transaction: a live subscription dies silently, or a commit succeeds but is reported as failed (C1, F1 retry classification).
4. A multi-step persistence operation fails halfway (hydrate then flush, migration then ledger) and the in-memory state is later written back as if complete (A5, D1).
5. A long-lived table grows: list endpoints materialize everything and eventually time out (E2, E5).

---

## Track A - Data isolation and correctness (P0)

### Task A1: Owner-scope group reads and mutations

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs` (`group_by_id` ~174, `save_group` ~186, `update_group` ~654, `set_group_project` ~682, `delete_group` ~709)
- Modify: `crates/plugins/work/phoenix-messages/src/storage/surrealdb.rs` (`update_group` ~196, `delete_group` ~380)
- Test: `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs` (`#[cfg(test)]` module, DB-backed)

**Interfaces:**
- Consumes: `SurrealEngine::query_with(&str, Vec<Param>)`, existing `self.owner_id` field, `GroupRecord { owner_id: Option<String>, .. }`.
- Produces: unchanged public signatures; `group_by_id` now returns only rows of `self.owner_id`.

- [ ] **Step 1: Write the failing test** `fn update_and_delete_never_touch_another_owners_group()` in the repository's test module. Seed one group for `owner-a` and one for `owner-b` via `save_group`, then call `owner_a.update_group(id_b, Some("hijacked"), ..)`, `owner_a.set_group_project(id_b, ..)`, `owner_a.delete_group(id_b)` and assert each returns `false`/no-op and that `owner_b.group_by_id(id_b)` still holds the original name.

```rust
#[tokio::test]
async fn update_and_delete_never_touch_another_owners_group() {
    let engine = SurrealEngine::open_isolated().await.expect("isolated engine opens");
    let owner_a = SurrealGroupGraphRepository::new(engine.clone(), "owner-a");
    let owner_b = SurrealGroupGraphRepository::new(engine, "owner-b");
    // seed id_b under owner-b ...
    assert!(!owner_a.update_group(&id_b, Some("hijacked"), None, None, None).await.unwrap());
    assert!(!owner_a.delete_group(&id_b).await.unwrap());
    assert_eq!(owner_b.group_by_id(&id_b).await.unwrap().unwrap().name, "original");
}
```

- [ ] **Step 2: Run it and verify it fails** - `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-memory-graph update_and_delete_never_touch_another_owners_group -j 1"`. Expected: FAIL (owner-a renamed or deleted owner-b's group).
- [ ] **Step 3: Implement.** Change `group_by_id` to `SELECT * FROM phoenix_group WHERE record_id = $id AND owner_id = $owner LIMIT 1` bound with `self.owner_id`; make `save_group` refuse to overwrite a row whose `owner_id` differs (read the existing owner inside one transaction and return a conflict error); route `update_group`/`set_group_project`/`delete_group` through the scoped lookup. In `phoenix-messages`, use the owner-scoped group repository handle instead of the unscoped `self.store` in `update_group`/`delete_group`.
- [ ] **Step 4: Run it and verify it passes** - same command. Expected: PASS.
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-memory-graph -p phoenix-messages --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(storage): scope group reads and mutations to the owner`.

### Task A2: Central schema for subagent tables

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0114_subagent_tables.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs` (`MIGRATION_FILES`, `migration_statement_counts_are_stable`)
- Modify: `crates/plugins/delegation/phoenix-subagents/src/surreal_store.rs` (`migrate` ~44)

**Interfaces:**
- Consumes: field list from `SubagentRunRecord`/`SubagentEvent` and the indexes already declared in `migrate()` at `surreal_store.rs:44-65`.
- Produces: tables `phoenix_subagent_run`, `phoenix_subagent_event`, `phoenix_subagent_event_cursor` in the central ledger with `PERMISSIONS NONE`; `migrate()` keeps only the version check.

- [ ] **Step 1: Write the failing test** `fn subagent_tables_come_from_the_central_migration_set()` in `surreal_store.rs` tests: open an isolated engine, run the central migrations (via `SurrealEngine::open_isolated`), then `INFO FOR DB` and assert all three tables exist with `PERMISSIONS NONE`; assert `migrate()` no longer needs to create them (call `migrate()` and re-check nothing changed).
- [ ] **Step 2: Run it and verify it fails** - wrapper command with `-p phoenix-subagents subagent_tables_come_from_the_central_migration_set`. Expected: FAIL (table missing before `migrate()`).
- [ ] **Step 3: Implement.** Write the DDL from the record structs (fields with types, `owner`/`run`/`seq` indexes matching `phoenix_subagent_event_run_seq UNIQUE`), append it as version 114, update the statement-count test (240 → new count), and reduce `migrate()` to the schema-version check.
- [ ] **Step 4: Run it and verify it passes** - same command.
- [ ] **Step 5: Run belonging gates** - `cargo test -p phoenix-storage-schema --lib -j 1` and `cargo clippy -p phoenix-subagents -p phoenix-storage-schema --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `feat(schema): move subagent tables into the central migration ledger`.

### Task A3: Central schema for swarm tables

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0115_swarm_tables.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`
- Modify: `crates/plugins/delegation/phoenix-swarm/src/storage/surrealdb.rs` (`migrate` ~103-162)

**Interfaces:**
- Consumes: table names built by `self.table(...)` with prefix `phoenix_swarm_` (`credential`, `session`, `task_lease`, `message`, `swarm_event`, `schema_version`, `note`, `proposal`) and the indexes at `surrealdb.rs:145-151`.
- Produces: every `phoenix_swarm_*` table defined centrally with `SCHEMAFULL` where the record DTOs allow it and `PERMISSIONS NONE`; the plugin's `migrate()` only reads/checks `phoenix_swarm_schema_version:current`.

- [ ] **Step 1: Write the failing test** `fn swarm_tables_are_defined_centrally_with_permissions_none()` (same shape as A2, seeded by a round-trip through `SurrealSwarmStore`).
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the migration + statement-count bump + version-check-only `migrate()`. Keep the existing "database schema revision is newer" error path.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - schema lib tests + `cargo clippy -p phoenix-swarm -p phoenix-storage-schema --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `feat(schema): move swarm tables into the central migration ledger`.

### Task A4: Replace embedded-memory test connections in phoenix-subagents

**Files:**
- Modify: `crates/plugins/delegation/phoenix-subagents/src/surreal_store.rs:535-550` (test helper `store()`)
- Modify: `crates/plugins/delegation/phoenix-subagents/src/plugin.rs:224`
- Modify: `crates/plugins/delegation/phoenix-subagents/Cargo.toml` (`[dev-dependencies]`)

**Interfaces:**
- Consumes: `SurrealEngine::open_isolated() -> SurrealResult<SurrealEngine>` and `SurrealSubagentStore::from_primary_database(db: Surreal<Any>)`.
- Produces: the test helper `async fn store() -> SurrealSubagentStore` that never opens `"memory"`.

- [ ] **Step 1: Rewrite the helper** to `let engine = SurrealEngine::open_isolated().await.expect("isolated engine opens"); let store = SurrealSubagentStore::from_primary_database(engine.db().clone()); store.migrate().await.expect(..);` and add `phoenix-surreal-engine` to `[dev-dependencies]` if it is not already there.
- [ ] **Step 2: Run the existing tests** - wrapper command with `-p phoenix-subagents --features surreal`. Expected: all pass against the external isolated store; no `connect("memory")` remains (`rg '"memory"' crates/plugins/delegation/phoenix-subagents/src` returns nothing).
- [ ] **Step 3: Commit** - `test(subagents): use the isolated external store instead of an embedded engine`.

### Task A5: Fail-loud plugin stores

**Files:**
- Modify: `crates/plugins/work/phoenix-company/src/storage/surrealdb.rs:44-79`
- Modify: `crates/plugins/work/phoenix-projects/src/storage/surrealdb.rs:50-107`
- Modify: `crates/plugins/work/phoenix-kanban/src/storage/surrealdb.rs:198-202, 377-398`

**Interfaces:**
- Consumes: existing `SurrealEngine` handles in each store.
- Produces: `hydrate` returns `Result<(), StorageError>` and sets its migrated/hydrated flag only on success; every flush propagates the write error; `list_events` returns `Result<Vec<_>, _>`.

- [ ] **Step 1: Write the failing tests** - `fn hydrate_failure_does_not_mark_the_store_hydrated()` (company), `fn partial_project_migration_is_retried_on_the_next_hydrate()` (projects), `fn event_flush_and_list_propagate_datastore_errors()` (kanban). Inject the failure with each crate's existing test seam (or a closed `Surreal<Any>` handle) - no new production seams purely for tests.
- [ ] **Step 2: Run them and verify they fail.**
- [ ] **Step 3: Implement** error propagation: `?` instead of `if let Ok`, flag set after success, no empty-data fallback on a failed read.
- [ ] **Step 4: Run them and verify they pass.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-company -p phoenix-projects -p phoenix-kanban --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(plugins): stop swallowing SurrealDB errors in the company, project and kanban stores`.

### Task A6: Attachment store error propagation

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-attachments/src/attachment_store/surreal_store.rs:69-77, 113-125, 188-201`

**Interfaces:**
- Produces: `from_engine(..) -> Result<Self, _>`; `upload` returns the bucket write error; `resolve` returns an error (never empty bytes) when a referenced bucket object cannot be read.

- [ ] **Step 1: Write the failing tests** - `fn resolve_errors_when_the_referenced_bucket_object_is_missing()` (DB-backed, isolated store: insert a row whose bucket key does not exist, assert `Err`), `fn upload_propagates_bucket_failures()` (point the bucket at an unwritable directory in a tempdir).
- [ ] **Step 2: Run them and verify they fail.**
- [ ] **Step 3: Implement** the propagation; keep the base64 `data` fallback only when the row has no bucket reference at all.
- [ ] **Step 4: Run them and verify they pass.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-attachments --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(attachments): surface bucket failures instead of returning empty files`.

---

## Track B - Backup and restore (P0/P1)

### Task B1: Resolve the unreachable `workspace restore --activate`

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/workspace/backup.rs:69-130`
- Modify: `crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs` (`restore_backup_and_activate` ~801, `plan_active_store_switch` ~639, `switch_active_store` ~755, `verify_staged_store` ~692)

**Interfaces:**
- Consumes: `restore_backup_detailed(directory, target)`, `SurrealConfig { endpoint: SurrealEndpoint::Remote { url } }` for the running managed server.
- Produces: one documented, working restore story. Decision recorded in the CLI help and the plan: **restore into a new database name on the running server, then instruct a config switch**; the filesystem `--activate` path is removed because it requires Local endpoints the external-only engine rejects.

- [ ] **Step 1: Write the failing test** `fn activate_is_refused_with_an_actionable_message_for_local_targets()` in `phoenix-cli/src/workspace/backup.rs` tests, asserting `run_restore` never reaches `restore_backup_and_activate` and that a local-path target produces the "restore into a new database name" guidance. (Today it fails inside the storage layer with a contradictory error.)
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement**: remove `--activate` and the four now-dead functions (with their tests) from `phoenix-storage-backup`, OR keep them and add a real orchestration: stop the sidecar, rename the quarantined directory, restart - only if the CLI already owns a restart facility. Choose removal when no orchestration exists (YAGNI); document the supported path (`phoenix workspace restore <backup>` to a new `database` name, then edit `[database.surreal] database`).
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-cli -p phoenix-storage-backup --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(cli): make workspace restore's activate path honest`.

### Task B2: Consistent row counts in the backup manifest

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs:257-332` (`write_backup`)

**Interfaces:**
- Produces: a manifest whose `row_counts` provably describe the exported snapshot, or an explicit error when concurrent writes prevent that.

- [ ] **Step 1: Write the failing test** `fn a_backup_is_never_published_with_row_counts_from_a_different_state()`: start a writer task that creates rows in a loop against an isolated engine, call `write_backup`, and assert the result is either a verified backup whose on-disk dump contains exactly the manifested counts, or an explicit "the datastore changed while the backup was taken" error - never a manifest that silently disagrees. Add the pure decision test `fn stable_counts_require_equal_before_and_after()`.
- [ ] **Step 2: Run it and verify it fails** (today the manifest is always published from pre-export counts).
- [ ] **Step 3: Implement**: capture counts, export, capture counts again; publish only when equal (bounded retries with the typed tuning backoff), otherwise remove the partial directory and return `SurrealError::Backup` naming the concurrent-write cause.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-backup --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(backup): only publish a manifest whose row counts match the snapshot`.

---

## Track C - Realtime (P1)

### Task C1: Owner-scoped LIVE hub

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-live/src/live_hub.rs` (`open_live_query` ~160, `SharedTableLiveHub::start` ~349)
- Test: same file (`#[cfg(test)]`)

**Interfaces:**
- Produces: `pub async fn start_for_owner(engine: &SurrealEngine, table: impl Into<String>, owner_id: impl Into<String>, channel_capacity: usize) -> SurrealResult<Self>`; `start` keeps today's behavior for global tables. The subscription is `LIVE SELECT * FROM {table} WHERE owner_id = $owner;` with `owner` bound.

- [ ] **Step 1: Write the failing test** `fn an_owner_scoped_hub_never_delivers_another_owners_rows()`: two owners write into the same table; a hub started for owner A must receive only A's events (with a timeout so a missing event fails fast instead of hanging).
- [ ] **Step 2: Run it and verify it fails** (today B's rows arrive and are filtered only client-side).
- [ ] **Step 3: Implement** the bound WHERE clause; keep `LiveScopeFilter` as defense in depth, not as the isolation boundary.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-live --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `feat(live): scope live subscriptions to the owner`.

### Task C2: Consolidate superagent realtime on the hub

**Files:**
- Modify: `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:170-240`
- Modify: `crates/plugins/proactive/phoenix-superagent/Cargo.toml` (enable the storage-live dependency if absent)

**Interfaces:**
- Consumes: `SharedTableLiveHub::start_for_owner` (C1) / `start`.
- Produces: one upstream subscription per table per owner shared by all SSE connections; `ticket_event_stream` subscribes to the hub instead of opening `.live()`.

- [ ] **Step 1: Write the failing test** `fn two_sse_consumers_share_one_upstream_live_subscription()`: subscribe twice, assert one hub (single task / single live id) and that both consumers receive the same event.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the hub-backed stream (effects table stays global, ticket stream becomes owner-scoped).
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-superagent --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `refactor(superagent): share one live subscription per table`.

---

## Track D - Migration discipline (P1)

### Task D1: Guard against unclassified boot-time data groups

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs` (`DATA_BACKFILL_GROUPS` docs ~154-175, tests)

**Interfaces:**
- Produces: `const REVIEWED_BOOT_DATA_GROUPS: &[(u32, usize, &str)]` documenting groups that already ran at boot and cannot be reclassified (mixed DDL+data groups of applied migrations); a unit test that scans every boot migration group whose first top-level statement is `UPDATE` and requires each to appear in `DATA_BACKFILL_GROUPS` or `REVIEWED_BOOT_DATA_GROUPS`.

- [ ] **Step 1: Write the failing test** `fn every_boot_time_data_group_is_classified_or_reviewed()`.
- [ ] **Step 2: Run it and verify it fails** (0110 group 0 and 0111 group 1 are unclassified).
- [ ] **Step 3: Implement**: add `(110, 0, "mixed DDL+owner backfill, already applied; splitting would violate append-only")` and `(111, 1, "search_text recompute, idempotent, already applied")` to the reviewed list; correct the module comment so it no longer claims boot never rewrites rows - it says boot only runs *reviewed* data groups and new ones must be ledgered.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `docs(schema): record reviewed boot-time data groups and guard future ones`.

---

## Track E - Query performance (P1/P2)

### Task E1: Record-key lookups instead of `record_id` filters

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` (add `pub fn record(table: &str, key: impl Into<String>) -> RecordId` if `record_id` is not already public - it is, line 27)
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs` (thread ~1644, run ~2018 point reads first)
- Modify: `crates/platform/storage/phoenix-storage-memory-records/src/repositories/memory.rs` (record_id point reads ~20 sites)
- Test: each file's DB-backed tests

**Interfaces:**
- Produces: query shape `... WHERE id = $id AND owner_id = $owner` bound with `RecordId::new(table, key)`; no secondary index required for the point path.

- [ ] **Step 1: Write the failing test** `fn point_reads_by_record_key_return_the_same_row_as_record_id_filters()` (thread and run): seed a row, read through both shapes, assert equality, and assert `EXPLAIN` of the new shape has no `TableScan`.
- [ ] **Step 2: Run it and verify it fails** (the EXPLAIN assertion fails today for tables where `record_id` is unindexed).
- [ ] **Step 3: Implement** the rewrite in `core.rs` (thread/run) and `memory.rs`; keep `record_id` in the projection because DTOs carry it.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-core-repos -p phoenix-storage-memory-records --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `perf(storage): address records by their record key on hot point reads`.

### Task E2: Push pagination into SQL for scheduled jobs, skills, worktrees

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/scheduled_repository.rs:178-190`
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/skill_repository.rs:186, 299, 376, 420`
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/worktree.rs:362, 377`
- Modify the matching route callers under `crates/hosts/` (remove in-memory `.take(limit)`)

**Interfaces:**
- Produces: `list_*` methods take `limit: usize, offset: usize` and emit `LIMIT $limit START $offset`; signatures updated at every caller in the same commit.

- [ ] **Step 1: Write the failing test** `fn list_endpoints_bound_the_datastore_work_not_just_the_response()`: seed N+1 rows, request limit N, assert N rows returned AND the query result set is bounded (assert via the returned `EXPLAIN` or by a repository-level statement assertion helper).
- [ ] **Step 2: Run it and verify it fails** (route truncates after a full read).
- [ ] **Step 3: Implement** SQL pagination and update the callers.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-work-repos -p phoenix-api-parity-rest -p phoenix-api-evolution -p phoenix-api-execution --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `perf(api): paginate scheduled jobs, skills and worktrees in the datastore`.

### Task E3: Batch the session-search summary N+1

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-memory-records/src/repositories/session_search.rs:50-102`

**Interfaces:**
- Produces: `summaries(&self, hits: &[Hit]) -> Result<Vec<Summary>>` issuing at most one query per table for the whole page (thread rows, counts, latest message via `IN $ids` grouped in one statement).

- [ ] **Step 1: Write the failing test** `fn a_page_of_hits_costs_a_constant_number_of_queries()` - use `engine.transactions_started()`-style counters if a statement counter exists, otherwise assert on a new in-process statement counter added to `SurrealEngine` (`statements_executed()`), pinned to <= 3 for a 200-hit page.
- [ ] **Step 2: Run it and verify it fails** (currently ~3 per hit).
- [ ] **Step 3: Implement** the batched statements.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-memory-records --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `perf(search): batch session-search summaries into constant round trips`.

### Task E4: Batch the claim loop reads

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:939-1040`

**Interfaces:**
- Produces: unchanged claim semantics; the per-candidate bot/goal/swarm reads become three prefetch queries (`WHERE id IN $ids`, one grouped count per table) before the candidate loop; only the claim `UPDATE` stays inside it.

- [ ] **Step 1: Write the failing test** `fn claiming_n_tasks_does_not_issue_per_candidate_reads()` using the new statement counter: claim 8 eligible tasks and assert statements <= a pinned bound; plus `fn claim_respects_bot_and_swarm_limits()` preserving the existing behavior assertions.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the batched prefetch and per-candidate in-memory bookkeeping; keep the transaction and its retry semantics.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-core-repos --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `perf(tasks): batch claim-loop reads before the candidate loop`.

### Task E5: Projection pass on the hottest `SELECT *`

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs` (list paths only: thread list, run list, message list)
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/run_repository.rs:209, 239, 256, 434, 482`
- Modify: `crates/platform/storage/phoenix-storage-company-repos/src/repositories/conversation.rs:517, 542`

**Interfaces:**
- Produces: list queries project exactly the DTO fields; single-record detail reads keep `SELECT *`.

- [ ] **Step 1: Write the failing test** `fn list_queries_do_not_fetch_large_blobs()`: seed a run with a 1 MiB `input`, call the list method, assert the decoded row has no `input` field (or that the statement text does not contain `SELECT *` through a statement-text test hook).
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the projections.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-core-repos -p phoenix-storage-work-repos -p phoenix-storage-company-repos --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `perf(storage): project list reads instead of SELECT *`.

---

## Track F - Concurrency safety (P1)

### Task F1: Optimistic locking for workflow run updates

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/workflow_repository.rs:290-357, 457, 529, 584`
- Test: same file

**Interfaces:**
- Produces: `UPDATE ... WHERE id = $id AND owner_id = $owner AND version = $expected RETURN AFTER` inside `SurrealEngine::transaction_with_retry`; an empty result maps to a retryable conflict (`SurrealError::Transaction`), and the retry re-reads.

- [ ] **Step 1: Write the failing test** `fn concurrent_run_updates_never_lose_a_field()`: two tasks read the same run, each updates a different field through the repository, assert both fields survive (retry on conflict).
- [ ] **Step 2: Run it and verify it fails** (last writer wins today).
- [ ] **Step 3: Implement** the guarded update.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-work-repos --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(workflow): guard run updates with an optimistic version`.

### Task F2: Atomic group-event sequence and legacy-claim transaction

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs:1382-1400` (`append_group_event`)
- Modify: `crates/platform/storage/phoenix-storage-governance-repos/src/repositories/identity.rs:544-577` (`claim_legacy_rows`)

**Interfaces:**
- Produces: `append_group_event` computes the next `order_num` inside one transaction with a uniqueness-guarded insert (`UNIQUE` index on `(group_id, order_num)` or `UPSERT ... SET order_num += 1`); `claim_legacy_rows` runs its nine updates in one `transaction_with_retry` and rolls back all on failure.

- [ ] **Step 1: Write the failing tests** `fn concurrent_group_events_never_share_a_sequence()` (spawn 8 appends, assert 8 distinct sequences) and `fn a_failed_legacy_claim_rolls_back_every_table()`.
- [ ] **Step 2: Run them and verify they fail.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them and verify they pass.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-memory-graph -p phoenix-storage-governance-repos --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(storage): make group event sequencing and legacy owner claims atomic`.

### Task F3: Guarded `patch_bot`

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-swarm-repos/src/repositories/bot_repository.rs:467-610`

**Interfaces:**
- Produces: the patch applies only when `version = $expected` (read inside the same `transaction_with_retry`), returning a conflict error otherwise.

- [ ] **Step 1: Write the failing test** `fn concurrent_bot_patches_do_not_drop_fields()`.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-swarm-repos --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `fix(bots): apply patches against an expected version`.

---

## Track G - Error handling (P2)

### Task G1: One typed storage-error helper

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/repositories/common.rs`
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/error.rs` (expose `pub fn kind(&self) -> &'static str` and `pub fn is_conflict(&self) -> bool`)
- Modify: ~30 repository files replacing `PhoenixError::Storage(error.to_string())`

**Interfaces:**
- Produces: `pub fn storage_error(error: SurrealError) -> PhoenixError` that keeps the kind (`"query: ..."`), and `SurrealError::is_conflict()` used instead of `error.to_string().contains("conflict")` (`proactive_repository.rs:2061`, `conversation.rs:475`, `group_graph_repository.rs:1470-1477`).

- [ ] **Step 1: Write the failing test** `fn conflict_detection_is_typed_not_string_based()` and `fn storage_errors_keep_their_kind()`.
- [ ] **Step 2: Run them and verify they fail.**
- [ ] **Step 3: Implement** the helper and replace the call sites crate by crate (one commit per crate if the diff is large).
- [ ] **Step 4: Run them and verify they pass.**
- [ ] **Step 5: Run belonging gates** - `cargo clippy -p phoenix-storage-contracts -p phoenix-surreal-engine --all-targets -j 1 -- -D warnings`.
- [ ] **Step 6: Commit** - `refactor(storage): keep the SurrealDB error kind and detect conflicts by type`.

### Task G2: Remove `unreachable!` from retry loops

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs:2068`
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:1195`
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/batch_repository.rs:339`
- Modify: `crates/platform/storage/phoenix-storage-misc-repos/src/repositories/job_repository.rs:259`

- [ ] **Step 1: Write the failing test** (one per crate) `fn an_exhausted_retry_returns_an_error_instead_of_panicking()`.
- [ ] **Step 2: Run and verify it fails** (panic).
- [ ] **Step 3: Implement**: return `SurrealError::Transaction("retry budget exhausted for ...")` with the operation name.
- [ ] **Step 4: Run and verify it passes.**
- [ ] **Step 5: Commit** - `fix(storage): return errors instead of panicking when retries are exhausted`.

### Task G3: Remove swallowed writes

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-facade/src/compat/store/ops_channels.rs:728`
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/peer_repository.rs:93, 100`
- Modify: `crates/platform/storage/phoenix-storage-continuity/src/continuity/identity.rs:152-155`

- [ ] **Step 1: Write the failing tests** `fn a_failed_company_doc_save_is_returned_to_the_caller()`, `fn revoking_a_peer_pairing_propagates_failures()`, `fn identity_link_failures_are_not_discarded()`.
- [ ] **Step 2: Run and verify they fail.**
- [ ] **Step 3: Implement** propagation (or an explicit `tracing::warn!` + documented best-effort only where the contract is genuinely best-effort - then the test asserts the warning path).
- [ ] **Step 4: Run and verify they pass.**
- [ ] **Step 5: Commit** - `fix(storage): stop discarding persistence failures`.

---

## Track H - Schema hygiene (P2)

### Task H1: Remove unused computed fields

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0116_remove_unused_computed_fields.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`

**Interfaces:**
- Produces: `REMOVE FIELD IF EXISTS is_currently_valid ON memory_item; REMOVE FIELD IF EXISTS live_recency ON memory_item; REMOVE FIELD IF EXISTS evidence_count ON project_decision;` - the three fields are read by no query (`rg` proves it), yet each costs work on every write.

- [ ] **Step 1: Write the failing test** `fn no_query_reads_a_computed_field_the_schema_does_not_define()` in the schema tests: assert the three names appear nowhere in `crates/**/src` except the historical migration and the new removal.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the migration + statement-count bump.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `perf(schema): drop computed fields no query reads`.

### Task H2: One source for the SurrealDB version

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-surrealdb/src/lib.rs:97` (remove `ENGINE_VERSION`)
- Modify: `crates/hosts/phoenix-cli/src/cognitive/memory.rs:60`

- [ ] **Step 1: Write the failing test** `fn the_engine_version_is_never_a_second_literal()`: assert `phoenix_config::versions::surrealdb_version()` is what the CLI prints (factor the message into a pure `fn status_line(version: &str, ns: &str, db: &str) -> String` and test it), and that no source literal `"4.0.0"` remains.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the replacement with `phoenix_config::versions::surrealdb_version()`.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `fix(cli): report the pinned SurrealDB version instead of a stale literal`.

### Task H3: Remove dead `diskann_cache_size_mb`

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs:127, 142`
- Modify: `phoenix.toml.example` if the key is documented there

- [ ] **Step 1: Prove it is dead** - `rg diskann_cache_size_mb` returns only the field and its default (already verified 2026-12-12).
- [ ] **Step 2: Remove** the field and default; run `cargo check -p phoenix-surreal-engine -j 1` to catch consumers.
- [ ] **Step 3: Commit** - `chore(config): remove an unread database setting`.

### Task H4: Remove dead Local-endpoint branches and stale embedded wording

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:2182-2255` (`is_retryable`, `is_lock_contention`, `describe_connect_error`)

**Interfaces:**
- Produces: `reject_local_client` is the only Local handling; retry classification and error descriptions match on `Remote` only, with wording that never claims an embedded datastore.

- [ ] **Step 1: Write the failing test** `fn local_endpoints_are_refused_with_the_external_server_guidance()` asserting the exact message for a Local endpoint and that no message contains "embedded".
- [ ] **Step 2: Run it and verify it fails** (the message today mentions "embedded datastore"/"embedded SurrealKV engine").
- [ ] **Step 3: Implement** the simplification.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `refactor(engine): remove embedded-datastore remnants from the client`.

---

## Track I - Tests and QA (P0/P1)

### Task I1: Register, fix or delete the orphaned storage test targets

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml` ([[test]] entries)
- Modify/Delete: the 37 unregistered files under `tests/crates/phoenix-storage-surrealdb/`
- Modify/Delete: `tests/crates/phoenix-api/surreal_*.rs` (21) and `tests/crates/phoenix-orchestrator/surreal_*.rs` (2)

**Interfaces:**
- Produces: every test file is either referenced by a Cargo target or deleted; no file stays in the tree uncompiled.

- [ ] **Step 1: Triage.** Run `cargo check --workspace --all-targets -j 1` after temporarily registering all 37 (one `[[test]]` entry each) and record which compile and pass the DB-backed run through the wrapper.
- [ ] **Step 2: Delete or fix.**
  - Files that fail because of removed APIs (e.g. `tests/crates/phoenix-api/surreal_projects.rs:15` uses the old `Store::new(path)` contract): port them to the current `Store`/`SurrealRepositories` API when they cover a live repository, otherwise delete with the reason in the commit message.
  - Keep only tests that run green through `Run-IsolatedDbTests.ps1`.
- [ ] **Step 3: Write the meta test** `fn every_test_file_is_registered()` (a small script in `scripts/` or a build-time check) asserting every `tests/**/*.rs` appears as a Cargo `[[test]]` path.
- [ ] **Step 4: Run** `cargo check --workspace --all-targets -j 1` and the wrapper over `-p phoenix-storage-surrealdb`.
- [ ] **Step 5: Commit** - `test(storage): register or remove every orphaned Surreal test target`.

### Task I2: Run DB tests in CI through the isolated wrapper

**Files:**
- Modify: `.github/workflows/production-verification.yml:120-210`

**Interfaces:**
- Produces: SurrealDB install/readiness steps run *before* the nextest step; the DB-backed test command is wrapped by `powershell/tests/Run-IsolatedDbTests.ps1` (Windows runner) or exports `PHOENIX_TEST_SURREAL_ENDPOINT` from the installed server on non-Windows runners.

- [ ] **Step 1: Reproduce the current failure locally** - note that nextest runs before the server exists (read `production-verification.yml:128` vs `:147-203`).
- [ ] **Step 2: Reorder and wrap** the steps; keep every existing gate and its flags intact.
- [ ] **Step 3: Verify** with `act` if available, otherwise by a dry-run script that asserts the step order in YAML (`fn db_tests_run_after_the_server_is_ready()` style node test in `scripts/verification-runner.test.mjs`).
- [ ] **Step 4: Commit** - `ci: run SurrealDB-backed tests against an isolated store`.

### Task I3: Test-store hygiene

**Files:**
- Modify: `powershell/tests/Run-IsolatedDbTests.ps1`, `powershell/tests/TestStore.ps1`

**Interfaces:**
- Produces: the wrapper removes `test_*` databases in namespace `phoenix_test` left by earlier runs before starting (age-bounded, never touches other namespaces), and tests call `remove_database` in their teardown where the engine handle allows it.

- [ ] **Step 1: Write the failing test** `tests/qa-gates/gate_self_test.ps1` case: a fake `phoenix_test` database directory is cleaned by the wrapper, a `phoenix` database is not.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the cleanup.
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `test(qa): reclaim isolated test databases between runs`.

### Task I4: Validate Rust-embedded SurrealQL

**Files:**
- Create: `scripts/qa/validate-rust-surrealql.mjs`
- Create: `powershell/qa/rust-surrealql-allowlist.json`
- Modify: `powershell/qa/gates/check-surrealql.ps1`

**Interfaces:**
- Produces: the script extracts string literals passed to `query`/`query_with`/`execute`/`execute_with` from `crates/**/*.rs` (the `surrealdb-audit.mjs` masking logic is reused), runs `surreal validate --json` on each complete statement, and fails on any invalid statement not in the allowlist (allowlist entries carry the reason - dynamic fragments and legacy queries).

- [ ] **Step 1: Write the failing test** `scripts/qa/validate-rust-surrealql.test.mjs`: a fixture with one valid and one invalid embedded statement fails; with the invalid one allowlisted it passes.
- [ ] **Step 2: Run it and verify it fails.**
- [ ] **Step 3: Implement** the extractor + gate wiring; seed the allowlist from the first run's findings (each entry reviewed).
- [ ] **Step 4: Run it and verify it passes** (the gate must not flag the whole corpus as dynamic).
- [ ] **Step 5: Commit** - `feat(qa): validate SurrealQL embedded in Rust sources`.

### Task I5: Negative-path tests for the uncovered repositories

**Files:**
- Create: `tests/crates/phoenix-storage-surrealdb/worktree.rs` (and register it)
- Create: `tests/crates/phoenix-storage-surrealdb/war_room.rs`
- Create: `tests/crates/phoenix-storage-surrealdb/session_snapshot.rs`
- Create: `tests/crates/phoenix-storage-surrealdb/delegation.rs`
- Create: `tests/crates/phoenix-storage-surrealdb/unification.rs`

**Interfaces:**
- Produces: at least one happy path and one error path per repository (cross-owner read refused, duplicate unique key rejected, missing record returns `None` not an error).

- [ ] **Step 1: Write the first failing test** `fn a_worktree_change_cannot_be_read_by_another_owner()`.
- [ ] **Step 2: Run it and verify it fails** (or documents the current behavior if the gap is a missing owner filter - then it becomes a fix in the same task).
- [ ] **Step 3: Implement or fix.**
- [ ] **Step 4: Run it and verify it passes.**
- [ ] **Step 5: Commit** - `test(storage): cover worktree, war room, snapshot, delegation and unification repositories`.

---

## Self-Review

**Spec coverage:** every High/Medium finding from the 2026-12-12 analysis maps to a task: owner-blind groups (A1), plugin schema authority (A2-A3), embedded-memory tests (A4), silent plugin losses (A5), attachments (A6), restore activation (B1), backup counts (B2), live fan-out (C1-C2), backfill classification (D1), record-key lookups (E1), pagination (E2), N+1 (E3-E4), projections (E5), lost updates (F1-F3), error flattening (G1), retry panics (G2), swallowed writes (G3), dead computed fields (H1), stale version (H2), dead config (H3), embedded remnants (H4), unregistered tests (I1), CI DB tests (I2), test-store accumulation (I3), unvalidated embedded SurrealQL (I4), missing negative tests (I5). The SurrealKit CI gate stays blocked (no check-capable release) and is intentionally not a task; revisit when `surrealkit check` ships.

**Type consistency:** shared names used across tasks: `SurrealEngine::open_isolated`, `SurrealConfig::isolated_for_tests` (exists), `SurrealEngine::db()`, `SurrealError::kind()/is_conflict()` (G1, used by F tasks), `SharedTableLiveHub::start_for_owner` (C1 consumed by C2), `statements_executed()` counter (introduced in E3, reused by E4). Every task that needs a helper declares it in its own `Interfaces` block or consumes it from the named earlier task.

**Review Focus mapping:** (1) concurrent writes → F1/F3; (2) cross-owner leak → A1/C1/I5; (3) restart mid-operation → C1/F1; (4) partial multi-step persistence → A5/D1; (5) growing tables → E2/E5.

## Execution Handoff

Plan saved to `docs/superpowers/plans/2026-12-12-surrealdb-layer-improvements.md`. Recommended execution: start with Track A (P0), one track per branch, running the full gate matrix before each merge. Choose subagent-driven execution for the P0 tracks (fresh reviewer per task) and native execution for the P2 tracks.
