# Run Lease Heartbeats for In-Flight Run Recovery

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Stop the supervisor's periodic recovery pass from settling runs that a live Phoenix process is still executing, by giving each executing run a renewable lease that recovery must see expired before it may act.

**Architecture:** Add `lease_owner`/`lease_expires` columns to the `run` table (same shape as the existing `task` lease), expose claim/renew/release through the typed `RunRepository`, teach `recover_in_flight_runs_for_owner` to skip runs with a live lease (both when listing candidates and inside the settling transaction), and hold a `RunLeaseGuard` around every `AgentRunner::run_loop` execution so the executor renews its lease while it is alive and stops renewing when it is gone.

**Tech Stack:** Rust 2021, SurrealDB 4.1.0 over WebSocket (external server only), tokio, `surrealdb::types::SurrealValue`, Phoenix's own migration runner.

**Spec:** This plan implements the fix for the live incident observed in this session: `phoenix exec` answered successfully but exited 1 with `internal error; see server logs for the correlation id`. The persisted trail showed `run.recovered {from: running, to: paused, reason: "process stopped during a resumable root chat run"}` written by the supervisor's periodic recovery pass while the exec process was alive, after which the client's finalization failed against the paused state. `crates/platform/storage/phoenix-storage-core-repos/src/repositories/resume.rs::classify_interrupted_run` checks resume shape/evidence but never whether the run's executor is still alive; runs have no lease while tasks do (`lease_owner`/`lease_expires` in migration `0004_core.surql`).

## Global Constraints

- External SurrealDB only. Never add embedded storage, `mem://`, or local-file datastore endpoints (root `AGENTS.md`).
- DB-backed tests run only through `powershell/tests/Run-IsolatedDbTests.ps1` (isolated store on 127.0.0.1:18000), never against the live store.
- One Cargo command at a time with `-j 1` and `CARGO_TARGET_DIR=C:\phx-t` (root `AGENTS.md`).
- No `#[allow]`/`#[expect]`, no `unwrap`/`expect` in production paths, no weakened tests. Clippy runs at `-D warnings` for touched crates.
- `phoenix.toml`, `.env`, `operator.toml` are read-only: propose patches, never edit.
- Preserve unrelated uncommitted work in the tree (`git status --short` currently shows edits in phoenix-config/lib.rs, evolution, computer-use, phoenix-tools, provider-formats, process.rs).
- Append-only migrations: never edit an applied migration; add `0123`.

## Review Focus

- A run executing while the supervisor's recovery pass runs: the run must survive untouched even when the sweep fires mid-model-call. (Task 3 test `a_run_with_a_live_lease_is_not_recovered`.)
- A run whose process died: recovery must still settle it (pause/fail/cancel) once the lease expires, exactly as before. (Task 3 test `a_run_is_recovered_after_its_lease_expires`.)
- A paused run resumed within the old lease's TTL: the resuming process must be able to take the lease over (the state machine proves the old executor stopped). (Task 2 test `claiming_takes_over_a_stale_lease`.)
- A lease renewal that races the run's own state transition to a terminal state: renewal must report "no longer leased" and stop quietly, never resurrect or settle anything. (Task 2 test `renewing_requires_the_lease_owner`, Task 4 test in `run_lease.rs`.)
- The settling transaction racing another actor that renewed or completed the run between classification and write: the in-transaction re-read must skip, not overwrite. (Task 3 step reusing the existing `PersistedState` re-check.)

---

### Task 1: Migration `0123_run_lease`

**Files:**
- Create: `crates/platform/storage/phoenix-storage-schema/migrations/0123_run_lease.surql`
- Modify: `crates/platform/storage/phoenix-storage-schema/src/migrations.rs` (append one `MigrationFile` after version 122 at line 473)

**Interfaces:**
- Produces: schema fields `run.lease_owner: option<string>` and `run.lease_expires: option<datetime>`, index `idx_run_lease_expires`.

- [ ] **Step 1: Write the migration file**

```surql
-- Phoenix schema migration: 0123_run_lease.surql
-- Marks the process that is executing an in-flight run so the supervisor's
-- periodic recovery pass never settles a run whose executor is still alive.
-- Mirrors the task lease (0004_core.surql): the executor claims the lease,
-- renews it while running, and recovery may only settle a run whose lease is
-- absent or expired. Both fields are optional so every existing run row and
-- every run written by an older binary stays valid.
-- @phoenix-statement

    DEFINE FIELD IF NOT EXISTS lease_owner ON TABLE run TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS lease_expires ON TABLE run TYPE option<datetime>;
    DEFINE INDEX IF NOT EXISTS idx_run_lease_expires ON TABLE run FIELDS lease_expires;
```

- [ ] **Step 2: Register the migration**

