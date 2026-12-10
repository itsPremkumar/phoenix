# Runtime configuration master execution plan (2026-12-06)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: **PROPOSED EXECUTION PLAN - docs only.** No `cargo` command was run for
this document; §1.4 records the cargo gates verified since.
Status refreshed 2026-12-08.

Owner: runtime/config · Created: 2026-12-06

This is the single execution plan for the runtime-configuration program. It
turns the specification, the integration architecture and the two audits into
ordered, executable tasks with explicit file ownership, gates, tests and
acceptance criteria. It supersedes nothing: the underlying documents remain the
authority for behaviour.

Inputs (read and cited by short name):

| Short name | Document | Commit |
|---|---|---|
| **Spec** | `docs/superpowers/specs/2026-12-06-runtime-configuration-spec.md` | `e7f44c41` |
| **Arch** | `docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md` | `9a8f0312` |
| **Plan** | `docs/superpowers/plans/2026-12-06-runtime-configuration-plan.md` | `81291f66` |
| **Inv** | `docs/consolidation/audits/config-read-inventory.md` | `85bdb01c` |
| **Data** | `docs/consolidation/audits/runtime-config-data-layer.md` | `844ce498` |

Repository constraints (root `AGENTS.md`): one external SurrealDB service, no
embedded engine; `phoenix.toml`, `.env` and `operator.toml` are read-only to
tooling; evidence before success claims.

---

## 1. Status ledger

Verification vocabulary used below (exactly three states, plus docs):

- **unverified** - no Cargo command with recorded green output exists.
- **rustc-harness green** - tests were compiled and run with the rustc test
  harness and the count is recorded in the commit subject.
- **frontend suites green** - the frontend unit suite / typecheck was recorded.
- **docs** - documentation; no gate applies.

The progress ledger
(`.superpowers/sdd/2026-12-05-model-config-consolidation/progress.md`) now runs
past `e7f44c41` (the specification). Commits after it are still classified from
git subjects and the tree, not from recorded gate output; §1.4 tracks the
`RC-*` tasks and records the gates verified since.

### 1.1 Program components already committed

| Component | Commit | Verification state | Notes |
|---|---|---|---|
| Runtime configuration and secrets plan | `81291f66` | docs | This master plan's parent plan. |
| Configuration read inventory (171 mechanisms) | `85bdb01c` | docs | 107 boot-time / 55 per-request / 9 watched. |
| Runtime configuration specification | `e7f44c41` | docs | Executable contract for every `RC-*` item. |
| Integration architecture | `9a8f0312` | docs | Per-file integration map, gates G1-G10, task seeds T0-T6. |
| Data/asset layer audit | `844ce498` | docs | Buckets A-F, embedded-asset list, packaging contract. |
| Packaging path contract findings | `c1575ea0` | docs | Records the producer/reader path mismatch and its fix status. |
| Phase 5 compiled-count retirement | `8fb47fc8` | unverified | `MODEL_COUNT` has no Rust consumer; runtime count exists. |
| RuntimeConfig snapshot/coordinator/precedence/watcher | `261f1d14` | unverified | 26 tests unrun in the commit subject. |
| Secret sources, TTL cache, credential pools | `708dd1c3` | rustc-harness green | 32 tests. |
| Plugin staged reload (fingerprint, publish, keep-old) | `3343ae9e` | unverified | 12 tests unrun. |
| Runtime store + audit + repository + migration 0103 | `73f58008` | unverified | `RuntimeConfigRepository`, optimistic version, audit-in-same-unit. |
| Pricing parse cache by (path, len, mtime) | `c3f319b1` | unverified | Queue hygiene; not a program blocker. |
| Packaging staging + locator install tier | `ca1606b2` | unverified | Rust test unrun; JS packaging test was 9/9 at `c1575ea0`. |
| Theme catalogs from disk with embedded fallback | `69808a14` | rustc-harness green | 8 tests; the pattern for Wave 6. |
| Frontend runtime-config settings surface | `914aad88` | unverified | `runtime-config.ts`, `RuntimeConfigSection.tsx`, unit test; no suite recorded in the commit. |
| Runtime config handle + section views | `e533a906` | unverified | Declared in `cd46e561`; `VersionReceiver` Debug fixed in `10efd9f9`. |
| Plugin registry handle + credential layer | `102dc334` | unverified | Declared in `78a36a77`. |
| Admin config routes | `0952557a` | unverified | Declared in `735718c6` and mounted in `router_with_extras`. |
| AppState runtime-config adapter | `44a04a57` | unverified | Module and trait declared in `735718c6`; not yet carried on `AppState`. |
| Serve runtime-config boot helper | `8e18d1ae` | unverified | Declared and started in `78e0b5bc`; ownership fixed in `a7c68b13`. |
| Serve boot helper: operator watch target via locator | `43824712` | unverified | Wired into the boot watch targets; gate G6. |
| Isolated SurrealDB test harness | `1e8802c8` | unverified | `powershell/tests/Run-IsolatedDbTests.ps1`; second store on `127.0.0.1:18000`. |
| Per-bot settings migration 0102 + repository | `4b6d921e` | unverified | Append-only migration; relevant to the 0102 verification task. |
| Per-bot settings routes (redaction, 409) | `f4240b08` | unverified | Also the frozen `phoenix-api/src/lib.rs` commit. |

### 1.2 Queue commits that gate frozen files

These are the commits whose Cargo command must be green before the listed file
may be edited. They are not optional: an edit before the gate contaminates the
evidence (Arch §3.2).

| Frozen file | Queued commit | Gate |
|---|---|---|
| `crates/hosts/phoenix-cli/src/server/serve.rs` | `893bb2f6` | G6 `cargo check -p phoenix-cli -j 1` |
| `crates/hosts/phoenix-cli/src/server/store.rs` | `51f7edcc` | G6 `cargo check -p phoenix-cli -j 1` |
| `crates/hosts/phoenix-api/src/lib.rs` | `f4240b08` | G5 `cargo check -p phoenix-api -j 1` |
| `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` | `2678b096` | G10 `cargo test -p phoenix-surreal-engine -j 1` |

Other queue commits whose gates feed tasks in this plan:
`7132cd92`, `ca1606b2` (phoenix-config -> G1); `25973b24` (phoenix-models ->
G8); `44e8dbed` (phoenix-host-composition -> G9); `b533cc10`
(phoenix-supervisor -> G7); `a42b1c09` (phoenix-api correlation -> G5).

### 1.3 Working-tree note

At the time of writing `git status --short` shows three uncommitted files:
`Cargo.lock`, `config/qa/plugin-reachability.json`,
`config/qa/registration-waivers.json`. They are not part of this plan and must
not be committed with it. Every gate record must include the exact
`git status --short` output so a future reader can see what the command ran
against.

### 1.4 Task status (RC-*)

Refreshed 2026-12-08 from `git log`, the SDD ledger tail, the live feature
matrix and the UI bug-hunt tracker. Three cargo states are used:

- **verified <date>** - the task's gate command has a recorded green result
  (or a green full-crate suite that subsumes it).
- **code landed (cargo gate queued)** - the task's code is committed; its gate
  command has no recorded result yet.
- **gated - G#** - the task's code is not in the tree; the named gate command
  is what it must run first.

The cargo-verified runtime_config suites in the evidence are
`cargo test -p phoenix-config runtime_config` at `ebb77156` (G1) and the full
`phoenix-config` suite at `63f1008f` (184+2 tests, EXIT=0), which includes the
G1 filter; no gates evidence file exists yet (RC-0-01). `RC-5-08` and `RC-7-02`
are `[PS]` tasks with no cargo gate, so their recorded frontend/JS results are
quoted instead.

