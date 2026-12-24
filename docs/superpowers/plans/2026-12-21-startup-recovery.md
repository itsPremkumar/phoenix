# Startup Recovery and Measurement Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix recover from a stopped datastore in seconds and give every later startup optimization a trustworthy measurement harness.

**Architecture:** Measure first with an isolated-store bench harness, then fix the recovery path: make the managed store resolvable under the service account, align the store task principal with the service scope, shorten the server's dead-datastore retry budget, and probe readiness faster while a server is starting. The live service is only restarted for end-to-end verification, and the production store is never a test host.

**Tech Stack:** Rust (phoenix-cli, phoenix-supervisor, phoenix-surreal-engine), PowerShell bench tooling, Windows scheduled tasks, external SurrealDB 4.1.0.

**Spec:** docs/superpowers/specs/2026-12-21-startup-performance-design.md

## Global Constraints

- External SurrealDB is the only durable store; never add embedded storage (`kv-mem`, `kv-surrealkv`, `mem://`, local-file datastore) to make anything work.
- Strict Rust gates: `cargo check --workspace --all-targets --locked -j 1`, `cargo clippy --workspace --all-targets -j 1 -- -D warnings`, rustdoc `-D warnings`, CLI `--no-default-features` check; `CARGO_TARGET_DIR=C:\phx-t`; one Cargo command at a time.
- No new `#[allow]`/`#[expect]`, no `unsafe`, no weakened or skipped tests.
- `phoenix.toml`, `.env` and `operator.toml` are operator-owned: propose patches, never edit them.
- Changes stay in a clean worktree at HEAD and are NOT committed: commits need explicit authorization (AGENTS.md). Other lanes' uncommitted work in the shared checkout is never touched.
- DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1` (isolated store on 127.0.0.1:18000). Production store `ws://127.0.0.1:8000` and `%APPDATA%\phoenix\surreal-data` are never test hosts.
- The installed service binary is replaced only after gates pass, with a backup.

## Review Focus

- Datastore down at boot: the service must come back in seconds, never crash-loop.
- A live store already on port 8000: never start a second one, never kill it, never contend for the SurrealKV lock.
- A foreign or stale SurrealDB on port 8000: never accepted as the managed store.
- User-scope vs system-scope install: store task principal must match the service scope; per-user installs must keep working.
- Bench harness mistake: if it ever points at port 8000 or the APPDATA data dir it must refuse to run.

---

### Task 1: Startup bench harness

**Files:**
- Create: `scripts/perf/startup-bench.ps1`
- Test: run it (see Step 4)

**Interfaces:**
- Consumes: `powershell/tests/TestStore.ps1` (`Start-TestStore -Port`, returned object with `Endpoint`, `Username`, `Password`, `Started`), `powershell/shared/Phoenix.Config.ps1` (`$script:TargetDir`), `powershell/shared/Phoenix.Console.ps1`.
- Produces: `.tmp/startup-bench.json` with `{ runs: [ { process_to_config_ms, phases: { "<phase>": { phase_ms, total_ms } }, ready_ms } ], medians: { ... } }`; function `Get-StartupMetrics([string[]]$Lines)` returns the per-run object. Later tasks and Plan 2/3 read this schema.

