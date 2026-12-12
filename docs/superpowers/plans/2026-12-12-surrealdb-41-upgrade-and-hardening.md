# SurrealDB 4.1 Upgrade and Layer Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Move Phoenix to SurrealDB 4.1.0 (client and server) and close the correctness, isolation, concurrency, performance and test-coverage gaps found across the SurrealDB layer, without weakening any existing gate.

**Architecture:** Track 0 performs the version upgrade and re-validates the datastore contract. Tracks A-I are the nine hardening tracks from `2026-12-12-surrealdb-layer-improvements.md` (this plan supersedes it and adds the 4.1-specific deltas). Track J records the 4.1 features that are deliberately deferred or rejected, each with a trigger. Every DB-backed task ends with an isolated-store test run, not a source claim.

**Tech Stack:** Rust 1.99.1 (pinned), SurrealDB 4.1.0 client/server (external service only), SurrealQL migrations, PowerShell QA gates, GitHub Actions.

**Spec:** `docs/consolidation/audits/surrealdb-query-patterns.md`, `docs/consolidation/audits/surrealdb-index-audit.md`, `docs/consolidation/audits/surrealkit-static-analysis-2026-12-09.md`, `docs/superpowers/specs/2026-12-07-surrealdb-feature-decisions.md`, and the 4.1.0 release notes (`https://surrealdb.com/releases/4.1.md`).

## Global Constraints

- External SurrealDB only. Never add `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://` or a local-file datastore to any manifest, feature or test. DB-backed tests run only through `powershell/tests/Run-IsolatedDbTests.ps1` (isolated namespace `phoenix_test` on the service at `PHOENIX_TEST_SURREAL_ENDPOINT`, never the live store).
- One version source: `config/versions.json` plus the workspace pin in `Cargo.toml`. Any task that touches a version updates both and adds the consistency test (Task I7).
- Migrations are append-only: never edit an applied file. Next free version is `0114`; each DDL task takes the next number and bumps `migration_statement_counts_are_stable` in `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`.
- No lint suppression, no `unsafe`, no `unwrap`/`expect`/`panic!`/`unreachable!` in production code, no disabled tests, no weakened assertions (root `AGENTS.md`, Phoenix Guard).
- Gates run one Cargo command at a time with `-j 1` and `$env:CARGO_TARGET_DIR = 'C:\phx-t'`:
  - `cargo check --workspace --all-targets -j 1`
  - `cargo rustc --workspace --all-targets -j 1 -- -D warnings`
  - `cargo clippy --workspace --all-targets -j 1 -- -D warnings`
  - `$env:RUSTDOCFLAGS='-D warnings'; cargo doc --workspace --no-deps -j 1`
  - `cargo check -p phoenix-cli --no-default-features -j 1`
  - DB tests: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "<cargo test command> -j 1"`
- Every DB-backed test opens its own isolated database (`SurrealEngine::open_isolated()` / `SurrealConfig::isolated_for_tests()`); never hardcode namespace/database `phoenix`/`phoenix` in a test.
- Commit per task with Conventional Commits on `main` (the user's explicit instruction for this plan); run `cargo fmt` before every commit.

## Review Focus

Failure modes a user could plausibly hit that the audits imply but no single task covers on its own (each is pinned by a test in the task named in parentheses):

1. A 4.0-written backup is restored into a 4.1 server, or the reverse, and rows are silently lost because the export format changed (`format 3` zstd chunks by default in 4.1) - (Task 0.4, B3).
2. Two processes write the same row concurrently and the later writer silently drops the earlier writer's fields (F1, F3, F4).
3. A second owner's rows leak into a first owner's reads, updates or deletes (A1, C1).
4. The datastore restarts mid-stream or mid-transaction: a live subscription dies silently, or a commit succeeds but is reported as failed (C1, C3, F1 retry classification).
5. A multi-step persistence operation fails halfway (hydrate then flush, migration then ledger) and in-memory state is later written back as if complete (A5, D1).

---

## Track 0 - Upgrade to SurrealDB 4.1.0 (P0, in progress)

### Task 0.1: Bump every version pin

**Files:**
- Modify: `Cargo.toml:477`, `config/versions.json`, `CONTRIBUTING.md:12`, `.agents/skills/phoenix-surrealdb/SKILL.md:19`, `PHOENIX_BOTTLENECKS.md:73,199`, `Cargo.lock`.

**Interfaces:**
- Produces: `surrealdb = "=4.1.0"` in the workspace; `config/versions.json` `"surrealdb": "4.1.0"`.

- [x] Step 1: Edit the five pins and run `cargo update -p surrealdb --precise 4.1.0`.
- [x] Step 2: Install the server: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/entrypoints/install-surrealdb.ps1` (reads `versions.json`; installed `db@4.1.0`).
- [ ] Step 3: Run `cargo metadata --no-deps -j 1` and assert `surrealdb` resolves to 4.1.0.
- [ ] Step 4: Commit - `chore(deps): upgrade SurrealDB client and server to 4.1.0`.

### Task 0.2: Compile the workspace against the 4.1 client

**Files:**
- Modify: whatever the compiler reports (expected: `phoenix-surreal-engine`, `phoenix-storage-*`).

**Interfaces:**
- Consumes: the 4.1 SDK (`surrealdb::types::{Value, RecordId, SurrealValue}`, `opt::{Config, WebsocketConfig, auth::Root}`).
- Produces: a workspace that compiles with `=4.1.0` and no behavior change.

