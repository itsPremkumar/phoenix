# SurrealDB Full-Potential Program Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Bring Phoenix's SurrealDB usage to its full potential: one external-server-only data path, a verified and indexed schema, advanced query features (vector, full-text, graph, live, views) used deliberately, complete CLI/SurrealKit validation gates, and a test matrix that proves each of those claims against a real isolated SurrealDB.

**Architecture:** Phoenix keeps one external SurrealDB server (`ws://127.0.0.1:8000` via `PHOENIX_SURREAL_ENDPOINT`, test store on `127.0.0.1:18000`). The Rust client (`surrealdb = "=4.0.1"`, `protocol-ws` + `rustls`) talks to it through `phoenix-surreal-engine`; the append-only migration runner in `phoenix-storage-schema` is the only schema authority; repositories in the `phoenix-storage-*` crates own queries. No embedded engine, `mem://` datastore or second migration authority is ever introduced.

**Tech Stack:** Rust 1.99.1 workspace, SurrealDB 4.0.1 server + client, SurrealQL, SurrealKit (static analysis only), `surreal` CLI (`validate`, `is-ready`, `export`/`import`, `version`), `surqlfmt`, tokio, tracing.

**Spec:** This plan implements the direction in the user request "implement SurrealDB full potential", constrained by `AGENTS.md`, `phoenix-surrealdb` skill, and the existing audits: `docs/consolidation/audits/surrealdb-query-patterns.md` (2026-12-06), `docs/consolidation/audits/surrealdb-index-audit.md`, `docs/consolidation/DUPLICATION-REGISTER.md`, `docs/DUPLICATION_FULL_AUDIT_REPORT.md`.

## Global Constraints

- External server only. Never add or enable `kv-mem`, `kv-surrealkv`, `embedded-db`, `mem://`, or any local-file datastore to a manifest or code path. The Rust client SDK is fine; an embedded storage engine is not.
- `surrealdb` stays pinned to `=4.0.1`; server and client versions must match `config/versions.json`. Do not bump versions to make a test pass.
- Migrations are append-only. Never edit an applied `.surql` file; add a new numbered migration.
- The Phoenix migration runner (checksums + `schema_version` ledger + drift verification) is the only schema authority. SurrealKit may run `check`; never `sync`, `rollout`, `baseline` or `seed` as a second authority.
- No lint suppression: no new `#[allow]`/`#![allow]`/`#[expect]`, no `RUSTFLAGS=-A`, no `-Awarnings`.
- No `unwrap`/`expect`/`panic!` in non-test code; no weakened or deleted tests.
- Every DB-backed test runs against the isolated external store from `powershell/tests/Run-IsolatedDbTests.ps1` (port 18000, `%TEMP%\phoenix-test-store`), never the live store.
- Gates run one Cargo command at a time with `CARGO_TARGET_DIR=C:\phx-t -j 1`; report the exact command and exit code.
- Report secrets never appear in logs, errors, or test output. `phoenix.toml`, `.env`, `operator.toml` are read-only.

## Review Focus

Uncovered inputs/failure modes most likely to bite, each pinned by a task below: a test asking for an in-memory store when no embedded engine is compiled (Task 1); a query whose filter is not index-backed after a schema change (Task 8); a dropped LIVE SELECT that keeps running server-side (Task 12); an owner-scoped read returning another owner's rows (Task 15); a migration that backfills data without an attestation (Task 6); a backup that restores but does not match row counts (Task 18).

---

## Decisions taken (correct them if you disagree)

1. **One test topology.** All DB tests use the external isolated store. `SurrealEndpoint::Memory` and embedded `Local` client connections are removed from the client path; the CLI-managed sidecar keeps using `surrealkv://` *as an external server datastore argument*, which is allowed.
2. **Phases, not one mega-PR.** This document is the program plan; phases 0-1 are executable now, phases 2-6 each become their own plan after phase 0 lands. Execution order is 0 → 1 → 2 → 5 → 3 → 4 → 6.
3. **SurrealKit is a checker, not a migrator.** Adopt `surrealkit check` and its declarative test runner; reject `sync`/`rollout` per AGENTS.md.
4. **Advanced features are adopted only with a test.** No `DEFINE ACCESS`/`DEFINE API`/`DEFINE BUCKET` unless a product requirement appears; record why in the decision log (Task 20).