In `MIGRATION_FILES`, after the version-122 entry:

```rust
    MigrationFile { version: 123, name: "0123_run_lease", content: include_str!("../migrations/0123_run_lease.surql"), kind: MigrationKind::Base },
```

- [ ] **Step 3: Verify the schema crate still passes**

Run: `cargo test -p phoenix-storage-schema -j 1`
Expected: exit 0, all tests pass (the statement splitter and revision tests derive from `MIGRATION_FILES`, so nothing hardcodes the old count).

---

### Task 2: Lease claim/renew/release through `RunRepository`

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-contracts/src/contracts/run_repository.rs` (after `recover_in_flight_runs`, line 9)
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs` (new methods next to `recover_all_in_flight_runs`, line 2648; tests in the `mod tests` at the bottom)
- Modify: `crates/platform/storage/phoenix-storage-work-repos/src/repositories/run_repository.rs` (impl block at line 170, after `recover_in_flight_runs`)

**Interfaces:**
- Consumes: schema from Task 1.
- Produces (trait, exact signatures):

```rust
    /// Claims the executor lease for an in-flight run. `Ok(false)` means the
    /// run is not in a claimable state or the write matched nothing.
    async fn claim_run_lease(
        &self,
        id: RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> Result<bool>;
    /// Extends a lease this owner still holds. `Ok(false)` means the lease is
    /// no longer ours (the run settled or another executor took over).
    async fn renew_run_lease(
        &self,
        id: RunId,
        lease_owner: &str,
        ttl: std::time::Duration,
    ) -> Result<bool>;
    /// Clears the lease only when `lease_owner` still holds it.
    async fn release_run_lease(&self, id: RunId, lease_owner: &str) -> Result<()>;
```

- Produces (core store):

```rust
    pub async fn claim_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str, ttl: Duration,
    ) -> SurrealResult<bool>;
    pub async fn renew_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str, ttl: Duration,
    ) -> SurrealResult<bool>;
    pub async fn release_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str,
    ) -> SurrealResult<()>;
```

- [ ] **Step 1: Write the failing storage tests**

In `core.rs` `mod tests` (near `interrupted_run_recovery_works_from_the_projected_list`, line 6038), using `SurrealEngine::open_isolated()` and the existing `RunRecord` seeding helper pattern:

```rust
    #[tokio::test]
    async fn claiming_a_run_lease_marks_only_an_in_flight_run() {
        // seed a "running" run via start_run; claim with ttl 300s -> Ok(true);
        // a second claim by another owner takes over (single executor invariant);
        // transition the run to "completed" -> claim returns Ok(false).
    }

    #[tokio::test]
    async fn renewing_requires_the_lease_owner() {
        // claim as "worker-a", renew as "worker-b" -> Ok(false);
        // renew as "worker-a" -> Ok(true) and lease_expires increased.
    }

    #[tokio::test]
    async fn releasing_clears_only_the_owners_lease() {
        // claim as "worker-a"; release as "worker-b" leaves the fields set;
        // release as "worker-a" clears both fields.
    }
```

Each test reads the row back with a dedicated query such as
`SELECT lease_owner, lease_expires FROM $id;` into a local
`#[derive(SurrealValue)] struct LeaseRow { lease_owner: Option<String>, lease_expires: Option<Datetime> }`.

- [ ] **Step 2: Run them to verify they fail**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-core-repos --lib run_lease -j 1"`
Expected: FAIL to compile (`claim_run_lease_for_owner` not found); the test filter must match the three tests once implemented.

- [ ] **Step 3: Implement the core methods**

Next to the task-lease code, following its bind style (`Datetime::from(chrono::Utc::now() + chrono::Duration::seconds(...))`):

```rust
    pub async fn claim_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str, ttl: Duration,
    ) -> SurrealResult<bool> {
        // UPDATE $id SET lease_owner = $lease, lease_expires = $until
        // WHERE owner_id = $owner AND state NOT IN ['completed','failed','cancelled']
        // RETURN AFTER;
        // Takeover is safe: the run state machine rejects running -> running,
        // so only the process that transitioned the run into running executes it.
    }

    pub async fn renew_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str, ttl: Duration,
    ) -> SurrealResult<bool> {
        // UPDATE $id SET lease_expires = $until
        // WHERE owner_id = $owner AND lease_owner = $lease
        //   AND state NOT IN ['completed','failed','cancelled']
        // RETURN AFTER;
    }

    pub async fn release_run_lease_for_owner(
        &self, record_id: &str, owner_id: &str, lease_owner: &str,
    ) -> SurrealResult<()> {
        // UPDATE $id SET lease_owner = NONE, lease_expires = NONE
        // WHERE owner_id = $owner AND lease_owner = $lease RETURN NONE;
    }
```