- [ ] **Step 1: Write `scripts/perf/startup-bench.ps1`**

  Parameters: `-Runs` (default 3), `-Binary` (default `"$script:TargetDir\debug\phoenix.exe"`), `-Port` (bench gateway, default 18281), `-StorePort` (default 18000), `-Keep` (leave the store running).

  Behavior:
  1. Dot-source the three shared scripts plus `TestStore.ps1`; `$store = Start-TestStore -Port $StorePort`.
  2. Guard: `if ($store.Endpoint -match ':8000($|/)' -or $store.Endpoint -match '127\.0\.0\.1:8000') { throw "the bench must never target the production store" }`.
  3. For each run: set `PHOENIX_PORT=$Port`, `PHOENIX_SURREAL_ENDPOINT=$store.Endpoint`, `PHOENIX_SURREAL_USERNAME=$store.Username`, `PHOENIX_SURREAL_PASSWORD=$store.Password`, `PHOENIX_SURREAL_NAMESPACE=phoenix_test`, `PHOENIX_SURREAL_DATABASE="test_bench_$(Get-Date -Format yyyyMMddHHmmss)_$run"`; start `$Binary serve` with stdout/stderr redirected to `.tmp/startup-bench-$run.log`; poll `http://127.0.0.1:$Port/api/ready` every 100 ms until HTTP 200 (timeout 120 s, then throw and dump the log tail); record `ready_ms`; stop the process tree.
  4. Parse each log with `Get-StartupMetrics` (strip ANSI `\x1b\[[0-9;]*m`; match `process_to_config_ms=(\d+)`, `phase="([^"]+)" phase_ms=(\d+) total_ms=(\d+) outcome="ok"`, `process_to_ready_router_ms=(\d+)`).
  5. Write the JSON to `.tmp/startup-bench.json` and print a medians table.
  6. `finally`: stop the bench process if live; stop the store unless `-Keep`.

- [ ] **Step 2: Run it against the current binary and watch it fail for the right reason if the binary is missing**

  Run: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/perf/startup-bench.ps1 -Binary C:\phx-t\debug\phoenix.exe -Runs 1`
  Expected: either a clean one-run JSON, or a clear "binary not found" error (no silent pass).

- [ ] **Step 3: Run one real measurement**

  Run the same command with the existing `C:\phx-t\debug\phoenix.exe` (built 2026-12-21 10:53).
  Expected: `.tmp/startup-bench.json` containing at least the phases `SurrealDB repositories and runtime config boot`, `plugin tooling composed`, `workers spawned and router built`, and a positive `process_to_config_ms`.

- [ ] **Step 4: Record the baseline**

  Run with `-Runs 3`, save the output as `.tmp/startup-baseline.json`.
  Expected: medians for every phase; this file is the "before" number every later task compares against.

---

### Task 2: Frontend load baseline (C3)

**Files:** none (evidence only: `.tmp/frontend-baseline.json`)

**Interfaces:** none; produces the recorded baseline numbers for Plan 3.

- [ ] **Step 1: Open `http://127.0.0.1:8181` in the in-app browser** with a cold cache (new tab) and capture the navigation timing, FCP/LCP and the number of loaded resources/bytes.
- [ ] **Step 2: Reload once warm** and capture the same numbers.
- [ ] **Step 3: Write both sets of numbers to `.tmp/frontend-baseline.json`** with the fields `{ cold: {...}, warm: {...} }`.
  Expected: cold and warm numbers exist; no product code changed.

---

### Task 3: Service task registrations are scope-correct and durable