Verified gate evidence recorded 2026-12-08 (commit, exit code):

- `phoenix-storage-contracts` Clippy - EXIT=0.
- `phoenix-storage-persistence` Clippy - EXIT=0 (`0f225d15`, `3cd48ee9`,
  `16def806`; tests 13 pass / 6 known environment failures).
- `phoenix-agent-types-platform` Clippy 0 + 29 tests (`7499e33e`).
- `phoenix-config` - 184+2 tests, EXIT=0 (`df68bde0`..`63f1008f`); clears G1.
- `phoenix-sandbox` 34 tests and `phoenix-outbound-proxy` 13 tests - exit 0
  (`e5a1e10a`).
- `phoenix-computer` 16 tests (`7499e33e`).
- FFI wrapper coverage 54/93 (`3360072e`).
- `serde_json` CVEs cleared (`92311299`).

No other `RC-*` cell moves: the remaining evidence covers crates whose tasks
are still `gated` (their code is not in the tree), and no recorded result
exists for the `phoenix-plugins`, `phoenix-models`, `phoenix-api` or
`phoenix-cli` gates.

| Task | Status | Commit / gate |
|---|---|---|
| RC-0-01 | gated - G1..G11 | No gates evidence file yet; run the §2.1 commands one at a time. |
| RC-1-01 | verified 2026-12-08 | `cd46e561`, `10efd9f9` - G1 `cargo test -p phoenix-config runtime_config`; `phoenix-config` 184+2 tests EXIT=0 (`df68bde0`..`63f1008f`) |
| RC-1-02 | code landed (cargo gate queued) | `78a36a77` - G3 `cargo test -p phoenix-plugins plugin_reload` |
| RC-1-03 | code landed (cargo gate queued) | `78a36a77` - G2/G8 `cargo test -p phoenix-models credential_layer` |
| RC-1-04 | code landed (cargo gate queued) | `735718c6` - G5 `cargo check -p phoenix-api` |
| RC-1-05 | code landed (cargo gate queued) | `78e0b5bc` - G6 `cargo test -p phoenix-cli runtime_config_boot` |
| RC-2-01 | gated - G1 | `cargo test -p phoenix-api-kernel runtime_config_slot` (slot module absent) |
| RC-2-02 | gated - G5 | `cargo test -p phoenix-api runtime_config_state` - adapter module `735718c6`; `AppState` field/impl absent |
| RC-2-03 | code landed (cargo gate queued) | `78e0b5bc`, `a7c68b13` - G6 `cargo test -p phoenix-cli runtime_config_boot` |
| RC-2-04 | code landed (cargo gate queued) | `735718c6`, `861e6ef9` - G4/G5 `cargo test -p phoenix-api admin_config`; reload-hook extension and `/api/admin/config/status` still open |
| RC-2-05 | gated - G4/G6 | `cargo test -p phoenix-cli runtime_config_boot` |
| RC-3-01 | gated - G1/G8 | `cargo test -p phoenix-config runtime_preset` (the four OnceLocks are still one-shot) |
| RC-3-02 | gated - G5/G6/G8 | `cargo test -p phoenix-api runtime_config_integration` |
| RC-3-03 | gated - G1/G5/G6 | `cargo test -p phoenix-config operator_selections` - operator watch target landed `43824712` |
| RC-3-04 | gated - G8 | `cargo test -p phoenix-models runtime_catalog` (`runtime_catalog.rs` absent) |
| RC-3-05 | gated - G2/G8 | `cargo test -p phoenix-models credential_layer` - module declared `78a36a77`; router hook absent |
| RC-3-06 | gated - G2/G4/G5 | `cargo test -p phoenix-api admin_config` |
| RC-4-01 | gated - G3/G9 | `cargo test -p phoenix-plugins plugin_registry_handle` - handle declared `78a36a77`; host adoption absent |
| RC-4-02 | gated - G3/G6 | `cargo test -p phoenix-cli plugin_dispatch` |
| RC-4-03 | gated - G7 | `cargo test -p phoenix-supervisor` |
| RC-4-04 | gated - G6/G7 | `cargo test -p phoenix-cli restart_coordinator` |
| RC-5-01 | gated - G10/G1 | `cargo test -p phoenix-surreal-engine query_timeout` |
| RC-5-02 | gated - G1 | `cargo test -p phoenix-config feature_flags` |
| RC-5-03 | gated - G6/G1 | `cargo test -p phoenix-cli log_level` |
| RC-5-04 | gated - G1/G5 | `cargo test -p phoenix-api security_settings` |
| RC-5-05 | gated - G1/G6 | `cargo test -p phoenix-scheduler scheduler_intervals` |
| RC-5-06 | gated - G1/G4/G6 | `cargo test -p phoenix-mcp mcp_servers` |
| RC-5-07 | gated - G1 | `cargo test -p phoenix-memory-service provider_selection` |
| RC-5-08 | code landed (frontend gate recorded: 31/31 + typecheck 0) | `01d53dd6` |
| RC-5-09 | gated - G5 | `cargo test -p phoenix-api ui_settings` |
| RC-6-01 | gated - G1 | `cargo test -p phoenix-context-management` |
| RC-6-02 | gated - G6 | `cargo test -p phoenix-cli tray` |
| RC-6-03 | gated - G4 | `cargo test -p phoenix-mcp autovisualiser` |
| RC-7-01 | gated - G4 | `powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-surrealdb runtime_config -j 1"` - 0103 registered (`73f58008`, `a44fa8d9`), verification not run |
| RC-7-02 | code landed (JS gate recorded: 11/11) | `70be6944` |
| RC-7-03 | gated - all preceding | `cargo build -p phoenix-cli` then the V-01..V-20 matrix |
| RC-7-04 | gated - G6/G4 | Backup and restore commands from the runbook |
| RC-7-05 | gated - G2/G5 | `cargo test -p phoenix-api admin_auth` - role guard landed `735718c6`; token rotation absent |
| RC-7-06 | gated - G5/G6 | `cargo check -p phoenix-api -p phoenix-cli` |

---

## 2. Gates

### 2.1 Gate table

Every command runs with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`, one cargo
process at a time. Gates are recorded in
`docs/superpowers/plans/2026-12-06-runtime-config-gates.md` (created by
RC-0-01).

| Gate | Command | Commit(s) it clears | Unblocks |
|---|---|---|---|
| **G1** | `cargo test -p phoenix-config runtime_config` | `261f1d14`, `7132cd92`, `ca1606b2` (inert `e533a906`) | handle/view registration, kernel slot, operator watcher, OnceLock work |
| **G2** | `cargo test -p phoenix-security secret_source credential_pool` | `708dd1c3` | credential layer, provider-key routes |
| **G3** | `cargo test -p phoenix-plugins plugin_reload` | `3343ae9e` (inert `102dc334`) | plugin registry handle, host adoption, dispatch |
| **G4** | `powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-surrealdb runtime_config -j 1"` | `73f58008` | admin routes, boot admin layer, MCP task |
| **G5** | `cargo check -p phoenix-api` | `f4240b08`, `a42b1c09` (inert `0952557a`, `44a04a57`) | AppState field, router mount, `/api/models` read |
| **G6** | `cargo check -p phoenix-cli` | `893bb2f6`, `51f7edcc` (inert `8e18d1ae`, `43824712`) | serve boot, plugin dispatch, restart coordinator, log level |
| **G7** | `cargo test -p phoenix-supervisor` | `b533cc10` | restart-request handshake |
| **G8** | `cargo test -p phoenix-models` | `25973b24` (inert `102dc334`) | router catalog, credential plan |
| **G9** | `cargo test -p phoenix-host-composition` | `44e8dbed` | plugin host adoption |
| **G10** | `cargo test -p phoenix-surreal-engine` | `2678b096` | DB client settings |
| **G11** | `cargo test -p phoenix-core pricing` | `c3f319b1` | Queue hygiene only; not a program blocker |

