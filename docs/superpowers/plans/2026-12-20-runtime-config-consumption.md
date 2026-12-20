# Runtime Configuration Consumption Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make runtime configuration reload real in the API process: one coordinator shared from boot, and an admin reload endpoint that applies or rejects through it honestly.

**Architecture:** The file watcher (`RuntimeConfigBoot`) already validates and publishes snapshots into a `ConfigCoordinator`, but `phoenix-api` builds a second coordinator from the boot `Config` (`crates/hosts/phoenix-api/src/lib.rs:731` -> `runtime_config_state.rs:99-102`), so reloads never reach routes; the admin reload endpoint has no hook and always answers `not_applied` (`admin_config.rs:303-324`). Task 1 carries the boot coordinator through `Extras` into `RuntimeConfigState`. Task 2 adds a reload hook to the admin route so it returns `applied`/`rejected` from that same coordinator.

**Tech Stack:** Rust 2021 (MSRV 1.87), axum, tokio, serde_json, `phoenix-config` `runtime_config` (`ConfigCoordinator`, `RuntimeConfig`, `SectionError`).

**Spec:** `.superpowers/sdd/dynamic-coding-runtime/workstream-b-findings.md` (repo survey, 2026-12-20) plus `docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md`.

## Global Constraints

- Phoenix uses one external SurrealDB server; never add embedded storage features. DB-backed admin tests use `powershell/tests/Run-IsolatedDbTests.ps1`, never the live store.
- No `#[allow]`/`#![allow]`/`#[expect]`/lint overrides, no `unsafe`, no `unwrap`/`expect`/`panic!` in production code; tests follow each crate's existing conventions.
- Never weaken or delete tests.
- One source of truth: the `ConfigCoordinator` is the only runtime config authority in the API process; never construct a second one from boot when a live handle exists.
- Cargo gates: `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`. New matrix: `$env:CARGO_BUILD_WARNINGS='deny'` for `cargo check --workspace --all-targets --locked`, Clippy `-D warnings`, the PowerShell rustdoc gate (`--locked`), and `cargo check -p phoenix-cli --no-default-features --locked`.
- The workspace gates are red on pre-existing `phoenix-storage-*` compile errors at HEAD; report exit codes, never hide them. `rustdoc.exe` is missing on this host: record the doc gate as unverified.
- Stage and commit only each task's files.

## Review Focus

1. A reload published by the boot watcher still not visible through the API state (the exact bug this plan exists for) - Task 1.
2. A second `ConfigCoordinator::new`/`from_boot` path left alive in the API router - Task 1.
3. The admin reload reporting success when the coordinator rejected the candidate - Task 2.
4. The admin reload changing behavior when no hook is installed (must stay `not_applied`) - Task 2.
5. A rejected candidate leaving the previous snapshot live and its version unchanged - Task 2.

---

### Task 1: One runtime-config authority for the API

**Files:**
- Modify: `crates/hosts/phoenix-api-kernel/src/lib.rs` (`Extras`, around line 636)
- Modify: `crates/hosts/phoenix-api-kernel/src/runtime_config_state.rs` (construction at lines 99-102)
- Modify: `crates/hosts/phoenix-api/src/lib.rs` (line 731)
- Modify: `crates/hosts/phoenix-cli/src/server/serve.rs` (the `Extras` literal around lines 1991-2002; `RuntimeConfigBoot` starts at line 604)

**Interfaces:**
- Consumes: `RuntimeConfigBoot::handle()` (`crates/hosts/phoenix-cli/src/server/runtime_config_boot.rs:196-198`) and `phoenix_config::runtime_config::ConfigCoordinator`.
- Produces:
  - `Extras` gains `pub runtime_config: Option<std::sync::Arc<phoenix_config::runtime_config::ConfigCoordinator>>`.
  - `RuntimeConfigState::from_coordinator(coordinator: std::sync::Arc<ConfigCoordinator>) -> Self`; `from_boot` stays for the `None` fallback.
  - `router_with_extras` uses the coordinator when present and `from_boot` otherwise.

- [ ] **Step 1: Write the failing test**

In `runtime_config_state.rs` tests: build a `ConfigCoordinator::new(RuntimeConfig::default())`, apply a valid changed candidate with `ReloadSource::AdminApi`, then build the state with `from_coordinator(coordinator.clone())` and assert `state.view().version == coordinator.version()` and that a changed value is visible. Also assert that a second `apply` is visible through the same state without rebuilding it.