- [ ] Step 1: `cargo check -p phoenix-surreal-engine --all-targets -j 1`. Record the exact error list.
- [ ] Step 2: Fix each error at its cause (no `#[allow]`, no version downgrade, no feature exclusion). Re-check after each fix.
- [ ] Step 3: `cargo check --workspace --all-targets -j 1` and `cargo check -p phoenix-cli --no-default-features -j 1`.
- [ ] Step 4: Commit - `fix(engine): adapt the SurrealDB client to 4.1`.

### Task 0.3: Re-validate the migration corpus on 4.1

**Files:**
- Read: `crates/platform/storage/phoenix-storage-schema/migrations/**`, `powershell/qa/gates/qa-surrealql-validate.ps1`, `powershell/qa/surrealql-validate-allowlist.json`.

**Interfaces:**
- Produces: a statement that the 43-file corpus applies on 4.1, or a new append-only migration repairing what 4.1 rejects.

- [ ] Step 1: `surreal validate` every migration with the 4.1 CLI; compare against the allowlist (two applied files are known-legacy under 4.0.1 - re-check whether 4.1 accepts them).
- [ ] Step 2: Replay the full boot set into a fresh isolated namespace via the wrapper and assert `schema_version` holds every applied version.
- [ ] Step 3: If 4.1 refuses a statement from an applied migration, do **not** edit it: add a new migration that repairs the state and record it in the allowlist with the reason.
- [ ] Step 4: Commit - `test(schema): validate the migration corpus against SurrealDB 4.1`.

### Task 0.4: Verify backup and restore across 4.1

**Files:**
- Read: `crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs`, `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:752-805`.

**Interfaces:**
- Consumes: `SurrealEngine::export_database` / `import_database` over the HTTP backup connection.
- Produces: a tested statement about 4.0->4.1 and 4.1->4.1 backup compatibility.

- [ ] Step 1: Write `fn a_41_backup_round_trips_into_a_fresh_41_database()` (isolated store: seed rows, export, import into a new database, compare counts).
- [ ] Step 2: Verify whether the SDK `export()` path is affected by the 4.1 keyspace-export change (`format 3` zstd chunks by default; `SURREAL_KVEXPORT_COMPRESSION=none` yields format 1). If it is, pin the format explicitly in `export_database` and document it.
- [ ] Step 3: Run the existing backup/restore integration tests through the wrapper.
- [ ] Step 4: Commit - `test(backup): prove the 4.1 export/import round trip`.

### Task 0.5: Verify the 4.1 WebSocket pong deadline

**Files:**
- Read: `phoenix-surreal-engine/src/connection/mod.rs` (`open_url`, `websocket_max_message_bytes`), `phoenix-storage-live/src/live_hub.rs`.

**Interfaces:**
- Produces: evidence that an idle Phoenix connection and a long-lived LIVE query survive the 4.1 server's ping policy (3 missed pongs at 5 s closes with 1008), or a documented server-side setting.

- [ ] Step 1: Open the engine, idle for > 30 s, then run a query; assert it succeeds.
- [ ] Step 2: Open a LIVE subscription, wait through one ping cycle without writes, write a row, assert the event arrives.
- [Step 3]: If the SDK does not answer pings, record the operator guidance (`SURREAL_WEBSOCKET_MAX_MISSED_PONGS`) in the 4.1 upgrade note instead of changing the client.
- [ ] Step 4: Commit - `test(engine): keep an idle 4.1 websocket and live query usable`.

### Task 0.6: Re-run the isolated DB test suite on 4.1

- [ ] Step 1: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-surreal-engine -p phoenix-storage-surrealdb -j 1"`.
- [ ] Step 2: Record the exact pass/fail counts and commit - `test(storage): run the DB suite against SurrealDB 4.1`.

---

## Track A - Data isolation and correctness (P0)

### Task A1: Owner-scope group reads and mutations

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs` (`message_owner` ~375; `save_group` ~186; `update_group` ~654; `set_group_project` ~682; `delete_group` ~709), `crates/plugins/work/phoenix-messages/src/storage/surrealdb.rs` (`update_group` ~196, `delete_group` ~380).
- Test: the repository's `#[cfg(test)]` DB-backed module.

**Interfaces:**
- Consumes: `SurrealEngine::query_with(&str, Vec<Param>)`, `self.owner_id`.
- Produces: unchanged public signatures; every read/update/delete scoped by `owner_id = $owner`; `save_group` refuses to overwrite another owner's row.