PowerShell form for every gate:

```powershell
$env:CARGO_TARGET_DIR = 'C:\phx-t'
cargo test -p <crate> <filter> -j 1
```

### 2.2 Gate protocol

1. Never edit a frozen file before its gate is green and recorded.
2. Run one cargo at a time. The gate lane is the lock: no second cargo starts
   while one is running, including from a parallel task.
3. Record for every gate: command, exit code, `git rev-parse HEAD`,
   `git status --short`, and a summarized output (test counts, warnings,
   errors). Store it in the gates evidence file.
4. A red gate stops the lane. Do not fix the failure inside the gate task;
   open a fix task, land the fix, then re-run the gate.
5. Any edit after a gate invalidates it for later claims. Re-run it before
   claiming completion.
6. Never weaken or delete a test to make a gate green.

---

## 3. Waves and tasks

Waves are ordered. Within a wave, tasks can run in parallel only if their files
are disjoint and their dependencies are green. The dependency field names the
gate (and therefore the commit) that must be green first.

Legend: **[PS]** fully parallel-safe now (no cargo, no frozen file);
**[G]** gated by the cargo lane.

---

### Wave 0 - Gate lane

#### RC-0-01 · Execute and record the gate queue **[G]**

- **Files (own):** `docs/superpowers/plans/2026-12-06-runtime-config-gates.md`
  (new; evidence only, no source edits).
- **Depends:** none. This is the first task.
- **Steps:**
  1. Create the gates file with the header: date, tree hash, `git status`,
     environment (`CARGO_TARGET_DIR=C:\phx-t`, `-j 1`), and one row per gate.
  2. Run gates in dependency order: **G1, G2, G3, G8, G9, G7, G10, G11, G4,
     G5, G6.** G5 compiles most of the workspace and G6 compiles the binary, so
     they come last.
  3. For G4, start the isolated store with
     `powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-surrealdb runtime_config -j 1"`.
     The production store is never a test host.
  4. On red: record the exact error, stop, and open a fix task. On green:
     record test counts and continue.
  5. Commit the evidence file as `docs(plan): record runtime-config gate
     evidence`.
- **Tests:** none (this task runs existing tests).
- **Acceptance:** every gate has a row with command, exit code, tree hash and
  output summary; no gate skipped; no two cargo processes overlapped; the
  evidence file is committed.
- **Verify:** the committed evidence file itself plus `git status --short`
  showing no source change from this task.

---

### Wave 1 - Register the inert foundations

These tasks only add `mod` declarations and make the committed inert files
compile. No behaviour changes.

#### RC-1-01 · Declare `handle` and `view` in `phoenix-config` **[G]**

- **Files (own):** `crates/kernel/phoenix-config/src/runtime_config/mod.rs`,
  `crates/kernel/phoenix-config/src/runtime_config/handle.rs`,
  `crates/kernel/phoenix-config/src/runtime_config/view.rs`.
- **Depends:** **G1** (`cargo test -p phoenix-config runtime_config`, commit
  `261f1d14`).
- **Steps:**
  1. Add `pub mod handle; pub mod view;` and re-export `RuntimeConfigHandle`,
     `VersionReceiver`, `ConfigView`, and the source enums.
  2. Keep the module docs honest: they must no longer say the module does not
     participate in the server once later waves land; update them per wave.
  3. Fix any compile error in the two files without changing their documented
     semantics.
- **Tests to write:** handle: install/current, version is monotonic after a
  coordinator apply, a subscriber receives the swap; view: snapshot wins over
  boot, boot fallback when no snapshot, `legacy_config` returns the typed error
  when absent.
- **Acceptance:** `cargo test -p phoenix-config runtime_config` green with the
  new tests; no other crate edited.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config runtime_config -j 1`

#### RC-1-02 · Declare `plugin_registry_handle` **[G]**

- **Files (own):** `crates/kernel/phoenix-plugins/src/lib.rs`,
  `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs`.
- **Depends:** **G3** (`cargo test -p phoenix-plugins plugin_reload`, commit
  `3343ae9e`).
- **Steps:**
  1. Add `pub mod plugin_registry_handle;` and re-export the handle types.
  2. Keep the old registration path untouched; adoption is RC-4-01.
- **Tests to write:** publish swaps only the named plugin id; the previous
  layer remains retrievable by name; `by_name` misses return `None`; a
  concurrent reader sees either the old or the new layer, never a mix.
- **Acceptance:** `cargo test -p phoenix-plugins plugin_registry_handle` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins plugin_registry_handle -j 1`

#### RC-1-03 · Declare `credential_layer` **[G]**

- **Files (own):** `crates/plugins/models/phoenix-models/src/lib.rs`,
  `crates/plugins/models/phoenix-models/src/credential_layer.rs`.
- **Depends:** **G8** and **G2** (commits `25973b24`, `708dd1c3`).
- **Steps:**
  1. Add `pub mod credential_layer;` and re-export `ProviderCredentials`,
     `CredentialPlan`.
  2. Do not wire it into the router yet (RC-3-05).
- **Tests to write:** plan picks the next healthy key; a cooling key is
  skipped; all keys cooling yields `None`; resolve uses the cache and a second
  resolve does not re-read the source; an invalidated ref re-resolves.
- **Acceptance:** `cargo test -p phoenix-models credential_layer` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-models credential_layer -j 1`

#### RC-1-04 · Declare the `phoenix-api` runtime-config modules **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/lib.rs` (**frozen until
  G5**), `crates/hosts/phoenix-api/src/routes/mod.rs`,
  `crates/hosts/phoenix-api/src/runtime_config_state.rs`,
  `crates/hosts/phoenix-api/src/routes/admin_config.rs`,
  `crates/hosts/phoenix-api/Cargo.toml`.
- **Depends:** **G5** (`cargo check -p phoenix-api`, commit `f4240b08`) and
  RC-1-01 (handle/view exported).
- **Steps:**
  1. Add the `phoenix-model-config` dependency if it is missing.
  2. Declare `pub mod runtime_config_state;` and `pub mod admin_config;` under
     `routes`.
  3. Fix compile errors without changing handler behaviour.
  4. Do **not** mount the router yet (RC-2-04).
- **Tests to write:** `runtime_config_state` source-selection tests with and
  without a snapshot; admin handler tests against a mock repository (409,
  422, 5xx, no swap, redaction).
- **Acceptance:** `cargo check -p phoenix-api` green; the router is still
  unmounted; no handler behaviour changed.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api runtime_config_state -j 1` then `cargo check -p phoenix-api -j 1`

#### RC-1-05 · Declare `runtime_config_boot` **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/mod.rs`,
  `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs`.
- **Depends:** **G6** (`cargo check -p phoenix-cli`, commit `893bb2f6`), RC-1-01.
- **Steps:**
  1. Declare `mod runtime_config_boot;` in the server module.
  2. Keep it unwired from `serve.rs` (RC-2-03).
- **Tests to write:** boot snapshot validates; an invalid boot section is
  fatal; a missing watcher target is non-fatal and keeps the boot snapshot;
  `shutdown` is bounded by the shutdown timeout.