---

## Phase 0 - Baseline reconciliation and test infrastructure

### Task 1: Make the external isolated store the only DB test path

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-facade/src/runtime.rs:210-213` (`open_in_memory`)
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:496-502` (`open_in_memory`)
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs:122-192` (`SurrealEndpoint::Memory`, `as_url`)
- Test: `crates/platform/storage/phoenix-storage-facade/src/runtime.rs` `mod tests`; all `open_in_memory` call sites (60+ across `crates/**` and `tests/integration/**`)

**Interfaces:**
- Produces: `SurrealRepositories::open_isolated(owner_id) -> SurrealResult<Self>` (new) which reads `PHOENIX_TEST_SURREAL_ENDPOINT` and fails closed with an actionable error when it is unset; `open_in_memory` is deleted, not deprecated.
- Consumes: `SurrealConfig::from_settings` / `SurrealEndpoint::from_environment`.

- [ ] **Step 1: Prove the current path is broken.** Write `memory_endpoint_requires_an_embedded_engine` asserting `SurrealEngine::open_in_memory()` returns `Err` under the pinned feature set (no `kv-mem`), and `isolated_open_requires_an_endpoint` asserting the new helper errors mentioning `PHOENIX_TEST_SURREAL_ENDPOINT` when unset.
- [ ] **Step 2: Run it.** `powershell.exe -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-facade memory_endpoint_requires_an_embedded_engine -j 1"` with `CARGO_TARGET_DIR=C:\phx-t`. Expected: FAIL (today `open_in_memory` is used, not rejected).
- [ ] **Step 3: Implement.** Add `open_isolated`; map every `open_in_memory` call site mechanically (`rg "open_in_memory"`); delete the Memory variant, `open_in_memory`, and their tests that only covered the embedded path. Keep `SurrealEndpoint::Local` only where the CLI supervises the external server process.
- [ ] **Step 4: Re-run.** Same command. Expected: PASS; `rg "open_in_memory"` returns nothing.
- [ ] **Step 5: Commit.** `git add -A; git commit -m "test(storage): use the isolated external SurrealDB store only"`.

### Task 2: Wire the dead DB integration test files

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml` (`[[test]]` targets)
- Inspect: `tests/integration/phoenix-storage-surrealdb/*.rs` (16 files, currently referenced by no test target)

**Interfaces:**
- Produces: one `[[test]]` per integration file (or a single harness module that includes them) so `cargo test -p phoenix-storage-surrealdb` compiles and runs them.

- [ ] **Step 1: Inventory.** `rg -n "path = " crates/platform/storage/phoenix-storage-surrealdb/Cargo.toml` shows only `tests/crates/...`; confirm no target references `tests/integration/phoenix-storage-surrealdb`.
- [ ] **Step 2: Add the failing target.** Wire `task_dispatch.rs` first with a `[[test]] name = "task_dispatch" path = "../../../../tests/integration/phoenix-storage-surrealdb/task_dispatch.rs"`.
- [ ] **Step 3: Run.** `powershell.exe -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-surrealdb --test task_dispatch -j 1"` with `CARGO_TARGET_DIR=C:\phx-t`. Expected: FAIL, proving the file was previously unchecked (record the exact failure).
- [ ] **Step 4: Repair and wire the rest.** Fix compile/runtime failures by updating tests to the current API, never by deleting assertions. Repeat for each file; delete a file only if its subject no longer exists, and say which.
- [ ] **Step 5: Commit.**

### Task 3: Remove blanket lint suppressions in storage crates

**Files (8 crate-level allows):** `phoenix-storage-continuity/src/lib.rs:4`, `phoenix-storage-continuity/src/continuity/mod.rs:1`, `phoenix-storage-memory-graph/src/lib.rs:5`, `phoenix-storage-contracts/src/lib.rs:6`, `phoenix-storage-misc-repos/src/lib.rs:4`, `phoenix-storage-facade/src/lib.rs:4`, `phoenix-storage-persistence/src/lib.rs:4`, `phoenix-storage-persistence/src/persistence/mod.rs:11`

- [ ] **Step 1: Baseline.** `rg -n "#!\[allow" crates/platform/storage` must print exactly those 8 lines; save the count.
- [ ] **Step 2: Remove one crate's allow at a time** and let the compiler enumerate what it hid: `cargo check -p <crate> -j 1` with `CARGO_TARGET_DIR=C:\phx-t`.
- [ ] **Step 3: Fix the causes** (delete dead items, use imports, rename `_`-prefixed unused vars) - never re-add an allow.
- [ ] **Step 4: Verify.** `rg -n "#!\[allow" crates/platform/storage` returns nothing; `cargo clippy -p <crate> --all-targets -j 1 -- -D warnings` exits 0.
- [ ] **Step 5: Commit per crate.**

### Task 4: Remove the library `expect`

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/capability_ledger.rs:44-69` (`validate_collection`)
- Test: same file's test module

- [ ] **Step 1: Write the failing test** `empty_collection_is_rejected_before_the_first_char` asserting `validate_collection("")` is `Err(Invalid(_))` and `validate_collection("a")` is `Ok(())`.
- [ ] **Step 2: Run.** `cargo clippy -p phoenix-storage-contracts -j 1 -- -D warnings` with `CARGO_TARGET_DIR=C:\phx-t`. Expected: FAIL on `expect_used` at `capability_ledger.rs:54`, proving the lint catches the panic path before the fix.
- [ ] **Step 3: Implement without the panic:** replace `let first = chars.next().expect(...)` with `let Some(first) = chars.next() else { return Err(PhoenixError::Invalid("collection must not be empty".into())) };` (or restructure to `collection.chars().next().is_some_and(...)`).
- [ ] **Step 4: Re-run** the test and `cargo clippy -p phoenix-storage-contracts --all-targets -j 1 -- -D warnings`. Expected: exit 0.
- [ ] **Step 5: Commit.**

---

## Phase 1 - Schema and migration hardening

### Task 5: CLI validation gates for every `.surql`

**Files:**
- Create: `powershell/qa/gates/check-surrealql.ps1`
- Modify: `.github/` CI workflow that runs the QA gates

- [ ] **Step 1: Write the gate script** that fails when `surreal validate <file>` or `npx @surrealdb/surql-fmt --check <file>` fails for any of the 104 files in `crates/platform/storage/phoenix-storage-schema/migrations/*.surql`, and when `surreal version` does not match `config/versions.json`.
- [ ] **Step 2: Run it before fixing anything.** `powershell -NoProfile -File powershell/qa/gates/check-surrealql.ps1`. Expected: FAIL with the first offending file and exit code 1 (a filter that matches nothing counts as failure, never as a pass).
- [ ] **Step 3: Fix the findings** only by reformatting/reordering within files - never edit applied DDL semantics. If a real syntax error exists in an applied file, add a new migration instead of editing it.
- [ ] **Step 4: Re-run until exit 0**, then wire it into CI.
- [ ] **Step 5: Commit.**

### Task 6: Move boot-time repairs into the migration ledger

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:590-637` (`apply_schema` calling `migrate_memory_fact_schemafull` and `repair_memory_defaults`), `:904-912` (`repair_memory_defaults`), `:1112-1152` (`migrate_memory_fact_schemafull`)
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0105_memory_fact_schemafull.surql`, `0106_memory_item_defaults.surql`

- [ ] **Step 1: Write the failing test** `boot_does_not_mutate_schema_outside_the_ledger` asserting that after `apply_schema`, every table mutation is recorded in `schema_version` (no `REMOVE TABLE`/`UPDATE memory_item` runs when the ledger is already at latest).
- [ ] **Step 2: Run** against the isolated store. Expected: FAIL.
- [ ] **Step 3: Implement** the repairs as append-only migrations guarded by the same preconditions (empty schemaless `memory_fact` may be removed; defaults only fill `NONE`), with the attestation pattern used by 0026-0029 if they touch data. Delete the Rust repair functions.
- [ ] **Step 4: Re-run the isolated suite plus** `cargo test -p phoenix-storage-schema -j 1`. Expected: PASS.
- [ ] **Step 5: Commit.**

### Task 7: Index hygiene migration

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0107_index_cleanup.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs` (`MIGRATION_FILES`)
- Test: `phoenix-storage-schema/src/migrations.rs` unit test pinning 0107 is embedded and checksummed

- [ ] **Step 1: Verify with EXPLAIN first.** Against the isolated store, run `EXPLAIN` for every query that uses `run_event_run` and `usage_record_owner_created_v2`; record that the surviving UNIQUE/`_v2` index is chosen in each plan.
- [ ] **Step 2: Write the failing pin test** `index_cleanup_migration_is_embedded` expecting version 107.
- [ ] **Step 3: Run.** Expected: FAIL (not embedded).
- [ ] **Step 4: Implement** `0107_index_cleanup.surql` with `REMOVE INDEX IF EXISTS run_event_run ON run_event; REMOVE INDEX IF EXISTS usage_record_owner_created ON usage_record;` (remove the redundant copy proven unused) and register the file. Only drop an index EXPLAIN proved redundant; otherwise keep it and note why.
- [ ] **Step 5: Re-run** the pin test and the isolated query suite. Expected: PASS.
- [ ] **Step 6: Commit.**

### Task 8: Missing-index batch from the fresh audit

**Files:**
- Create: `.../migrations/0108_index_gap_fill.surql`
- Modify: `.../src/migrations.rs`
- Test: `docs/consolidation/audits/surrealdb-index-audit.md` rows updated with "after" status

- [ ] **Step 1: Re-run the audit method** (query filter fields vs `DEFINE INDEX`) over the current tree and list gaps not covered by 0104.
- [ ] **Step 2: For each candidate, prove the current plan is a full scan:** `EXPLAIN <query>;` against the isolated store with seeded rows; save the plan text in the audit doc.
- [ ] **Step 3: Add `DEFINE INDEX IF NOT EXISTS` statements only for plans that show a Scan.**
- [ ] **Step 4: Re-run EXPLAIN and confirm the index appears; run the isolated suite.**
- [ ] **Step 5: Commit.**

### Task 9: EXPLAIN regression tests for the hot queries

**Files:**
- Create: `tests/integration/phoenix-storage-surrealdb/explain_plans.rs` (wired as a test target per Task 2)
- Test: helper `assert_uses_index(engine, query, params, index_name)`

- [ ] **Step 1: Write the failing test** for the top 10 queries from `surrealdb-query-patterns.md` (run list, thread list, message by thread, task claim, usage rollup, memory recall, audit cursor, proactive inbox, agent message inbox, graph lookup), asserting the EXPLAIN output contains the expected index name.
- [ ] **Step 2: Run against the isolated store.** Expected: FAIL for every query still scanning.
- [ ] **Step 3: Fix each by adding the index (new migration) or rewriting the filter order/fields (repository task in Phase 2).**
- [ ] **Step 4: Re-run.** Expected: PASS for all 10, with the plan text attached to the PR.
- [ ] **Step 5: Commit.**

---

## Phase 2 - Query layer remediation

Source of truth: `docs/consolidation/audits/surrealdb-query-patterns.md` (423 `SELECT *` sites, 231 without `LIMIT`, 20 N+1 loops, ≥25 unpaginated list paths, 36 `BEGIN TRANSACTION` sites, 80 `count()` sites).

### Task 10: Pagination and bounded reads

**Files:** the unbounded list paths named in the audit, starting with `phoenix-storage-core-repos/src/repositories/core.rs:1672`, `phoenix-storage-work-repos/src/repositories/task_repository.rs`, `phoenix-storage-memory-graph/src/repositories/group_graph_repository.rs:636,1027,1066`.

- [ ] **Step 1: Write the failing test** `list_queries_never_return_unbounded_rows` using a seeded owner with 200 rows and a page size of 50: every list API returns ≤ 50 and a cursor that retrieves the next page exactly once.
- [ ] **Step 2: Run against the isolated store.** Expected: FAIL on at least one path returning 200.
- [ ] **Step 3: Implement cursor pagination** (`WHERE record_id > $cursor ORDER BY record_id LIMIT $limit`) - not `START`/`OFFSET`, which still scans. Keep existing response shapes; add the cursor as an optional field.
- [ ] **Step 4: Re-run + the full isolated suite.** Expected: PASS.
- [ ] **Step 5: Commit per repository.**

### Task 11: N+1 elimination in the claim and recovery loops

**Files:** `phoenix-storage-core-repos/src/repositories/core.rs:939-1040` (claim loop, 14 queries/candidate), `:2080-2166` (run recovery, 6 queries/run), `phoenix-storage-company-repos/src/repositories/conversation.rs:586-625` (thread fork, one transaction per message).

- [ ] **Step 1: Write a counting test** that wraps the engine and asserts the number of statements issued for N=64 candidates is bounded (e.g. ≤ 10), not 14·N. Add a thread-fork test asserting one transaction for a 100-message fork.
- [ ] **Step 2: Run.** Expected: FAIL with the measured counts printed.
- [ ] **Step 3: Implement** batched prefetch (`WHERE id IN $ids`, `GROUP BY` aggregates before the loop) and keep only the claim UPDATE inside the transaction, per the audit's suggested SurrealQL.
- [ ] **Step 4: Re-run + concurrency test** (two claimants racing for the same task; exactly one wins).
- [ ] **Step 5: Commit.**

### Task 12: LIVE SELECT lifecycle

**Files:** `crates/platform/storage/phoenix-storage-live/src/live_hub.rs`, `changefeed.rs`

- [ ] **Step 1: Write the failing test** `dropping_a_subscription_kills_the_live_query`: open a live subscription against the isolated store, count active live queries via `INFO FOR DB` (or kill by UUID and observe), drop the subscription, then write a row and assert no event is delivered/queued.
- [ ] **Step 2: Run.** Expected: FAIL - `Drop` only aborts the task and nothing sends `KILL` (`rg "KILL" phoenix-storage-live` is empty today).
- [ ] **Step 3: Implement** storing the live-select UUID and issuing `KILL $uuid` on drop (or closing the dedicated connection), plus reconnect/backoff when the stream ends unexpectedly.
- [ ] **Step 4: Re-run + the hub fan-out tests.** Expected: PASS.
- [ ] **Step 5: Commit.**

### Task 13: Transactions for multi-step mutations

**Files:** the audit's 36 `BEGIN TRANSACTION` sites and the 2 `SELECT`s issued after `COMMIT`; start with `phoenix-storage-core-repos/src/repositories/core.rs` blind `UPDATE $id CONTENT` writes.

- [ ] **Step 1: Write the failing test** `a_failed_step_rolls_back_the_whole_mutation` for one repository method that today writes record + edge + audit without a transaction: force the third step to fail and assert the first two are absent.
- [ ] **Step 2: Run.** Expected: FAIL (partial rows remain).
- [ ] **Step 3: Implement** with `transaction_with_retry`, moving the post-commit reads back inside.
- [ ] **Step 4: Re-run + conflict retry test.** Expected: PASS.
- [ ] **Step 5: Commit per repository.**

### Task 14: Query safety and error hygiene

**Files:** `phoenix-surreal-engine/src/connection/mod.rs:1186-1295` (`query`/`query_with`/`execute_with` error text)

- [ ] **Step 1: Write the failing test** `query_errors_do_not_echo_statement_values`: run an invalid statement carrying a sentinel literal, assert the error string does not contain the sentinel (only a statement kind/hash).
- [ ] **Step 2: Run.** Expected: FAIL (today the statement is appended to the error).
- [ ] **Step 3: Implement** redaction: log the statement at DEBUG locally, return `SurrealError::Query` with the server error and a short statement fingerprint. Audit `format!` query construction and replace value interpolation with binds.
- [ ] **Step 4: Re-run.** Expected: PASS.
- [ ] **Step 5: Commit.**

---

## Phase 3 - Advanced feature adoption (each feature earns a test)

### Task 15: Permissions negative tests
- [ ] Write cross-owner tests: owner `alice` queries every owner-scoped table and gets zero rows belonging to `bob`; a record-access or table permission regression fails the test. Run against the isolated store with two owners. Fix any table that leaks by correcting 0099 or a new permission migration.

### Task 16: Full-text search verification
- [ ] Pin every analyzer (`0104`-era definitions) with a test: tokenizer/filter behavior on English, code, and CJK samples; assert `SEARCH` scoring is monotonic and that a search query chooses the SEARCH index in EXPLAIN. Fix analyzer drift with a new migration.

### Task 17: Vector search quality and tuning
- [ ] Seed a deterministic 1,000-vector fixture, run KNN with `EF=40` and `EF=17`, and assert recall@10 ≥ 0.95 / ≥ 0.85 respectively against brute-force distance. Document when HNSW vs DISKANN is chosen (both exist in the schema) and tune `EFC`/`M` from the measured curve, not by guesswork.

### Task 18: Backup/restore drill as an automated test
- [ ] Run `write_backup` → restore into a new isolated database → `verify_row_counts` + checksum attestation on the isolated store; assert the restored counts equal the manifest and a corrupted snapshot fails verification. This makes the existing backup code's attestation path continuously proven.

### Task 19: Graph and view features
- [ ] Add a test proving graph traversal (`->edge->node`) returns the same rows as the current manual join for one graph repository. Pilot one `DEFINE TABLE ... AS SELECT` read model only if a measured query is faster through it; otherwise record "rejected: no measured benefit" in the decision log.

### Task 20: Decision log for unused SurrealDB features
- [ ] Write `docs/superpowers/specs/2026-12-07-surrealdb-feature-decisions.md` covering `DEFINE ACCESS`, `DEFINE API`, `DEFINE BUCKET`, `DEFINE CONFIG`, `DEFINE MODULE`, `DEFINE SEQUENCE`, views, and changefeeds: adopt / defer / reject with a one-line reason tied to Phoenix's architecture (e.g. "DEFINE ACCESS: rejected - authentication is owned by Phoenix's plugin host, not SurrealDB").

---

## Phase 4 - Observability and operations

### Task 21: Query latency and slow-query telemetry
- [ ] Wrap every engine query with a tracing span carrying statement kind (never values), record a latency histogram per repository, and emit a slow-query warning above a typed threshold from `SurrealConfig`. Test: a deliberately slow statement emits exactly one warning with no statement text.

### Task 22: Typed connection configuration
- [ ] Add timeout/pool/retry settings to `SurrealConfig` (currently retries are constants in `connection/mod.rs:1564-1567` and `SURREAL_*` env vars are forwarded wholesale at `:1600-1614`). Test: each setting is read from config, has a documented default, and an invalid value fails closed.

### Task 23: Retention/prune verification
- [ ] Test `prune_expired` against the isolated store: rows older than the window are deleted up to `max_per_table`, newer rows and other owners are untouched, and the report counts match. Then schedule it and expose its report as a metric.

---

## Phase 5 - Validation matrix and CI

### Task 24: The full gate list
- [ ] `powershell -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test --workspace --all-targets -j 1"` (CARGO_TARGET_DIR=C:\phx-t)
- [ ] `cargo clippy --workspace --all-targets -j 1 -- -D warnings`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -j 1`
- [ ] `powershell -NoProfile -File powershell/qa/gates/check-surrealql.ps1` (surreal validate + surqlfmt + version pin)
- [ ] `surrealkit check` (static analysis only) against the schema project
- [ ] `cargo check -p phoenix-cli --no-default-features -j 1`
- [ ] Record every command and exit code in the PR; a skipped gate is reported as unverified, never as green.

---

## Execution order and split

1. **Now:** Phase 0 (Tasks 1-4) - unblocks every later test.
2. **Then:** Phase 1 (Tasks 5-9) - schema truth and plan-based indexes.
3. **Then:** Phase 2 (Tasks 10-14) - query remediation.
4. **Then:** Phase 5 gate list, then Phases 3, 4, 6 (Tasks 15-20, 21-23, 24) as separate plans.

Each phase ends with a runnable, reviewable deliverable and can be executed by a fresh subagent without this conversation.