- [ ] Step 1: Write the failing test `fn update_and_delete_never_touch_another_owners_group()` (seed one group per owner; assert owner-a's update/set_project/delete are no-ops on owner-b's row and owner-b still reads its original name).
- [ ] Step 2: Run it through the wrapper and verify it FAILS.
- [ ] Step 3: Implement the owner-scoped statements (record the conflict as a typed error inside one transaction).
- [ ] Step 4: Run it and verify it PASSES.
- [ ] Step 5: Gate: `cargo clippy -p phoenix-storage-memory-graph -p phoenix-messages --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `fix(storage): scope group reads and mutations to the owner`.

### Task A2: Central schema for subagent tables

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0114_subagent_tables.surql`.
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`, `crates/plugins/delegation/phoenix-subagents/src/surreal_store.rs:44-61`.

**Interfaces:**
- Produces: `phoenix_subagent_run`, `phoenix_subagent_event`, `phoenix_subagent_event_cursor` defined in the central ledger with `PERMISSIONS NONE`; the plugin's `migrate()` keeps only the version check.

- [ ] Step 1: Write `fn subagent_tables_come_from_the_central_migration_set()` (`INFO FOR DB` after `open_isolated`; then call `migrate()` and assert nothing changed).
- [ ] Step 2: Verify it FAILS before the migration exists.
- [ ] Step 3: Write the DDL from `SubagentRunRecord`/`SubagentEvent`, append as `0114`, bump the statement-count test, reduce `migrate()`.
- [ ] Step 4: Verify it PASSES.
- [ ] Step 5: Gate: `cargo test -p phoenix-storage-schema --lib -j 1` and `cargo clippy -p phoenix-subagents -p phoenix-storage-schema --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `feat(schema): move subagent tables into the central migration ledger`.

### Task A3: Central schema for swarm tables

Same shape as A2 for the `phoenix_swarm_*` tables and indexes in `crates/plugins/delegation/phoenix-swarm/src/storage/surrealdb.rs` (`migrate` ~103-162); migration `0115`.

### Task A4: Replace embedded-memory test connections in subagents (done in working tree)

**Files:**
- Modify: `phoenix-subagents/src/surreal_store.rs` test helper, `phoenix-subagents/src/plugin.rs:214-231`, `phoenix-subagents/Cargo.toml` (`[dev-dependencies] phoenix-surreal-engine`).

- [x] Step 1: Use `SurrealEngine::open_isolated()` + `SurrealSubagentStore::from_primary_database(engine.db().clone())`; no `connect("memory")` remains.
- [ ] Step 2: Run `cargo test -p phoenix-subagents --features surreal -j 1` through the wrapper and verify every test passes against the external isolated store.
- [ ] Step 3: Commit - `test(subagents): use the isolated external store instead of an embedded engine`.

### Task A5: Fail-loud plugin stores

**Files:**
- Modify: `crates/plugins/work/phoenix-company/src/storage/surrealdb.rs:44-79`, `phoenix-projects/src/storage/surrealdb.rs:50-107`, `phoenix-kanban/src/storage/surrealdb.rs:198-202,377-398`.

**Interfaces:**
- Produces: `hydrate` returns `Result<(), StorageError>` and sets its flag only on success; flushes and `list_events` propagate errors.

- [ ] Step 1: Write `fn hydrate_failure_does_not_mark_the_store_hydrated()`, `fn partial_project_migration_is_retried_on_the_next_hydrate()`, `fn event_flush_and_list_propagate_datastore_errors()`.
- [ ] Step 2: Verify they FAIL.
- [ ] Step 3: Propagate with `?`; set flags after success; no empty-data fallback on a failed read.
- [ ] Step 4: Verify they PASS.
- [ ] Step 5: Gate: `cargo clippy -p phoenix-company -p phoenix-projects -p phoenix-kanban --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `fix(plugins): stop swallowing SurrealDB errors in the company, project and kanban stores`.

### Task A6: Attachment store error propagation

**Files:**
- Modify: `phoenix-storage-attachments/src/attachment_store/surreal_store.rs:69-77,113-125,188-201`.

**Interfaces:**
- Produces: `from_engine(..) -> Result<Self, _>`; `upload` returns bucket write errors; `resolve` errors when a referenced bucket object is missing (never empty bytes).

- [ ] Step 1: Write `fn resolve_errors_when_the_referenced_bucket_object_is_missing()` and `fn upload_propagates_bucket_failures()`.
- [ ] Step 2: Verify they FAIL. Step 3: Implement. Step 4: Verify they PASS.
- [ ] Step 5: Gate: `cargo clippy -p phoenix-storage-attachments --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `fix(attachments): surface bucket failures instead of returning empty files`.

---

## Track B - Backup and restore (P0/P1)

### Task B1: Resolve the unreachable `workspace restore --activate`

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/workspace/backup.rs:69-130`, `phoenix-storage-backup/src/backup/mod.rs` (`restore_backup_and_activate` ~801, `plan_active_store_switch` ~639, `switch_active_store` ~755, `verify_staged_store` ~692).

**Interfaces:**
- Produces: one documented restore story - restore into a **new database name** on the running server, then instruct a config switch; the filesystem `--activate` path is removed because it needs Local endpoints the external-only engine rejects.

- [ ] Step 1: Write `fn activate_is_refused_with_an_actionable_message_for_local_targets()`.
- [ ] Step 2: Verify it FAILS. Step 3: Remove `--activate` and the four dead functions (or orchestrate a real sidecar restart only if the CLI already owns one); document the supported path.
- [ ] Step 4: Verify it PASSES.
- [ ] Step 5: Gate: `cargo clippy -p phoenix-cli -p phoenix-storage-backup --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `fix(cli): make workspace restore's activate path honest`.

### Task B2: Consistent row counts in the backup manifest

**Files:**
- Modify: `phoenix-storage-backup/src/backup/mod.rs:257-332`.