- **Acceptance:** `cargo test -p phoenix-cli runtime_config_boot` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli runtime_config_boot -j 1`

---

### Wave 2 - Core wiring

#### RC-2-01 · Kernel runtime-config slot **[G]**

- **Files (own):** `crates/hosts/phoenix-api-kernel/src/runtime_config_slot.rs`
  (new), `crates/hosts/phoenix-api-kernel/src/lib.rs`.
- **Depends:** **G1**; the crate also compiles `phoenix-models`,
  `phoenix-plugins`, `phoenix-security` and `phoenix-storage-surrealdb`, so
  G2/G3/G4/G8 should be green for clean evidence.
- **Steps:**
  1. Add a process-wide `OnceLock<RuntimeConfigHandle>` with `install` and
     `current`.
  2. Document that it is an adapter, deletable once `AppStateFields` carries
     the handle (RC-7-06).
- **Tests to write:** first install wins, second returns `false`; `current`
  is `None` before install and `Some` after; concurrent installs from several
  threads yield exactly one winner.
- **Acceptance:** `cargo test -p phoenix-api-kernel runtime_config_slot` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api-kernel runtime_config_slot -j 1`

#### RC-2-02 · `AppState` field + `RuntimeConfigAccess` **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**),
  `crates/hosts/phoenix-api/src/runtime_config_state.rs`.
- **Depends:** **G5**, RC-1-04, RC-2-01.
- **Steps:**
  1. Add `runtime_config: RuntimeConfigState` to `AppStateFields`.
  2. Implement the `RuntimeConfigAccess` trait for `AppState` (defined in
     `runtime_config_state.rs`): snapshot-first, boot fallback.
  3. Populate it from `Extras` in `router_with_extras`; keep `config: Config`
     unchanged.
  4. Migrate no handler in this task.
- **Tests to write:** `AppState` construction with and without a handle; the
  accessor returns the snapshot value after a swap; the legacy error path is
  returned when no boot config is attached.
- **Acceptance:** `cargo check -p phoenix-api` green; no handler diff.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api runtime_config_state -j 1`

#### RC-2-03 · Serve boot call + shutdown ordering **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen
  until G6**), `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs`,
  `crates/hosts/phoenix-cli/src/server/mod.rs`.
- **Depends:** **G6**, RC-1-05, RC-2-01.
- **Steps:**
  1. After the store sidecar and repositories open, call
     `RuntimeConfigBoot::start(config.clone(), &config_base)` and install the
     handle into the kernel slot (Arch §2.2).
  2. Keep the legacy model-config watcher until `/api/config/models` is served
     from the snapshot.
  3. Shutdown order: cancel the runtime watcher, cancel the legacy watcher,
     cancel workers, drop the watcher handle (joins the thread), then plugin
     and storage shutdown.
  4. Any startup error keeps the boot snapshot; never fail startup on a
     watcher error.
- **Tests to write:** startup with no runtime section equals the boot
  behaviour; shutdown does not deadlock (bounded join); the watcher does not
  start before the sidecar phase.
- **Acceptance:** `cargo check -p phoenix-cli` green; the server starts with no
  behaviour change.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli runtime_config_boot -j 1`

#### RC-2-04 · Admin router mount + reload hook **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**),
  `crates/hosts/phoenix-api/src/routes/admin_config.rs`,
  `crates/hosts/phoenix-api/src/runtime_config_state.rs`,
  `crates/hosts/phoenix-api-kernel/src/lib.rs`.
- **Depends:** **G4** and **G5**, RC-2-02.
- **Steps:**
  1. Add `runtime_config_repository: Option<Arc<dyn RuntimeConfigRepository>>`
     to `Extras`; fill it in `serve.rs`.
  2. Mount `admin_config::router()` behind the existing auth middleware.
  3. `POST /api/admin/config/reload` calls the watcher's
     `reload_from_targets`; it cannot override precedence.
  4. `GET /api/admin/config/status` returns version, pending reconnects and
     the restart-bound pending list.
- **Tests to write:** stale `expected_version` -> 409 with no row and no audit;
  invalid value -> 422 with the full issue list; persistence failure -> 5xx
  with no swap; every successful write has exactly one audit row; no response
  body contains a secret value.
- **Acceptance:** Arch §2.5 acceptance; `cargo test -p phoenix-api admin_config`
  green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api admin_config -j 1`

#### RC-2-05 · Boot admin-layer load (invalid-row skip) **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen
  until G6**), `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs`.
- **Depends:** **G4** and **G6**, RC-2-03.
- **Steps:**
  1. List persisted rows from `RuntimeConfigRepository`.
  2. Build the admin layer, merge it into the candidate chain, and validate
     the whole candidate.
  3. Skip an invalid row with `config.reload.rejected`; never fail startup.
  4. Apply via `ReloadSource::Boot`.
- **Tests to write:** a valid row is applied; an invalid row is skipped and
  the boot snapshot serves; precedence after restart matches
  Admin > Env > Operator > Workspace > Repo.
- **Acceptance:** V-13 passes after Wave 3 lands; `cargo check -p phoenix-cli`
  green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli runtime_config_boot -j 1`

---

### Wave 3 - Model catalog, operator selections and credentials

#### RC-3-01 · Generation-keyed `OnceLock` registries **[G]**

- **Files (own):** `crates/kernel/phoenix-config/src/lib.rs`
  (`PRESETS_FROM_AUTHORITY`),
  `crates/plugins/models/phoenix-model-providers/src/providers/declarative_loader.rs`
  (`CONFIG_PROVIDER_DEFINITIONS`),
  `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs`
  (`ENV_REGISTRY`),
  `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs`.
- **Depends:** **G1** and **G8** (commits `261f1d14`, `25973b24`).
- **Steps:**
  1. Replace each one-shot `OnceLock` with a generation-keyed cache
     (`RwLock<Option<(u64, Arc<T>)>>` or equivalent) keyed by the snapshot
     version of its section.
  2. Recompute only when the generation changes; return the same `Arc`
     otherwise.
  3. Keep the boot value as generation 0 so behaviour is unchanged when no
     snapshot is installed.
- **Tests to write:** add/rename a provider and see the preset without a
  restart; a stale generation regression test; same generation returns the
  same pointer.
- **Acceptance:** Spec RC-MC-04 acceptance: a provider rename is visible in
  the provider list within 2 s.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config runtime_preset -j 1`

#### RC-3-02 · Models/providers watcher feed + `/api/models` **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen
  until G6**), `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs`,
  `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**),
  `crates/plugins/models/phoenix-models/src/runtime_catalog.rs` (new),
  `crates/plugins/models/phoenix-models/src/router.rs`.
- **Depends:** **G5**, **G6**, **G8**, RC-2-02, RC-3-04.
- **Steps:**
  1. Watch `models.toml`, `providers.toml`, `operator.toml` (and the optional
     plugin-enablement file) through `WatchTargets`.
  2. Switch `/api/models` and `/api/models/{id}` to
     `state.config_view().models()` / `default_model()`.
  3. Delete the legacy model watcher only in the same change that switches
     the canonical `/api/config/models` routes.
  4. Add `GET /api/models?free=true` from the derived free index.
- **Tests to write:** V-04 (add a model in a tempdir -> appears within 2 s);
  V-05 (malformed file -> old catalog, HTTP 200, rejection event); in-flight
  request keeps its `Arc`.
- **Acceptance:** Spec RC-MC-01/02/05 acceptance.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api runtime_config_integration -j 1`

#### RC-3-03 · Operator selections watcher and apply **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs`,
  `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**),
  `crates/kernel/phoenix-config/src/model_authority.rs`,
  `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**).