Use the existing test helpers in `coordinator.rs` tests for a valid snapshot if they are `pub(crate)`; otherwise construct the same minimal valid `RuntimeConfig` locally. No `unwrap`/`expect`/`panic!` in production code; follow the module's test style.

- [ ] **Step 2: Run the test to verify it fails**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api-kernel runtime_config -j 1`
Expected: FAIL to compile - `from_coordinator` does not exist.

- [ ] **Step 3: Implement**

Add the `Extras` field (Default `None`), `from_coordinator` (store the `Arc` and read `snapshot()` on each accessor exactly like the existing state does), and switch `phoenix-api/src/lib.rs:731` to the coordinator when `extras.runtime_config` is `Some`. In `serve.rs`, pass `runtime_config_boot.handle()` into the `Extras` literal. Keep `from_boot` for the `None` case so tests and other hosts are unchanged.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api-kernel runtime_config -j 1`
Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api runtime_config_state -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if this run is authorized to commit)**

```bash
git add crates/hosts/phoenix-api-kernel/src/lib.rs crates/hosts/phoenix-api-kernel/src/runtime_config_state.rs crates/hosts/phoenix-api/src/lib.rs crates/hosts/phoenix-cli/src/server/serve.rs
git commit -m "feat(runtime-config): share the boot coordinator with the API"
```

---

### Task 2: Admin reload applies through the coordinator

**Files:**
- Modify: `crates/hosts/phoenix-api/src/routes/admin_config.rs` (reload handler, lines 303-324)
- Modify: `crates/hosts/phoenix-api-kernel/src/lib.rs` (the reload hook type, next to `Extras`)
- Test: `#[cfg(test)] mod tests` in `admin_config.rs`

**Interfaces:**
- Consumes: `ConfigCoordinator::apply(candidate, ReloadSource::AdminApi) -> Result<Applied, ReloadRejected>` and `SectionError`.
- Produces:
  - `#[async_trait::async_trait] pub trait RuntimeConfigReload: Send + Sync { async fn reload(&self) -> Result<u64, Vec<SectionError>>; }`
  - The route reads `Option<axum::Extension<Arc<dyn RuntimeConfigReload>>>`:
    - hook present and `Ok(version)` -> `{"applied": true, "version": version}`
    - hook present and `Err(errors)` -> `{"applied": false, "rejected": [errors...]}`
    - no hook -> the current `not_applied` response, byte-for-byte unchanged.

- [ ] **Step 1: Write the failing tests**

Three route tests (use the module's existing router/test helpers and a stub implementing `RuntimeConfigReload`):
1. `Ok(7)` -> status 200, body `applied == true`, `version == 7`.
2. `Err(vec![SectionError { section: Section::ModelCatalog, reason: "bad model".into() }])` -> `applied == false`, one rejected entry naming `model_catalog` and `bad model`.
3. No extension -> the existing `not_applied` body (pin it verbatim).

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api admin_config -j 1 -- --skip surreal`
Expected: FAIL - the hook type does not exist.

- [ ] **Step 3: Implement**

Define the trait in `phoenix-api-kernel` (re-export it), implement the handler decision table above, and keep the response shapes stable. Do not call `ConfigCoordinator::apply` directly from the route: the hook is the seam so the coordinator stays owned by the boot/service side.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-api admin_config -j 1 -- --skip surreal`
Expected: PASS (the DB-backed tests are covered separately by the isolated-store run).

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/hosts/phoenix-api/src/routes/admin_config.rs crates/hosts/phoenix-api-kernel/src/lib.rs
git commit -m "feat(runtime-config): apply admin reloads through the coordinator"
```

---

## Follow-on (not this plan)

`phoenix config models reload` still targets the model-config plugin authority (`crates/hosts/phoenix-host-composition/src/model_config_plugin.rs:184-205` -> `ModelConfigHandle::reload()`), not the runtime coordinator. Reconciling the two authorities is architecture risk R1 in `docs/superpowers/specs/2026-12-06-runtime-config-integration-architecture.md:867` and needs its own plan.

## Final Verification

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo test -p phoenix-api-kernel -j 1
cargo test -p phoenix-api -j 1 -- --skip surreal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-api -j 1 admin_config"
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```

Workspace gates are currently red on pre-existing `phoenix-storage-*` errors: record exact exit codes. The doc gate is unverified while `rustdoc.exe` is missing.