Each returns `Ok(!rows.is_empty())` for claim/renew (decode `Vec<RunRecord>` or a minimal projection), and `.check()` errors are mapped with context like the surrounding code does.

- [ ] **Step 4: Implement the trait methods**

- `run_repository.rs` (work-repos): delegate to `self.core.claim_run_lease_for_owner(&id.to_string(), &self.owner_id, lease_owner, ttl).await.map_err(storage_error)` etc.
- `run_repository.rs` (contracts): add the three signatures with doc comments as shown.
- Check the facade still compiles; add compat delegates in `phoenix-storage-facade/src/compat/store/threads_runs.rs` only if a facade caller needs them (none does today - skip otherwise).

- [ ] **Step 5: Run the tests to verify they pass**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-core-repos --lib run_lease -j 1"`
Expected: PASS, 3 tests matched and passed (assert the count in the output, not just "ok").

- [ ] **Step 6: Check the touched crates**

Run: `cargo check -p phoenix-storage-core-repos -p phoenix-storage-work-repos -p phoenix-storage-contracts -j 1`
Expected: exit 0, no new warnings.

---

### Task 3: Recovery must honor the lease

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-core-repos/src/repositories/core.rs:2689-2809` (`recover_in_flight_runs_for_owner`)
- Test: same file, `mod tests` (next to Task 2's tests)

**Interfaces:**
- Consumes: Task 1 fields, Task 2 `claim_run_lease_for_owner`.
- Produces: unchanged public signature of `recover_in_flight_runs_for_owner`; new behavior only.

- [ ] **Step 1: Write the failing recovery tests**

```rust
    #[tokio::test]
    async fn a_run_with_a_live_lease_is_not_recovered() {
        // seed "running" run, claim lease ttl 300s,
        // recover_in_flight_runs_for_owner(OWNER) -> summary total 0,
        // run state is still "running".
    }

    #[tokio::test]
    async fn a_run_is_recovered_after_its_lease_expires() {
        // seed "running" run, claim lease ttl 300s, then force expiry with
        // engine.execute("UPDATE $id SET lease_expires = time::now() - 1s;", ...),
        // recover -> summary.failed == 1, state "failed",
        // lease_owner and lease_expires are NONE afterwards.
    }
```

- [ ] **Step 2: Run them to verify they fail**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-core-repos --lib a_run_ -j 1"`
Expected: `a_run_with_a_live_lease_is_not_recovered` FAILS (the run is settled despite the live lease).

- [ ] **Step 3: Add the lease filter to the candidate query**

Line 2692 becomes:

```sql
SELECT * FROM run WHERE owner_id = $owner
  AND state NOT IN ['completed','failed','cancelled','paused']
  AND (lease_expires = NONE OR lease_expires <= time::now())
ORDER BY created_at ASC;
```

- [ ] **Step 4: Re-check the lease inside the settling transaction**

`PersistedState` gains `leased: Option<bool>` and the re-read at lines 2752-2763 becomes:

```sql
SELECT state, (lease_expires != NONE AND lease_expires > time::now()) AS leased
FROM $run WHERE owner_id = $owner LIMIT 1;
```

Skip the decision when `current.first()` has `leased == Some(true)` in addition to the existing state-mismatch skip.

- [ ] **Step 5: Clear the lease when settling**

In the settle `UPDATE` (line 2766) add `lease_owner = NONE, lease_expires = NONE`.

- [ ] **Step 6: Run the full recovery tests**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-core-repos --lib recover -j 1"`
Expected: PASS, including the pre-existing `interrupted_run_recovery_works_from_the_projected_list` and the two new tests (assert the matched/passed counts).

---

### Task 4: `RunLeaseGuard` in the agent executor

**Files:**
- Create: `crates/plugins/agents/phoenix-agent/src/run_lease.rs`
- Modify: `crates/plugins/agents/phoenix-agent/src/lib.rs` (module declaration near the other `mod`s, claim at the top of `run_loop` line 7216, explicit releases in the three callers at lines 5874-5910, 6270-6300 and 7090-7120 after their finalization)
- Test: `#[cfg(test)] mod tests` inside `run_lease.rs`

**Interfaces:**
- Consumes: `RunRepository::claim_run_lease/renew_run_lease/release_run_lease` (Task 2).
- Produces:

```rust
/// How long an executor's lease stays valid without a renewal. Must exceed the
/// longest model call (operator timeout_ms default 120s) plus a contended
/// renewal write (engine query timeout 30s) with margin.
pub(crate) const RUN_LEASE_TTL: std::time::Duration = std::time::Duration::from_secs(300);
/// Renewal cadence: three renewals fit inside one TTL.
pub(crate) const RUN_LEASE_RENEW_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) struct RunLeaseGuard { /* cancel token + join handle */ }

impl RunLeaseGuard {
    /// Claims the lease and starts renewing it in the background. A claim
    /// failure is logged, never fatal: recovery falls back to the old
    /// behavior for that run.
    pub(crate) async fn acquire(
        runs: std::sync::Arc<dyn phoenix_storage_surrealdb::RunRepository>,
        run_id: phoenix_core::RunId,
    ) -> Self;
    /// Stops renewal and clears the lease. Call only after the run settled.
    pub(crate) async fn release(self);
}
```

- One process-wide owner id: `static RUN_LEASE_OWNER: std::sync::OnceLock<String>`, set to `format!("phoenix-{}-{}", std::process::id(), uuid::Uuid::now_v7())`.

- [ ] **Step 1: Write the failing agent tests**

In `run_lease.rs` `mod tests`, using `phoenix_storage_surrealdb::SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)` like `lib.rs` tests:

```rust
    #[tokio::test]
    async fn acquiring_sets_the_lease_and_release_clears_it() { /* acquire -> row has lease_owner == Some(owner), lease_expires > now; release().await -> both NONE */ }

    #[tokio::test]
    async fn the_renewal_task_extends_a_live_lease() { /* acquire_with(ttl 60s, renew 50ms) -> read lease_expires, sleep 300ms, read again -> strictly greater; release */ }
```

`acquire` delegates to a `pub(crate) async fn acquire_with(runs, run_id, ttl, renew_interval)` so the tests do not wait on the production constants.

- [ ] **Step 2: Run them to verify they fail**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-agent --lib run_lease -j 1"`
Expected: FAIL to compile (`RunLeaseGuard` not found).

- [ ] **Step 3: Implement the guard**

- `acquire_with`: call `claim_run_lease`; on error or `false`, `tracing::warn!` and return a guard with no renewal task.
- Renewal task: loop over `tokio::select!` on `cancel.cancelled()` and `tokio::time::sleep(renew_interval)`; on tick call `renew_run_lease`; `Ok(true)` continue, `Ok(false)` break, `Err` warn and continue (TTL margin absorbs a transient failure).
- `Drop`: cancel the token only. Do **not** release from `Drop`: the caller releases explicitly after finalizing the run state, so the lease covers the gap between `run_loop` returning and the terminal write. If a caller forgets, the lease expires after the TTL and the run is recovered as before.
- `release(self)`: cancel, await the task, and clear the lease with `release_run_lease` (best effort with a warn).

- [ ] **Step 4: Wire the guard into the executor**

At the top of `run_loop`:

```rust
let run_lease = RunLeaseGuard::acquire(self.runs(), run_id).await;
```

and at the end of each of the three callers, after the run has been settled (completed/failed/cancelled/paused), call `run_lease.release().await;`. In `run_loop` itself the guard drops when the function returns.

- [ ] **Step 5: Run the agent tests**

Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-agent --lib interrupted_ -j 1"` then the same for `run_lease`.
Expected: PASS; `interrupted_` still 5/5 as recorded in the handoff, `run_lease` 2/2.

- [ ] **Step 6: Clippy the touched crates**

Run: `cargo clippy -p phoenix-agent -p phoenix-storage-core-repos -p phoenix-storage-work-repos -p phoenix-storage-contracts -j 1 -- -D warnings`
Expected: exit 0.

---

### Task 5: Rebuild, verify live, restart the service

**Files:** none (verification only).

- [ ] **Step 1: Build the CLI**

Run: `cargo build -p phoenix-cli -j 1` (binary lands in `C:\phx-t\debug\phoenix.exe`).

- [ ] **Step 2: Prove the original scenario no longer reproduces**

Run: `C:\phx-t\debug\phoenix.exe exec -m default-chat "Reply with exactly the word PONG and nothing else."; "exec exit=$LASTEXITCODE"`
Expected: the answer prints and `exec exit=0`. Then query the run row (`SELECT record_id, state FROM run ORDER BY created_at DESC LIMIT 1;`) and `run_event` for the new run: no `run.recovered` event, final state `completed`.

- [ ] **Step 3: Restart the always-on service with the new binary**

Run: `C:\phx-t\debug\phoenix.exe service restart` then `C:\phx-t\debug\phoenix.exe service status`.
Note: the first start of the new binary applies pending migrations 0119-0123 to the production store (append-only DDL from reviewed files in the tree); confirm the preflight reports `pending=0` afterwards.
Expected: `state: running`, `health: healthy`.

- [ ] **Step 4: Final doctor**

Run: `C:\phx-t\debug\phoenix.exe doctor`
Expected: `service.state` ok; overall no `fail` lines (the two pre-existing warnings - catalogue network read and auth disabled - may remain).