- **Depends:** **G1**, **G5**, **G6**.
- **Steps:**
  1. Add `operator.toml` to the watch targets (already a source of the model
     authority) and apply the `operator_selections` section on change.
  2. Keep `PHOENIX_LLM_PROFILE` semantics; document any new role pointer
     (`planner_model`, `compaction_model`, `embedding_model`).
  3. New runs read the new snapshot; in-flight runs keep theirs.
- **Tests to write:** V-06; precedence `PHOENIX_DEFAULT_MODEL` > operator
  profile > workspace; unknown role key rejected.
- **Acceptance:** changing the default chat model changes the next run and
  leaves the running one untouched.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config operator_selections -j 1`

#### RC-3-04 · Model router snapshot catalog **[G]**

- **Files (own):** `crates/plugins/models/phoenix-models/src/runtime_catalog.rs`
  (new), `crates/plugins/models/phoenix-models/src/router.rs`.
- **Depends:** **G8**, RC-1-01.
- **Steps:**
  1. Add a pure `derive_registry(&RuntimeConfig) -> (ModelRegistry, HashMap<String, ProviderDescriptor>)`.
  2. Add a version-keyed `CatalogCache { version, registry }`.
  3. `default_model()` reads the snapshot workspace/operator values before the
     legacy field; `provider_for` resolves through the snapshot catalog.
- **Tests to write:** derive against a tempdir snapshot; cache hit/miss per
  version; default-model resolution order; provider lookup after a swap.
- **Acceptance:** `cargo test -p phoenix-models runtime_catalog` green; no
  behaviour change at generation 0.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-models runtime_catalog -j 1`

#### RC-3-05 · Credential plan, failover and per-call key hook **[G]**

- **Files (own):**
  `crates/plugins/models/phoenix-models/src/credential_layer.rs`,
  `crates/plugins/models/phoenix-models/src/router.rs`,
  `crates/plugins/agents/phoenix-ai-types/src/env_api_keys.rs`,
  `crates/plugins/agents/phoenix-ai-providers/src/` (defaulted
  `complete_with_credentials` trait method and adapters that override it).
- **Depends:** **G2** and **G8**, RC-1-03.
- **Steps:**
  1. Add `api_key_ref: Option<SecretRef>` to the snapshot provider section,
     derived from `ProviderEntry.api_key_env`.
  2. `plan(provider)` -> `resolve(plan)` via `SecretCache` (30 s TTL,
     single-flight).
  3. In `try_model`: resolve, call, classify `Unauthorized`/`RateLimited`,
     report to the pool, retry the next key bounded by the pool size, then the
     existing fallback chain.
  4. Invalidate the cache after an admin key write.
- **Tests to write:** V-07 (rotation applies to the next call), V-08 (401
  fails over), V-09 (all keys gone -> one clear error, no panic); the old key
  never appears in logs.
- **Acceptance:** Spec RC-PC-01/02 acceptance.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-models credential_layer -j 1`

#### RC-3-06 · Admin provider-key routes + invalidation **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/routes/admin_config.rs`,
  `crates/hosts/phoenix-api/src/runtime_config_state.rs`,
  `crates/platform/security/phoenix-security/src/secret_source.rs`.
- **Depends:** **G2**, **G4**, **G5**, RC-3-05.
- **Steps:**
  1. Replace the `PROVIDER_KEY_STORE` placeholder with a real repository
     contract (references and status only).
  2. `GET` returns `{ ref, hint, status }`; `POST` is write-only; `DELETE`
     removes by ref.
  3. Audit every write; invalidate the secret cache after the pool applies.
- **Tests to write:** no response contains a key value; rotation applies to
  the next call; remove the only key yields a clear provider error; a stale
  version is 409.
- **Acceptance:** V-07..V-09 plus redaction; `cargo test -p phoenix-api admin_config`
  green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api admin_config -j 1`

---

### Wave 4 - Plugins and supervisor

#### RC-4-01 · Plugin registry handle + host adoption **[G]**

- **Files (own):** `crates/kernel/phoenix-plugins/src/registry.rs`,
  `crates/kernel/phoenix-plugins/src/plugin_registry_handle.rs`,
  `crates/hosts/phoenix-host-composition/src/lib.rs`.
- **Depends:** **G3** and **G9**, RC-1-02.
- **Steps:**
  1. Make `Registry::new(state_store)` take the store explicitly; keep a
     deprecated shim for call sites for one release.
  2. `PluginHost` holds `Arc<PluginRegistryHandle>`; `service`, route
     contributions and tools resolve `live(id)`.
  3. State keys become `(layer_name, key)` so an old layer's state survives a
     swap.
  4. Drop a layer when its `Arc` strong count is 1.
- **Tests to write:** publish swaps one id; old layer serves in-flight
  objects; state is isolated per layer; failed reload keeps the live layer.
- **Acceptance:** V-10/V-11 partial; `cargo test -p phoenix-plugins plugin_registry_handle`
  green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-plugins plugin_registry_handle -j 1`

#### RC-4-02 · Stable plugin route and tool dispatch **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen
  until G6**), `crates/plugins/tools/phoenix-tools/src/handlers.rs`.
- **Depends:** **G3** and **G6**, RC-4-01.
- **Steps:**
  1. Keep one stable route namespace per plugin id; the handler resolves the
     live layer per request (no router rebuild on publish).
  2. Tool table entries become `(plugin id, tool name) -> layer name`.
  3. Derive `plugin_statuses` from the handle on read.
- **Tests to write:** enabling a plugin exposes its tools without restart;
  disabling removes them on the next call; a broken import keeps the old
  tools; an old route is unreachable once the new layer is live.
- **Acceptance:** V-10/V-11 pass.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli plugin_dispatch -j 1`

#### RC-4-03 · Supervisor restart-request exit code **[G]**

- **Files (own):** `crates/hosts/phoenix-supervisor/src/lib.rs`,
  `crates/hosts/phoenix-supervisor/src/supervisor.rs`.
- **Depends:** **G7** (`cargo test -p phoenix-supervisor`, commit `b533cc10`).
- **Steps:**
  1. Add `pub const EXIT_RESTART_REQUESTED: i32 = 75;`.
  2. `restart_decision` treats 75 as a deliberate restart regardless of
     policy, `terminal = false`, and does not increment the crash-loop
     counter.
- **Tests to write:** 75 restarts under `on-failure` and `never`; it is not
  classified as a crash; the backoff attempt is unchanged; 78 stays terminal.
- **Acceptance:** `cargo test -p phoenix-supervisor` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-supervisor -j 1`

#### RC-4-04 · `RestartCoordinator` and drain **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/restart_coordinator.rs`
  (new), `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**).
- **Depends:** **G6** and **G7**, RC-4-03.
- **Steps:**
  1. `request(reason)` sets an `AtomicBool` when a restart-bound section is
     applied.
  2. Expose `restart_required()` to `/api/ready` and
     `/api/admin/config/status`.
  3. Wait for in-flight runs to reach zero or a 30 s drain timeout, then
     cancel the process token.
  4. `run` maps the deliberate stop to `std::process::exit(75)`; a crash-loop
     guard refuses a second request for the same stored version in one
     window.
- **Tests to write:** V-14 (a port change returns `applies_on_restart`, the
  running port is unchanged, exactly one restart, the new port is used);
  drain timeout is bounded; no restart loop.
- **Acceptance:** Arch §2.7 acceptance.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli restart_coordinator -j 1`