- [ ] Step 1: Write `fn a_backup_is_never_published_with_row_counts_from_a_different_state()` (writer task racing `write_backup`; result must be a verified backup or an explicit "the datastore changed while the backup was taken" error) and the pure `fn stable_counts_require_equal_before_and_after()`.
- [ ] Step 2: Verify it FAILS. Step 3: Capture counts, export, re-capture; publish only when equal (bounded retries), else remove the partial directory and return `SurrealError::Backup`.
- [ ] Step 4: Verify it PASSES. Step 5: Gate on the crate. Step 6: Commit - `fix(backup): only publish a manifest whose row counts match the snapshot`.

### Task B3: 4.1 export format compatibility

Covered by Task 0.4; this task records the decision in the backup module docs and adds the manifest `format` field to the verification test.

---

## Track C - Realtime (P1)

### Task C1: Owner-scoped LIVE hub

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-live/src/live_hub.rs` (`open_live_query` ~160, `SharedTableLiveHub::start` ~349).

**Interfaces:**
- Produces: `pub async fn start_for_owner(engine, table, owner_id, channel_capacity) -> SurrealResult<Self>` opening `LIVE SELECT * FROM {table} WHERE owner_id = $owner;`; `start` keeps today's global behavior. `LiveScopeFilter` stays as defense in depth, never the isolation boundary.

- [ ] Step 1: Write `fn an_owner_scoped_hub_never_delivers_another_owners_rows()` with a timeout.
- [ ] Step 2: Verify it FAILS. Step 3: Implement the bound WHERE clause. Step 4: Verify it PASSES.
- [ ] Step 5: Gate: `cargo clippy -p phoenix-storage-live --all-targets -j 1 -- -D warnings`.
- [ ] Step 6: Commit - `feat(live): scope live subscriptions to the owner`.

### Task C2: One upstream subscription per table per owner

**Files:**
- Modify: `crates/plugins/proactive/phoenix-superagent/src/realtime.rs:170-240` (ticket stream ~233-237), Cargo.toml if the hub dependency is absent.

- [ ] Step 1: Write `fn two_sse_consumers_share_one_upstream_live_subscription()`.
- [ ] Step 2: Verify it FAILS. Step 3: Back the stream with the hub. Step 4: Verify it PASSES.
- [ ] Step 5: Gate on `phoenix-superagent`. Step 6: Commit - `refactor(superagent): share one live subscription per table`.

### Task C3: Always KILL the LIVE id on drop

**Files:**
- Modify: `phoenix-storage-live/src/live_hub.rs` (`Drop` path).

- [ ] Step 1: Write `fn dropping_a_hub_issues_kill_for_its_live_id()` (assert the `KILL` statement is sent; use the existing statement-text test hook).
- [ ] Step 2: Verify it FAILS. Step 3: Send `KILL $id` (best effort, logged) before aborting the task. Step 4: Verify it PASSES.
- [ ] Step 5: Commit - `fix(live): kill the server-side subscription when a hub drops`.

---

## Track D - Migration discipline (P1)

### Task D1: Classify every boot-time data group

**Files:**
- Modify: `phoenix-storage-schema/src/migrations.rs` (`DATA_BACKFILL_GROUPS` docs ~154-175, tests).

**Interfaces:**
- Produces: `const REVIEWED_BOOT_DATA_GROUPS: &[(u32, usize, &str)]` plus `fn every_boot_time_data_group_is_classified_or_reviewed()`.

- [ ] Step 1: Write the test. Step 2: Verify it FAILS (`0110` group 0 and `0111` group 1). Step 3: Add the reviewed entries with reasons and correct the module comment. Step 4: Verify it PASSES.
- [ ] Step 5: Commit - `docs(schema): record reviewed boot-time data groups and guard future ones`.

### Task D2: Retire the legacy schema bootstrap

**Files:**
- Modify: `phoenix-surreal-engine/src/connection/mod.rs:41-43,138-142,867-874`.

- [ ] Step 1: Write `fn the_legacy_schema_init_path_is_gone()` (the env var is no longer read; `apply_legacy_schema` does not exist).
- [ ] Step 2: Verify it FAILS. Step 3: Remove the path and its docs after confirming no caller sets `PHOENIX_LEGACY_SCHEMA_INIT` (`grep` the tree, CI, and deployment docs).
- [ ] Step 4: Verify it PASSES. Step 5: Commit - `refactor(engine): remove the legacy schema bootstrap`.

### Task D3: Never `USE NS` without `DB` on 4.1

**Files:**
- Modify: `phoenix-surreal-engine/src/connection/mod.rs:798-803` (`backup_connection`), any other lone `use_ns` call.

**Interfaces:**
- Produces: every connection selects namespace and database in one `USE NS ... DB ...` call; on 4.1 a lone `USE NS` no longer defines the namespace.

- [ ] Step 1: Write `fn backup_connection_selects_namespace_and_database_together()`.
- [ ] Step 2: Verify it FAILS. Step 3: Chain `use_ns(..).use_db(..)`. Step 4: Verify it PASSES.
- [ ] Step 5: Commit - `fix(engine): select namespace and database in one use call`.

---

## Track E - Query performance (P1/P2)

> Note: the per-query timeout finding is already resolved - `query_timeout_ms` (default 30 s) is wired into the SDK `Config` in `open_url` (`connection/mod.rs:2114-2121`). Task E6 only adds a regression test.

### Task E1: Record-key point reads
Use `id = type::record($table, $key)` (or `RecordId::new`) instead of `record_id = $id` filters in `core.rs` (thread ~1644, run ~2018), `memory.rs` (~20 sites), `worktree`, `agent_message`, `proactive_signal_inbox`, `kv`. Test: `fn point_reads_by_record_key_return_the_same_row_as_record_id_filters()` plus `EXPLAIN` has no `TableScan`. Gate the two crates. Commit `perf(storage): address records by their record key on hot point reads`.

### Task E2: SQL pagination
`list_*` in `scheduled_repository.rs:178-190`, `skill_repository.rs:186,299,376,420`, `worktree.rs:362,377` take `limit, offset` and emit `LIMIT $limit START $offset`; update every route caller and remove the in-memory `.take(limit)`. Test: `fn list_endpoints_bound_the_datastore_work_not_just_the_response()`. Commit `perf(api): paginate scheduled jobs, skills and worktrees in the datastore`.

### Task E3: Batch session-search summaries
`session_search.rs:50-102` becomes at most one query per table for a whole page. Test: `fn a_page_of_hits_costs_a_constant_number_of_queries()` using a statement counter on `SurrealEngine` (<= 3 for 200 hits). 4.1 note: `IN [...]` uses an index for up to 256 elements, which suits this batching. Commit `perf(search): batch session-search summaries into constant round trips`.

### Task E4: Batch the claim loop
`core.rs:939-1040`: prefetch bot/goal/swarm limits and running counts with `WHERE id IN $ids` / grouped counts before the candidate loop; keep only the claim `UPDATE` inside. Tests: `fn claiming_n_tasks_does_not_issue_per_candidate_reads()`, `fn claim_respects_bot_and_swarm_limits()`. Commit `perf(tasks): batch claim-loop reads before the candidate loop`.

### Task E5: Projection pass
List paths only (thread list, run list, message list in `core.rs`; `run_repository.rs:209,239,256,434,482`; `conversation.rs:517,542`) project exactly the DTO fields; detail reads keep `SELECT *`. Test: `fn list_queries_do_not_fetch_large_blobs()`. Commit `perf(storage): project list reads instead of SELECT *`.

### Task E6: Per-query timeout regression
Test: `fn every_query_statement_is_bounded_by_the_configured_timeout()` (assert `ConnectionTuning::default().query_timeout_ms == 30_000` and that `open_url` builds `Config` with it; a slow statement returns a timeout error, not a hang). No production change expected. Commit `test(engine): pin the query timeout on every connection`.

---

## Track F - Concurrency safety (P1)

### Task F1: Optimistic locking for workflow updates
**Files:** `phoenix-storage-work-repos/src/repositories/workflow_repository.rs:336,353,450,478,545,600`.
Produce `UPDATE ... WHERE id = $id AND owner_id = $owner AND version = $expected RETURN AFTER` inside `transaction_with_retry`; an empty result is a retryable `SurrealError::Transaction` conflict. Test: `fn concurrent_run_updates_never_lose_a_field()`. Commit `fix(workflow): guard run updates with an optimistic version`.

### Task F2: Atomic group-event sequence and legacy claim
**Files:** `group_graph_repository.rs:1382-1400`, `identity.rs:544-577`.
Compute the next `order_num` in one transaction with a uniqueness-guarded insert; run the nine legacy-claim updates in one `transaction_with_retry`. Tests: `fn concurrent_group_events_never_share_a_sequence()`, `fn a_failed_legacy_claim_rolls_back_every_table()`. Commit `fix(storage): make group event sequencing and legacy owner claims atomic`.

### Task F3: Guarded `patch_bot`
**Files:** `phoenix-storage-swarm-repos/src/repositories/bot_repository.rs:467-610`.
Apply only when `version = $expected` read in the same retried transaction. Test: `fn concurrent_bot_patches_do_not_drop_fields()`. Commit `fix(bots): apply patches against an expected version`.

### Task F4: Audit the remaining blind `UPDATE ... CONTENT`
**Files:** `proactive_repository.rs:836,1807`, `automation.rs:68`, and every `UPDATE $id CONTENT` site under `crates/platform/storage/**`.
For each, either add an owner+version guard or document why the write is last-writer-wins by design. Test: one `fn a_blind_content_update_is_guarded_or_documented()` scan test listing the approved exceptions. Commit `fix(storage): guard or justify every blind content update`.

---

## Track G - Error handling (P2)

### Task G1: Typed conflict detection
**Files:** `phoenix-surreal-engine/src/error.rs` (add `pub fn kind(&self) -> &'static str`, `pub fn is_conflict(&self) -> bool`), `phoenix-storage-contracts/src/repositories/common.rs` (`pub fn storage_error(error: SurrealError) -> PhoenixError`), then the 11 string sites: `batch_repository.rs:332`, `proactive_repository.rs:850,2061,2410,2523`, `core.rs:1188`, `job_repository.rs:248`, `superagent/src/storage/repository.rs:843,1418`, `superagent/src/durable_store.rs:98`.
Tests: `fn conflict_detection_is_typed_not_string_based()`, `fn storage_errors_keep_their_kind()`. 4.1 note: error text changed for overflow errors, which is exactly why text matching must go. Commit `refactor(storage): keep the SurrealDB error kind and detect conflicts by type`.

### Task G2: Remove `unreachable!` from retry loops
**Files:** `core.rs:1195`, `batch_repository.rs:339`, `job_repository.rs:259`, `proactive_repository.rs:2068`.
Return `SurrealError::Transaction("retry budget exhausted for <operation>")` (mapped to the crate's error type) with the operation name. Tests: `fn an_exhausted_retry_returns_an_error_instead_of_panicking()` per crate. Commit `fix(storage): return errors instead of panicking when retries are exhausted`.

### Task G3: Remove swallowed writes
**Files:** `phoenix-storage-facade/src/compat/store/ops_channels.rs:728`, `phoenix-storage-contracts/src/contracts/peer_repository.rs:93,100`, `phoenix-storage-continuity/src/continuity/identity.rs:152-155`.
Propagate, or use an explicit `tracing::warn!` where the contract is genuinely best-effort. Tests: `fn a_failed_company_doc_save_is_returned_to_the_caller()`, `fn revoking_a_peer_pairing_propagates_failures()`, `fn identity_link_failures_are_not_discarded()`. Commit `fix(storage): stop discarding persistence failures`.

---

## Track H - Schema and config hygiene (P2)

### Task H1: Drop computed fields no query reads
Create `0116_remove_unused_computed_fields.surql` with `REMOVE FIELD IF EXISTS is_currently_valid ON memory_item; REMOVE FIELD IF EXISTS live_recency ON memory_item; REMOVE FIELD IF EXISTS evidence_count ON project_decision;` (verified unread). Test: `fn no_query_reads_a_computed_field_the_schema_does_not_define()`. Commit `perf(schema): drop computed fields no query reads`.

### Task H2: One source for the engine version
Delete `ENGINE_VERSION` (`phoenix-storage-surrealdb/src/lib.rs:97`) and use `phoenix_config::versions::surrealdb_version()` in `phoenix-cli/src/cognitive/memory.rs:60`. Test: `fn the_engine_version_is_never_a_second_literal()`. Commit `fix(cli): report the pinned SurrealDB version instead of a stale literal`.

### Task H3: Remove dead `diskann_cache_size_mb`
Delete `phoenix-surreal-engine/src/config.rs:127,142` (proven unread; 4.1 makes the server's own cache defaults authoritative). `cargo check -p phoenix-surreal-engine -j 1`. Commit `chore(config): remove an unread database setting`.

### Task H4: Remove embedded-datastore remnants
Simplify `is_retryable`, `is_lock_contention`, `describe_connect_error` (`connection/mod.rs:2182-2255`): `reject_local_client` is the only Local handling; messages never claim an embedded datastore. Test: `fn local_endpoints_are_refused_with_the_external_server_guidance()` (exact message; no "embedded" in any message). Commit `refactor(engine): remove embedded-datastore remnants from the client`.

### Task H5: One analyzer definition
Remove the duplicate FULLTEXT analyzer in `phoenix-memory-letta/src/letta/schema.rs:21` and read it from the migration-owned definition. Test: `fn the_letta_analyzer_is_the_migration_owned_one()`. Commit `refactor(memory): stop duplicating the fulltext analyzer`.

### Task H6: Index the migration ledger
Create the next migration with `DEFINE INDEX IF NOT EXISTS schema_version_version ON schema_version FIELDS version UNIQUE;` (audit finding #23) - or, since `schema_version` is engine-owned bootstrap DDL, add it to `SCHEMA_VERSION_DDL` in `connection/mod.rs:69-85`. Test: `fn the_migration_ledger_has_one_row_per_version()`. Commit `perf(schema): index the migration ledger by version`.

---

## Track I - Tests and QA (P0/P1)

### Task I1: Register, fix or delete orphaned storage test targets
Register all 37 unregistered files under `tests/crates/phoenix-storage-surrealdb/` (one `[[test]]` each), triage which compile/pass through the wrapper, port tests that use removed APIs, delete the rest with the reason in the commit. Add `fn every_test_file_is_registered()`. Gate: `cargo check --workspace --all-targets -j 1` + wrapper over `-p phoenix-storage-surrealdb`. Commit `test(storage): register or remove every orphaned Surreal test target`.

### Task I2: Run DB tests in CI through the isolated wrapper
Reorder `.github/workflows/production-verification.yml:120-210` so SurrealDB install/readiness runs before nextest, and wrap the DB test step. Add `fn db_tests_run_after_the_server_is_ready()` to `scripts/verification-runner.test.mjs`. Commit `ci: run SurrealDB-backed tests against an isolated store`.

### Task I3: Test-store hygiene
`powershell/tests/Run-IsolatedDbTests.ps1` / `TestStore.ps1` remove age-bounded `test_*` databases in `phoenix_test` before a run (never other namespaces); tests call `remove_database` on teardown. Test case in `tests/qa-gates/gate_self_test.ps1`. Commit `test(qa): reclaim isolated test databases between runs`.

### Task I4: Validate Rust-embedded SurrealQL
Create `scripts/qa/validate-rust-surrealql.mjs` + `powershell/qa/rust-surrealql-allowlist.json`; wire into `powershell/qa/gates/check-surrealql.ps1`. It extracts string literals passed to `query`/`query_with`/`execute`/`execute_with`, validates complete statements with `surreal validate`, and fails on any unallowlisted invalid statement. Test: `scripts/qa/validate-rust-surrealql.test.mjs` (one valid + one invalid fixture fails; allowlisted passes). Commit `feat(qa): validate SurrealQL embedded in Rust sources`.

### Task I5: Negative-path tests for uncovered repositories
Create + register `tests/crates/phoenix-storage-surrealdb/{worktree,war_room,session_snapshot,delegation,unification}.rs`, each with a happy path, a cross-owner refusal, a duplicate unique key and a missing record returning `None`. Start with `fn a_worktree_change_cannot_be_read_by_another_owner()`. Commit `test(storage): cover worktree, war room, snapshot, delegation and unification repositories`.

### Task I6: SurrealKit gate stays blocked until a check-capable release exists
No code task. Revisit when `surrealkit check` ships; then install it in `hardcode-check.yml` and make `check-surrealkit.ps1` blocking.

### Task I7: Version-pin consistency test
**Files:** Create a test in `phoenix-config` (or `phoenix-storage-schema` if the config crate cannot read the manifest) that parses `Cargo.toml` and `config/versions.json` and asserts the `surrealdb` pin is the same token, and that no source literal `"4.0.0"`/`"4.0.1"` exists in `crates/**` except test fixtures. Test: `fn the_workspace_pin_matches_versions_json()`. Commit `test(config): keep the SurrealDB version pin in one place`.

---

## Track J - SurrealDB 4.1 feature opportunities (defer/reject with triggers)

| 4.1 feature | Decision | Reason / trigger |
|---|---|---|
| `QUANTIZER BINARY` on HNSW/DiskANN | **DEFER** | Could cut vector-search cost, but changes neighbors (recall risk). Trigger: a measured recall/latency benchmark on the isolated store showing a win over the current index. Requires `DEFINE INDEX OVERWRITE` per index. |
| Weighted graph recursion (`+weight`, `+budget`, `+limit`) | **DEFER** | Nothing in Phoenix needs cheapest-route today. Trigger: a product query that ranks paths by cost. |
| `SECURITY DEFINER` functions | **REJECT** | Needs record access; Phoenix signs in as root and owns authn. Same reason as `DEFINE ACCESS`. |
| Borrowed SDK results (`select_raw`, `SurrealDecode`, `RecordIdRef`) | **DEFER** | 8-13% fewer client CPU cycles per read; only worth it on a measured hot path. Trigger: a profile showing decode cost. |
| FULLTEXT filters in `LIVE SELECT` | **DEFER** | Only applies to a live full-text feed, which does not exist. The owner-scoped LIVE (C1) is the priority. |
| Longer `IN [...]` index lists (256) | **ADOPT (implicit)** | Backs the batching tasks E3/E4; no schema change. |
| Keyspace export `format 3` (zstd) | **VERIFY** | Task 0.4/B3: confirm the SDK export path is unaffected, or pin the format. |
| WebSocket pong deadline | **VERIFY** | Task 0.5: confirm idle connections and LIVE queries survive the 4.1 ping policy. |
| HNSW/DiskANN cache default (1/8 RAM) | **ADOPT (server-side)** | Makes the dead `diskann_cache_size_mb` setting even more clearly obsolete (H3). |

---

## Track K - Embedded SurrealQL repairs (from the I4 baseline)

The I4 gate found 17 statements that the pinned 4.1 parser rejects. Each is ratcheted in
`powershell/qa/rust-surrealql-allowlist.json`; fixing one changes its hash, so the entry is
replaced by a passing statement (the gate reports the stale entry as a note to prune).

### Task K1: `string::from(time::now())` is not a function path
**Files:** `phoenix-storage-work-repos/src/repositories/assistant_repository.rs:226`; `phoenix-storage-misc-repos/src/repositories/mcp_task_repository.rs:327,342,655,783`.
Replace with `type::string(time::now())` (or bind the timestamp as a parameter). Test: the I4 gate passes with the five allowlist entries removed. Commit `fix(storage): use type::string for timestamps in updates`.

### Task K2: Record-id keys must not interpolate a parameter
**Files:** `phoenix-storage-misc-repos/src/repositories/mod_repository.rs:136`; `phoenix-storage-evolution-repos/src/repositories/learning_repository.rs:127,243,276`; `phoenix-storage-governance-repos/src/repositories/capability_repository.rs:114,130,157`; `phoenix-storage-work-repos/src/repositories/skill_repository.rs:376`.
Replace `table:$param` with `type::record('table', $param)` (4.1 serves this form from the statement cache). Test: gate passes with the seven entries removed. Commit `fix(storage): build record keys with type::record`.

### Task K3: `VERSION` must end the statement
**Files:** `phoenix-storage-contracts/src/memory_substrate.rs:1199`; `phoenix-storage-core-repos/src/repositories/core.rs:5080`; `phoenix-storage-work-repos/src/repositories/repo.rs:2459`.
Move the `VERSION` clause after the trailing `LIMIT`/identifier (or select first and filter in a second statement). Test: gate passes with the three entries removed. Commit `fix(storage): put the VERSION clause last`.

### Task K4: `UPDATE ... ORDER BY` is not valid
**Files:** `phoenix-storage-evolution-repos/src/repositories/forgetting.rs:315`.
Select the ordered ids first, then update them with `WHERE id IN $ids`. Test: gate passes with the entry removed. Commit `fix(storage): order before updating in the forgetting path`.

---

## Track L - Feature placement (what belongs where)

Inventory of the current tree (2026-12-12): `CHANGEFEED` 423, `PERMISSIONS NONE` 484, `REFERENCE ON DELETE` 62, `FULLTEXT` 26, HNSW 19, DISKANN 9, `DEFINE FUNCTION` 8, `DEFINE EVENT` 5, `COMPUTED` 5, `DEFINE ANALYZER` 2, Rust: `UPSERT` 117, `type::record(` 142, `FETCH` 55, `EXPLAIN` 47, `BEGIN TRANSACTION` 40, `RELATE` 30, `LIVE SELECT` 23, `.live()` 6, `SHOW CHANGES` 3. `MTREE`, `DEFINE SEQUENCE`, views, `DEFINE ACCESS/API/CONFIG/EXTENSION`, `ON DUPLICATE KEY` are unused - all consistent with the recorded decisions except where noted below.

### Task L1: Tighten the three `PERMISSIONS FULL` tables
**Files:** Create the next migration after `0116` (numbers `0114`/`0115` are reserved by A2/A3, `0116` by H1): tighten `brain_file`, `brain_proposal`, `recipe_runs` (`0023_facade_operations.surql:5,7,9`) to `PERMISSIONS NONE`.
**Interfaces:** Produces: `INFO FOR TABLE` for the three tables reports `PERMISSIONS NONE`; the Rust repositories still read/write through the root connection and their owner-scoped queries.
- [ ] Step 1: Write `fn the_facade_tables_are_not_permission_full()` (isolated store: `INFO FOR DB`, assert no table carries `PERMISSIONS FULL`).
- [ ] Step 2: Verify it FAILS.
- [ ] Step 3: Write the migration (`DEFINE TABLE OVERWRITE ... PERMISSIONS NONE` restating every option, including `CHANGEFEED`, per the guardrail).
- [ ] Step 4: Verify it PASSES and the repositories' tests still pass.
- [ ] Step 5: Commit - `fix(schema): remove the last permission-full tables`.

### Task L2: Decide the attachment bucket's schema authority
**Files:** `phoenix-storage-attachments/src/bucket_store.rs:53` (the only `DEFINE BUCKET` in the tree), `docs/superpowers/specs/2026-12-07-surrealdb-feature-decisions.md`.
**Interfaces:** Produces one recorded decision - either the bucket DDL moves into the migration ledger, or the exception is documented in the decision log with a test that the plugin defines it once with an explicit permission posture.
- [ ] Step 1: Trace whether the bucket backend/path is runtime configuration (if so, a static migration cannot own it without extending the runner's variable substitution).
- [ ] Step 2: Record the decision and add `fn the_attachment_bucket_is_defined_once_with_explicit_permissions()`.
- [ ] Step 3: Commit - `docs(schema): record the attachment bucket's schema authority`.

### Task L3: Revisit only on trigger (no work now)
- `MTREE` spatial index: trigger is a first geo-filtered query (no geometry fields are queried today).
- `DEFINE SEQUENCE`: trigger is a non-tenant-visible ID that needs a monotonic counter.
- `ON DUPLICATE KEY UPDATE`: `UPSERT` already covers idempotent writes (117 uses).
- `QUANTIZER BINARY`: Track J, measured recall/latency trigger.
- Views, access, API, config, extension: rejected in the decision log; do not add.

---

## Execution Order

1. Track 0 (upgrade) - blocks everything else.
2. Track A (P0 correctness) then Track B (backup).
3. Track C (realtime) and Track F (concurrency).
4. Track E (performance) and Track D (migration discipline).
5. Track G (errors), Track H (hygiene), Track I (tests/QA).

## Self-Review

- **Spec coverage:** every High/Medium finding in the three audits and the 4.1 release notes maps to a task: upgrade (0.1-0.6), owner-blind groups (A1), plugin schema authority (A2-A3), embedded-memory tests (A4), silent plugin losses (A5), attachments (A6), restore activation (B1), backup counts (B2), export format (B3), live fan-out (C1-C2), KILL on drop (C3), backfill classification (D1), legacy bootstrap (D2), `USE NS` on 4.1 (D3), record-key reads (E1), pagination (E2), N+1 (E3-E4), projections (E5), timeout regression (E6), lost updates (F1-F4), error flattening (G1), retry panics (G2), swallowed writes (G3), dead computed fields (H1), stale version (H2), dead config (H3), embedded remnants (H4), duplicate analyzer (H5), ledger index (H6), unregistered tests (I1), CI DB tests (I2), test-store accumulation (I3), unvalidated SurrealQL (I4), missing negative tests (I5), SurrealKit blocked (I6), pin consistency (I7).
- **Type consistency:** `SurrealError::kind()/is_conflict()` (G1) are consumed by F tasks; `statements_executed()` is introduced in E3 and reused by E4; `SharedTableLiveHub::start_for_owner` (C1) is consumed by C2; `storage_error(SurrealError) -> PhoenixError` (G1) is the only error mapping. `SurrealEngine::open_isolated`, `SurrealConfig::isolated_for_tests`, `SurrealEngine::db()` already exist.
- **Review Focus mapping:** (1) backup format -> 0.4/B3; (2) concurrent writers -> F1/F3/F4; (3) cross-owner leak -> A1/C1/I5; (4) restart mid-operation -> C1/C3/F1; (5) partial persistence -> A5/D1.