Evidence: `com.phoenix.agent` was queried live and reports `ExecutionTimeLimit=PT72H` under a SYSTEM/Highest boot trigger - Task Scheduler kills the always-on supervisor every 3 days and the watchdog silently restarts it. `com.phoenix.store` is not registered at all, and the store task's own registration is `ONLOGON /RL LIMITED` while the service is a boot-time SYSTEM task.

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs` (`register_task` at ~256; tests at ~909+)
- Modify: `crates/hosts/phoenix-cli/src/server/service.rs:695-705` (caller passes the scope) and the post-activation settings step in `install()`/`start()`
- Modify: `crates/hosts/phoenix-supervisor/src/service.rs` (add the public settings-script helper next to the task constants)

**Interfaces:**
- Produces: `StoreServer::register_task(&self, boot: bool) -> Result<()>`; pure helpers `task_registration_args(action: &str, boot: bool) -> Vec<String>` (in `store.rs`) and `phoenix_supervisor::service::durable_task_settings_script(task_name: &str) -> String`.
- Consumes: the already-computed `system` boolean in `service.rs` as the `boot` value.

- [ ] **Step 1: Write the failing tests**

  In `store.rs` tests:

  ```rust
  #[test]
  fn a_system_service_registers_the_store_task_at_boot() {
      let args = task_registration_args("cmd /d /c \"store.cmd\"", true);
      assert!(args.windows(2).any(|pair| pair == ["/SC", "ONSTART"]));
      assert!(args.windows(2).any(|pair| pair == ["/RU", "SYSTEM"]));
      assert!(!args.iter().any(|arg| arg == "ONLOGON"));
  }

  #[test]
  fn a_user_service_registers_the_store_task_at_logon() {
      let args = task_registration_args("cmd /d /c \"store.cmd\"", false);
      assert!(args.windows(2).any(|pair| pair == ["/SC", "ONLOGON"]));
      assert!(!args.iter().any(|arg| arg == "ONSTART"));
  }
  ```

  In `phoenix-supervisor/src/service.rs` tests:

  ```rust
  #[test]
  fn the_durable_settings_script_unlimits_the_named_task() {
      let script = durable_task_settings_script("com.phoenix.agent");
      assert!(script.contains("com.phoenix.agent"));
      assert!(script.contains("ExecutionTimeLimit = 'PT0S'"));
      assert!(script.contains("StartWhenAvailable = $true"));
  }
  ```

- [ ] **Step 2: Run them to verify they fail**

  Run: `cargo test -p phoenix-cli task_registration_args -j 1` and `cargo test -p phoenix-supervisor durable_task_settings -j 1`
  Expected: FAIL - neither function exists.

- [ ] **Step 3: Implement**

  - `task_registration_args(action: &str, boot: bool)`: `/SC ONSTART` and `/RU SYSTEM /RL HIGHEST` when `boot` (mirroring `install_watchdog` at `service.rs:818-822`), `/SC ONLOGON /RL LIMITED` otherwise; keep `/F`. `register_task(boot)` runs it, then calls the settings helper for `STORE_TASK`.
  - `durable_task_settings_script(task_name: &str)`: a single-quoted PowerShell script that sets `ExecutionTimeLimit = 'PT0S'` and `StartWhenAvailable = $true` on the named task via `Get-ScheduledTask`/`Set-ScheduledTask`. `install()`/`start()` run it for `SUPERVISOR_TASK` after activation; `register_task` runs it for `STORE_TASK`.
  - `service.rs:696`: `store.register_task(system)`.

- [ ] **Step 4: Run the tests and the crate suites**

  Run: `cargo test -p phoenix-cli store:: -j 1` and `cargo test -p phoenix-supervisor service:: -j 1`
  Expected: PASS, including the existing task-registration tests.

---

### Task 4: Shorter dead-datastore retry budget

**Files:**
- Modify: `crates/platform/storage/phoenix-surreal-engine/src/config.rs` (Default at ~56-66; default test at ~862-870)

**Interfaces:**
- Produces: `ConnectionTuning::default().connect_attempts_remote == 6` (same as local), `connect_retry_base_ms == 100`, `connect_retry_max_ms == 1_000`. `connect_with_retry` is unchanged.

- [ ] **Step 1: Update the default test first** (`assert_eq!(tuning.connect_attempts_remote, 6);`) and run it to see it fail:

  Run: `cargo test -p phoenix-surreal-engine connection_tuning_defaults_are_documented_and_valid -j 1`
  Expected: FAIL - remote attempts is 20.

- [ ] **Step 2: Change the default** to `connect_attempts_remote: 6` with a comment: "A dead datastore used to cost ~57 s of retries before the supervisor could act; six attempts keep that under ~20 s while still riding out a store restart."

- [ ] **Step 3: Run the surrounding tests**

  Run: `cargo test -p phoenix-surreal-engine config:: -j 1`
  Expected: PASS.

---

### Task 5: Probe readiness faster while the server is starting

**Files:**
- Modify: `crates/hosts/phoenix-supervisor/src/supervisor.rs` (probe loop; `HealthProbe` use)
- Test: unit test in the same crate

**Interfaces:**
- Produces: `fn probe_delay(configured: Duration, ever_healthy: bool) -> Duration` - `min(configured, 1 s)` until the first healthy probe, `configured` afterwards.

- [ ] **Step 1: Write the failing test**

  ```rust
  #[test]
  fn probes_are_fast_until_the_first_healthy_report() {
      let configured = Duration::from_secs(15);
      assert_eq!(probe_delay(configured, false), Duration::from_secs(1));
      assert_eq!(probe_delay(configured, true), Duration::from_secs(15));
      assert_eq!(probe_delay(Duration::from_millis(500), false), Duration::from_millis(500));
  }
  ```

- [ ] **Step 2: Run it to verify it fails**

  Run: `cargo test -p phoenix-supervisor probe_delay -j 1`
  Expected: FAIL - function does not exist.

- [ ] **Step 3: Implement `probe_delay` and use it in the loop** in place of the fixed `health_check_interval_seconds` sleep, tracking whether a healthy report has been seen for the current child. Keep the configured interval for steady state and for the failure threshold logic.

- [ ] **Step 4: Run the supervisor tests**

  Run: `cargo test -p phoenix-supervisor -j 1`
  Expected: PASS.

---

### Task 6: Full gates on the changed crates

**Files:** none

- [ ] **Step 1: Run the strict gates** (one command at a time, `$env:CARGO_TARGET_DIR = 'C:\phx-t'`):

  ```powershell
  cargo check --workspace --all-targets --locked -j 1
  cargo clippy --workspace --all-targets -j 1 -- -D warnings
  $env:RUSTDOCFLAGS = "-D warnings"; cargo doc --workspace --no-deps --locked -j 1
  cargo check -p phoenix-cli --no-default-features --locked -j 1
  ```
  Expected: exit 0 each. Record exact exit codes; a pre-existing failure is reported with its evidence, not hidden.

- [ ] **Step 2: Run the touched crates' tests**

  `cargo test -p phoenix-cli -p phoenix-supervisor -p phoenix-surreal-engine -j 1`
  Expected: all pass with the counts printed.

---

### Task 7: Live recovery verification

**Files:** none in the repo; operator applies the `[service.store]` block from the design doc to `phoenix.toml`.

**Interfaces:**
- Consumes: the deployed binary from `C:\ProgramData\phoenix\bin\phoenix.exe` (back up first, then replace with the gated build), the operator config patch.

- [ ] **Step 1: Back up and deploy** `C:\ProgramData\phoenix\bin\phoenix.exe` -> `phoenix.exe.bak-20261221`, then copy the gated build (only after Task 6 passes).
- [ ] **Step 2: Apply the config patch** (operator): the `[service.store]` block plus `backoff_max_ms = 15000` in `[service]` (the crash-loop breaker - `max_restarts`/`restart_window_seconds` - is unchanged). Re-register the service (`phoenix service install` or the documented re-register command) and inspect the task:

  `schtasks /Query /TN com.phoenix.store /V /FO LIST` and
  `Get-ScheduledTask -TaskName com.phoenix.agent,com.phoenix.store | ForEach-Object { "$($_.TaskName): $($_.Settings.ExecutionTimeLimit)" }`
  Expected: the store task exists, its schedule is ONSTART for a system-scope service, its principal is SYSTEM/Highest, both tasks report `PT0S` for the execution time limit (no more 72-hour kill), and the store principal can read the data directory.

- [ ] **Step 3: Retire the manual store and test C1**

  Before stopping anything, confirm exactly one `surreal-db` process serves port 8000 (the supervisor must not spawn a second store beside a healthy one - the "managed store" acceptance check). Then stop the manually started process, run `schtasks /Run /TN com.phoenix.store`, wait for `http://127.0.0.1:8000/health` to answer, and confirm `phoenix service status` reports healthy.
  Expected: the datastore comes up from the task alone; no manual process is needed. Regression check: `cargo test -p phoenix-cli health_accepts_only_the_pinned_server_version -j 1` still PASSes (a foreign SurrealDB is never accepted).