---

### Wave 5 - Workspace settings runtime

Each task owns one section. Each must leave a zero-dependents proof (an `rg`
gate) before its boot fallback arm is deleted (Arch §4.2).

#### RC-5-01 · Database client settings runtime **[G]**

- **Files (own):**
  `crates/platform/storage/phoenix-surreal-engine/src/config.rs`,
  `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs`
  (**frozen until G10**), `crates/kernel/phoenix-config/src/lib.rs`.
- **Depends:** **G10** (`cargo test -p phoenix-surreal-engine`, commit
  `2678b096`) and **G1**.
- **Steps:**
  1. Add `query_timeout_ms`, `slow_query_ms`, `pool_size`,
     `retry_attempts`/`retry_backoff_ms` to `DatabaseSettings`, with
     `PHOENIX_SURREAL_*` env overrides.
  2. Apply per query where the SDK allows; rebuild the pool on a pool-size
     change (`pending_reconnect`).
  3. Emit a redacted slow-query event (duration, statement kind, table; never
     parameters).
  4. Keep endpoint/auth restart-bound (RC-RB-03).
- **Tests to write:** V-17 (slow query cancelled), V-18 (one event, no
  parameters), config round-trip, invalid bounds rejected.
- **Acceptance:** Spec RC-DB-01..04.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-surreal-engine query_timeout -j 1`

#### RC-5-02 · Feature flags runtime **[G]**

- **Files (own):** `crates/kernel/phoenix-config/src/lib.rs`,
  `crates/plugins/models/phoenix-models/src/model_catalog/transports.rs`,
  `crates/plugins/models/phoenix-model-providers/src/providers/declarative.rs`,
  `crates/kernel/phoenix-core/src/cost.rs`,
  `crates/contracts/phoenix-provider-contracts/src/canonical/registry.rs`.
- **Depends:** **G1**.
- **Steps:**
  1. Classify each `FF-*` flag: runtime (config-backed) or restart-bound
     (compiled/ABI).
  2. Add `RuntimeConfig::flag(name)` with strict `true/false/1/0` parsing.
  3. Replace per-request `std::env::var` reads for runtime flags; leave
     compiled features alone.
- **Tests to write:** one toggle test per runtime flag; an invalid value is
  rejected; the restart-bound list is asserted.
- **Acceptance:** Spec RC-WS-01.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-config feature_flags -j 1`

#### RC-5-03 · Log levels runtime **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen
  until G6**), `crates/platform/observability/phoenix-observability/src/lib.rs`,
  `crates/kernel/phoenix-config/src/lib.rs`.
- **Depends:** **G6** and **G1**.
- **Steps:**
  1. Install a `tracing` reload handle at startup.
  2. Apply `observability.log_level` on snapshot swap; keep format
     restart-bound; retention applies to new rows only.
- **Tests to write:** a level change is visible in the next emitted log; an
  invalid level is rejected; retention deletes only old rows.
- **Acceptance:** Spec RC-WS-02.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli log_level -j 1`

#### RC-5-04 · Approval and guardrail settings runtime **[G]**

- **Files (own):** `crates/kernel/phoenix-config/src/lib.rs`,
  `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**),
  `crates/platform/security/phoenix-security/src/execpolicy/layers.rs`,
  `crates/platform/security/phoenix-sandbox/src/windows.rs`.
- **Depends:** **G1** and **G5**.
- **Steps:**
  1. Move `[permissions]`/`[security]` into the snapshot section.
  2. Enforce per tool call; a pending approval keeps the mode it was created
     under.
  3. Require an explicit audited operator write to lower a policy floor.
- **Tests to write:** `read_only` blocks writes; deny wins over allow; an
  invalid path is rejected; a mode change writes an audit row.
- **Acceptance:** Spec RC-SEC-01..03.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api security_settings -j 1`

#### RC-5-05 · Scheduler and supervision intervals **[G]**

- **Files (own):** `crates/plugins/scheduling/phoenix-scheduler/src/lib.rs`,
  `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**),
  `crates/kernel/phoenix-config/src/lib.rs`.
- **Depends:** **G1** (and **G6** for serve wiring).
- **Steps:**
  1. Snapshot `[scheduler]` tick/backoff/retry and `[autonomy]` intervals.
  2. Retry/backoff read per attempt; a tick change reschedules the loop
     (reconnect).
  3. Health interval, startup grace and restart policy stay restart-bound.
- **Tests to write:** V-16 (new cadence after reschedule); retry uses the new
  backoff; invalid tick rejected.
- **Acceptance:** Spec RC-LIM-04/05/07..10.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-scheduler scheduler_intervals -j 1`

#### RC-5-06 · MCP server list staged start/stop **[G]**

- **Files (own):** `crates/plugins/tools/phoenix-mcp/src/lib.rs`,
  `crates/kernel/phoenix-config/src/lib.rs`,
  `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**).
- **Depends:** **G1**, **G4** and **G6** (this crate depends on
  `phoenix-storage-surrealdb`).
- **Steps:**
  1. Snapshot `tools.mcp_servers`; validate unique ids, commands, cost
     policies and task tools.
  2. Stage start/stop on change; a new child exposes its tools only after a
     successful handshake.
  3. Redact `env` values on admin reads; accept references on writes.
- **Tests to write:** add starts the child and exposes tools; remove stops it;
  an invalid cost policy is rejected; env values are masked.
- **Acceptance:** Spec RC-DB-05.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-mcp mcp_servers -j 1`

#### RC-5-07 · Memory provider selection **[G]**

- **Files (own):** `crates/kernel/phoenix-config/src/lib.rs`,
  `crates/plugins/memory/phoenix-memory-service/src/lib.rs`,
  `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**).
- **Depends:** **G1** (the memory crates also compile `phoenix-models`,
  `phoenix-plugins` and `phoenix-security`, so G2/G3/G8 should be green).
- **Steps:**
  1. Snapshot the memory provider/embedding selection.
  2. Rebuild the memory provider on a reconnect-class change; keep in-flight
     runs on the old provider.
  3. Keep the embedding model pointer consistent with RC-MC-03.
- **Tests to write:** provider switch on the next run; in-flight run
  unchanged; unknown provider rejected; embedding pointer resolves.
- **Acceptance:** the next run uses the new memory provider.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-memory-service provider_selection -j 1`

#### RC-5-08 · Frontend UI defaults **[PS]**

- **Files (own):** `frontend/src/lib/runtime-config.ts`,
  `frontend/src/components/sections/RuntimeConfigSection.tsx`,
  `frontend/tests/unit/runtime-config-view.test.mjs`,
  `frontend/tests/unit/workspace-view-registry.test.mjs`.
- **Depends:** none for authoring; the API side is RC-5-09.
- **Steps:**
  1. Read `[ui]` defaults (theme id, locale, page size) with per-user
     overrides.
  2. Add `[ui.pagination]` and `[ui.refresh]` fields to the settings surface,
     with bounds (page size 1..500, refresh >= 1 s).
- **Tests to write:** default applied to a new session; invalid theme
  rejected; user override wins; pagination bounds.
- **Acceptance:** the frontend suite and typecheck are green.
- **Verify:** `node --test frontend/tests/unit/runtime-config-view.test.mjs` and `bun run --cwd frontend typecheck`

#### RC-5-09 · API `[ui]` workspace settings **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/lib.rs` (**frozen until
  G5**), `crates/kernel/phoenix-config/src/lib.rs`.
- **Depends:** **G5**, RC-5-08.
- **Steps:**
  1. Add the `[ui]`/`[ui.pagination]`/`[ui.refresh]` fields to
     `WorkspaceSettings`.
  2. Validate bounds; serve list endpoints with the configured page size.
- **Tests to write:** bounds; the next list response uses the new page size;
  refresh cadence applied.
- **Acceptance:** Spec RC-WS-03/04.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api ui_settings -j 1`

---

### Wave 6 - Embedded-asset extraction

These assets are restart-bound by nature (Data, bucket C). The task is
extraction to a runtime-readable location with an embedded fallback, using the
theme precedent (`69808a14`). They are not hot-reload features.

#### RC-6-01 · Context-management templates **[G]**

- **Files (own):**
  `crates/plugins/agents/phoenix-context-management/src/templates.rs`.
- **Depends:** no queued commit in this crate; run in the cargo lane after
  **G1** so shared dependencies are gated.
- **Steps:**
  1. Replace the one-shot `TEMPLATES: OnceLock` with a generation-aware store
     fed from the `prompt_template` table.
  2. Keep the built-in fallback strings for an empty store.
- **Tests to write:** install twice replaces the map; the fallback is used
  when the store is empty; render is unchanged.
- **Acceptance:** `cargo test -p phoenix-context-management` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-context-management -j 1`

#### RC-6-02 · Tray assets **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/server/tray.rs`,
  `powershell/runtime/tray.ps1`, `assets/icons/phoenix.ico`.
- **Depends:** **G6** (`phoenix-cli`).
- **Steps:**
  1. Read the script and icon from the install directory at runtime; keep
     `include_str!`/`include_bytes!` as the fallback.
  2. Verify the packaged layout contains both files.
- **Tests to write:** disk file wins; missing file falls back; install /
  uninstall / status still work.
- **Acceptance:** `cargo test -p phoenix-cli tray` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-cli tray -j 1`

#### RC-6-03 · Visualiser assets **[G]**

- **Files (own):**
  `crates/plugins/tools/phoenix-mcp/src/servers/autovisualiser/mod.rs`,
  `assets/visualiser/` (HTML/JS/CSS).
- **Depends:** **G4** (this crate depends on `phoenix-storage-surrealdb`).
- **Steps:**
  1. Serve the assets from disk with the embedded copies as fallback.
  2. Ensure path resolution works from the install root.
- **Tests to write:** disk asset served; missing asset falls back; both
  paths agree on content hash.
- **Acceptance:** `cargo test -p phoenix-mcp autovisualiser` green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-mcp autovisualiser -j 1`

---

### Wave 7 - Release engineering, verification and retirement

#### RC-7-01 · Migrations 0102/0103 verification **[G]**

- **Files (own):** `config/migrations/0102_bot_settings.surql`,
  `config/migrations/0103_runtime_config.surql`,
  `crates/platform/storage/phoenix-storage-schema/src/migrations.rs`
  (registration only; append-only).
- **Depends:** **G4** and the isolated store harness (`1e8802c8`).
- **Steps:**
  1. Apply both migrations to a fresh isolated namespace and verify the
     ledger, checksums and table shape.
  2. Re-apply and prove idempotence; prove a modified file fails closed.
  3. Never edit an applied migration.
- **Tests to write:** `runtime_config` + `runtime_config_audit` round-trip;
  `bot_settings` round-trip; optimistic version conflict; audit row is
  append-only.
- **Acceptance:** both migrations verified on the external service, never an
  embedded engine.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-storage-surrealdb runtime_config -j 1"`

#### RC-7-02 · Deploy profile and packaging **[PS]**

- **Files (own):** `deploy/phoenix.production.toml`,
  `phoenix.toml.example`, `scripts/package-production.mjs`,
  `scripts/package-production.test.mjs`.
- **Depends:** none for authoring; it must be re-validated after RC-7-01.
- **Steps:**
  1. Add the runtime-config sections and documented env names to the
     production profile and the example.
  2. Stage the runtime-config files (`models.toml`, `providers.toml`,
     `operator` template, generated caches) where the locator searches.
  3. Keep `phoenix.toml`, `.env` and `operator.toml` untouched.
- **Tests to write:** the packaging test asserts every staged path matches a
  reader path; the example parses and validates.
- **Acceptance:** `node --test scripts/package-production.test.mjs` green; the
  Rust example test is re-run after G6.
- **Verify:** `node --test scripts/package-production.test.mjs`

#### RC-7-03 · Live verification matrix V-01..V-20 **[G]**

- **Files (own):** `docs/superpowers/plans/2026-12-06-runtime-config-verification-matrix.md`
  (new; evidence).
- **Depends:** every preceding task in this plan; one build.
- **Steps:**
  1. Build once: `cargo build -p phoenix-cli -j 1` (target `C:\phx-t`).
  2. Run the Spec §17 rows and the Plan's 8-row matrix against a temporary
     home and an isolated namespace.
  3. Record for every row: request, status, redacted body, log lines, and
     PASS/FAIL with a task id.
- **Tests to write:** the matrix itself is the test artifact.
- **Acceptance:** V-01..V-20 pass on one build with recorded evidence, or
  each failure is filed with a task id. No test weakened.
- **Verify:** the commands in the matrix file; final `cargo test` for touched
  crates + frontend suites + typecheck.

#### RC-7-04 · Verified backup and restore **[G]**

- **Files (own):** `crates/hosts/phoenix-cli/src/workspace/backup.rs`,
  `crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs`,
  `docs/superpowers/plans/2026-12-06-runtime-config-backup-runbook.md` (new).
- **Depends:** **G6** (a built binary) and RC-7-01 (the store schema).
- **Steps:**
  1. Take a logical backup to a fresh directory.
  2. Restore it into an isolated namespace on the external service.
  3. Document the remote-endpoint restore path (Production-readiness PR-02).
  4. Add retention and a scheduled job proposal; do not commit operator
     config.
- **Tests to write:** backup -> restore -> row-count and checksum compare;
  restore refuses an incompatible target.
- **Acceptance:** a restored namespace serves the same runtime-config rows and
  audit trail.
- **Verify:** backup + restore commands from the runbook, with recorded output.

#### RC-7-05 · API authentication for the admin surface **[G]**

- **Files (own):** `crates/hosts/phoenix-api/src/lib.rs` (**frozen until
  G5**), `crates/hosts/phoenix-api/src/routes/admin_config.rs`,
  `crates/kernel/phoenix-config/src/lib.rs`,
  `crates/platform/security/phoenix-security/src/secret.rs`.
- **Depends:** **G2** and **G5**, RC-2-04.
- **Steps:**
  1. Ensure no anonymous/owner fallback reaches `/api/admin/config`; require
     owner/admin/operator.
  2. Implement token rotation with a grace window (`SecretRef`, hash of
     current and previous token, bounded <= 24 h).
  3. Audit rotation; never return the token.
- **Tests to write:** unauthenticated -> 401; wrong role -> 403; new token
  works immediately; old token works during grace and fails after; no
  response contains the token.