- [ ] **Step 4: Measure C2 five times**

  `phoenix service restart` (or the documented restart command) x5, timing `/api/ready` 200 each run; record the median.
  Expected: median warm restart <= 10 s (design target); the numbers go into `PHOENIX_LIVE_TEST_RESULTS.md`.

- [ ] **Step 5: Simulate datastore death**

  Stop the store process while the service runs, and time recovery to `/api/ready` 200.
  Expected: <= 30 s (design target), no crash-loop journal entry.

### Task 8: Seed import must not share the datastore log handle

Live evidence (2026-12-22): `com.phoenix.store` exits 1 while SurrealDB never starts. The generated launcher starts the seed import with `start "" /B powershell ... >>"<store log>" 2>&1` before the server line; cmd's redirect handle for the child denies the second append, so the server line fails with a sharing violation. Removing the seed line makes the store start (verified directly and under SYSTEM in a diagnostic task).

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs` (`write_launcher` ~197-254; test `the_launcher_redirects_to_a_dated_log_and_seeds_before_the_server` ~950)

**Interfaces:**
- Produces: the seed-import line redirects to its own log named `store-<stamp>-seed.log` next to the server log (it starts with `store-` and ends with `.log`, so the existing `prune_store_logs` keeps covering it).

- [ ] **Step 1: Extend the failing test** - in `the_launcher_redirects_to_a_dated_log_and_seeds_before_the_server`, assert the seed line's redirect target is not the server's log path and contains `-seed.log`.
- [ ] **Step 2: Run it to verify it fails**: `cargo test -p phoenix-cli the_launcher_redirects_to_a_dated_log -j 1` - FAIL on the new assertion.
- [ ] **Step 3: Implement** - derive the seed log from the store log path (file name + `-seed` before `.log`) and use it only in the seed line.
- [ ] **Step 4: Run the store tests**: `cargo test -p phoenix-cli store:: -j 1` - PASS.

### Task 9: The datastore launcher repairs itself without waiting for the watchdog

Live evidence (2026-12-22): C1 median 57.5 s over 5 runs because the store task runs SurrealDB once and exits when it dies; only the one-minute watchdog restarts it.

**Files:**
- Modify: `crates/hosts/phoenix-cli/src/server/store.rs` (`write_launcher` ~197-254; launcher tests ~950-1035)

**Interfaces:**
- Produces: the generated launcher wraps the SurrealDB line in a bounded restart loop - label, attempt counter, a 2 s sleep (`ping -n 3 127.0.0.1 >nul`, console-safe), and a hard cap of 5 attempts before `exit /b 1` so a permanently broken store still surfaces as a failed task and the watchdog/crash-loop layers stay in charge.

- [ ] **Step 1: Extend the failing test** - in the launcher tests, assert the script contains the loop label, the attempt cap, and the sleep, and that the SurrealDB line is inside the loop (e.g. the label appears before the program line, and the program line appears before the `goto`).
- [ ] **Step 2: Run it to verify it fails**: `cargo test -p phoenix-cli the_launcher -j 1` - FAIL on the new assertions.
- [ ] **Step 3: Implement** the bounded loop in `write_launcher`, keeping the seed line outside it (the seed runs once) and every redirect unchanged.
- [ ] **Step 4: Run the store tests**: `cargo test -p phoenix-cli store:: -j 1` - PASS.

## Deferred to Plan 2 (backend) and Plan 3 (frontend)

Plan 2 is written from Task 1's measurements and covers: the 3.6 s model-catalog
load, the supervisor's duplicate full store open (`service.rs:172`), the
"waiting for datastore" supervisor state (needs a CLI-to-supervisor callback
because the store lives in `phoenix-cli`), plugin tooling/router composition
time, and migration round trips.

Plan 3 is written from Task 2's baseline and covers the frontend eager-import
and preload trimming, verified with `bun run verify` and the Playwright suite.