- **Acceptance:** Spec RC-SEC-05 and Plan §5 security requirements.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api admin_auth -j 1`

#### RC-7-06 · Retire `boot_config` and the kernel slot **[G]**

- **Files (own):** `crates/hosts/phoenix-api-kernel/src/lib.rs`,
  `crates/hosts/phoenix-api/src/lib.rs` (**frozen until G5**),
  `crates/hosts/phoenix-cli/src/server/serve.rs` (**frozen until G6**).
- **Depends:** every Wave 5/6 section task complete with its zero-dependents
  proof; RC-7-03 green.
- **Steps:**
  1. Prove each section has no boot-only reader left (`rg` per Arch §4.2).
  2. Remove the fallback arms, then the `boot_config` field, then the
     process-wide slot (`rg 'runtime_config_slot::current'` matches only the
     module itself).
  3. Keep the restart-bound sections in a documented `RestartBound` adapter.
- **Tests to write:** the full suite; the `rg` proofs are recorded in the
  task commit.
- **Acceptance:** no handler reads `state.config.<runtime section>`; the
  kernel slot is deleted; the full matrix remains green.
- **Verify:** `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-api -p phoenix-cli -j 1`

---

## 4. Parallelization map

### 4.1 Frozen files and their exact gates

| Frozen file | Queued commit | Gate command (with `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) |
|---|---|---|
| `crates/hosts/phoenix-cli/src/server/serve.rs` | `893bb2f6` | `cargo check -p phoenix-cli` |
| `crates/hosts/phoenix-cli/src/server/store.rs` | `51f7edcc` | `cargo check -p phoenix-cli` |
| `crates/hosts/phoenix-api/src/lib.rs` | `f4240b08` | `cargo check -p phoenix-api` |
| `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs` | `2678b096` | `cargo test -p phoenix-surreal-engine` |

No task in this plan edits a frozen file before its gate is recorded in the
gates evidence file.

### 4.2 Classification

| Class | Tasks | Meaning |
|---|---|---|
| **Parallel-safe now [PS]** | RC-5-08 (frontend), RC-7-02 (deploy/packaging JS) | No cargo and no frozen file; can start immediately. |
| **Gated [G]** | RC-0-01, RC-1-01..05, RC-2-01..05, RC-3-01..06, RC-4-01..04, RC-5-01..07, RC-5-09, RC-6-01..03, RC-7-01, RC-7-03..06 | Waits for its gate; after the gate, tasks with disjoint files may run in parallel. |

Counts: **39 tasks** (RC-5-08 and RC-5-09 split the UI work), **8 waves**,
**2 fully parallel-safe now**, **37 gated**.

The inert-file window is closed: every planned inert file is already
committed (`e533a906`, `102dc334`, `0952557a`, `44a04a57`, `8e18d1ae`,
`43824712`). No new inert file is needed; the remaining parallel-safe work is
the frontend and the deploy/packaging scripts.

### 4.3 File ownership (collision rule)

| File | Owner task |
|---|---|
| `runtime_config/{mod,handle,view}.rs` | RC-1-01 |
| `phoenix-api-kernel/src/{lib,runtime_config_slot}.rs` | RC-2-01, then RC-2-04 |
| `phoenix-api/src/lib.rs` | RC-1-04, then RC-2-02, RC-2-04, RC-3-02, RC-3-03, RC-5-04, RC-5-09, RC-7-05, RC-7-06 (sequential) |
| `phoenix-api/src/routes/admin_config.rs` | RC-1-04, then RC-2-04, RC-3-06, RC-7-05 |
| `phoenix-cli/src/server/serve.rs` | RC-2-03, then RC-2-05, RC-3-02, RC-3-03, RC-4-02, RC-4-04, RC-5-03, RC-5-05, RC-5-06, RC-5-07, RC-7-06 (sequential) |
| `phoenix-cli/src/server/runtime_config_boot.rs` | RC-1-05, then RC-2-03, RC-2-05, RC-3-02, RC-3-03 |
| `phoenix-models/src/{router,runtime_catalog,credential_layer}.rs` | RC-1-03, then RC-3-04, RC-3-05 |
| `phoenix-plugins/src/{registry,plugin_registry_handle}.rs` | RC-1-02, then RC-4-01 |
| `phoenix-host-composition/src/lib.rs` | RC-4-01 |
| `phoenix-supervisor/src/{lib,supervisor}.rs` | RC-4-03 |
| `phoenix-surreal-engine/src/{config,connection/mod}.rs` | RC-5-01 |

One owner per file at a time; handoff only after the owner task's commit and
gate are recorded.

---

## 5. Rules

These are binding for every task in this plan.

1. **No feature deletion.** Every existing capability keeps a working path
   until its replacement is verified. Adapters are deleted only after the
   zero-dependents proof (Arch §4.2/§4.3).
2. **Stable plugin IDs, routes, tools and models.** No task renames a plugin
   id, an HTTP route, a tool name or a model id. Versioned layers change what
   serves an id, never the id.
3. **Adapters before deletion.** `ConfigView`/`RuntimeConfigState` and the
   kernel slot are adapters; remove them only in RC-7-06.
4. **External SurrealDB only.** No `kv-mem`, `kv-surrealkv`, `embedded-db`,
   `mem://` or local-file datastore in any manifest, test or code path. Tests
   use an isolated namespace on the real service
   (`powershell/tests/Run-IsolatedDbTests.ps1`) or pure logic.
5. **Append-only migrations.** Never edit `0102_bot_settings.surql`,
   `0103_runtime_config.surql` or any applied migration. New schema is a new
   file.
6. **Never edit `phoenix.toml`, `.env` or `operator.toml`.** They are read-only
   to tooling. Propose patches in docs; runtime writes go to the admin store.
7. **Never weaken or delete tests.** If a test premise is stale, update it to
   the canonical behaviour and say so explicitly.
8. **One cargo at a time.** `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`; the gate lane
   is the lock. No parallel cargo, including from [PS] tasks that happen to
   need one.
9. **Secrets are references.** A snapshot stores `SecretRef`, never a value.
   No admin response, log, error or audit row contains a secret value.
10. **Evidence before claims.** Every task ends with the exact command and its
    recorded result; a `wip` commit is unverified until its gate is green.

---

## 6. Definition of done

The program is done when all of the following hold on one build:

- [ ] Every gate G1-G10 has a recorded green row (command, exit code, tree
      hash, output summary) in the gates evidence file; G11 is recorded or
      explicitly deferred.
- [ ] Every `wip(...)` commit in the runtime-config dependency graph is either
      verified or has a filed failure with a fix task.
- [ ] `RuntimeConfig` is the single source for every true-runtime section;
      `ConfigCoordinator` is the only writer; readers never hold a lock
      across an `await`.
- [ ] The watcher covers models, providers, operator selections and plugin
      enablement with debounce, validate, keep-last-good and backoff.
- [ ] Admin API: owner/operator auth, optimistic versions (409), audit on
      every write, redacted reads, no secret in any response.
- [ ] Credential pools rotate and fail over; a 401 fails over, all-exhausted
      is one clear error, the old key never appears in logs.
- [ ] Plugin enable/disable and a broken import are verified live; old layers
      keep serving in-flight work.
- [ ] Restart-bound honesty: a port change returns `applies_on_restart`, the
      running process is unchanged, exactly one deliberate restart happens.
- [ ] Embedded assets (context-management, tray, visualiser, themes) load
      from disk with an embedded fallback.
- [ ] Migrations 0102/0103 verified on the external service; deploy profile
      and packaging paths match every reader.
- [ ] Backup and restore rehearsed into an isolated namespace with recorded
      evidence.
- [ ] API authentication and token rotation verified; no anonymous admin
      access.
- [ ] The full matrix V-01..V-20 passes on one build; frontend suites and
      typecheck are green.
- [ ] `boot_config` and the kernel slot are deleted; the zero-dependents
      proofs are committed.
- [ ] No embedded database anywhere; `phoenix.toml`, `.env` and
      `operator.toml` are unchanged by tooling.

---

*End of plan. Except where §1.4 records a verified gate, nothing here is a
claim that a gate has run.*
