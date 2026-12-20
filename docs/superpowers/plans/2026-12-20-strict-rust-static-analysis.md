# Strict Rust static-analysis setup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Phoenix's strict rustc/Clippy/rustdoc lint matrix actually apply to every workspace member and pass, and prove every feature configuration type-checks.

**Architecture:** Ratchet, not big bang. First restore a trustworthy baseline (toolchain docs component, nextest profile, fix the current compile errors). Then opt crates into `[workspace.lints]` one increment at a time, fixing every finding at source and recording monotonic counters in a ratchet script. Finally run the exhaustive feature matrix with `cargo-hack` and the documentation gates.

**Tech Stack:** Rust 1.100.1 (pinned), Cargo, Clippy, rustdoc, cargo-nextest, cargo-hack, Node.js scripts (existing QA convention), PowerShell gates.

**Spec:** `docs/superpowers/specs/2026-12-20-strict-rust-static-analysis-design.md`

## Global Constraints

- Toolchain: Rust **1.100.1** (pinned by `rust-toolchain.toml` and `config/versions.json`); MSRV floor **1.87**; edition 2021.
- **No bypasses, ever:** no `#[allow]`, no `-A`, no `--cap-lints allow/warn`, no `RUSTC_BOOTSTRAP`, no `-Z` on stable, no `unsafe` shortcuts, no deleted or weakened tests. A narrow `#[expect(reason)]` only through the repository's reviewed baseline-diff policy.
- One Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.
- External SurrealDB only; DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1`.
- Preserve the concurrent lane's uncommitted work. Never rewrite another lane's history.
- **No commits** unless the operator explicitly authorizes them. Checkpoints record evidence instead.
- Every gate reports its exact command, feature set, target and exit code. An unrun gate is never reported as passed.

## Review Focus

- A crate that only compiles with its default features (feature-gated modules/deps) - the `cargo-hack` matrix is what catches it.
- A crate left half-opted-in to `[workspace.lints]` (manifest changed, findings not fixed) - breaks the strict gate for everyone; increments must finish or be reverted.
- Lints triggered by macro expansion or generated code (e.g. `SurrealValue` derives, `thiserror`) - fix at the call site or take a reviewed policy decision; never suppress.
- `cfg(windows)` / `cfg(unix)` code that only compiles on the host - the Linux cross-target check is the only compile-time evidence.
- Test-only code tripping `unwrap_used`/`unused` despite `clippy.toml`'s test allowances - fix the test or the code, never add an attribute.

---

## Task 0: Confirm the storage lane has settled (blocking prerequisite)

**Files:** none (read-only check).

**Interfaces:**
- Consumes: nothing.
- Produces: a recorded revision + status snapshot that Tasks 2 and 3 run against.

- [ ] **Step 1: Snapshot** - run `git rev-parse HEAD` and `git status --short`, save both to `$env:TEMP\phoenix-settle-1.txt`.
- [ ] **Step 2: Check again after real work** - before starting any storage task, re-run the same two commands into `$env:TEMP\phoenix-settle-2.txt`, then `Compare-Object (Get-Content $env:TEMP\phoenix-settle-1.txt) (Get-Content $env:TEMP\phoenix-settle-2.txt)`. Expected: no differences. (If the operator or the handoff note says the lane is done, that also settles it.)
- [ ] **Step 3: Decide** - if there are differences, the lane is still active: skip storage tasks, run Tasks 1, 4 and 5 only, and report. If identical, record the revision in the Evidence log and continue.

## Task 1: Restore the rustdoc gate locally

**Files:**
- Modify: none (toolchain component only).

**Interfaces:**
- Consumes: nothing.
- Produces: a working `rustdoc.exe` for every later doc/doctest step.

- [ ] **Step 1: Reproduce the failure** - run `rustdoc --version`. Expected today: error "'rustdoc.exe' is not installed for the toolchain '1.100.1-x86_64-pc-windows-msvc'".
- [ ] **Step 2: Install the component** - run `rustup component add rustc --toolchain 1.100.1-x86_64-pc-windows-msvc`. Expected: "installing component 'rustc'".
- [ ] **Step 3: Verify** - run `rustdoc --version`. Expected: `rustdoc 1.100.1 (...)`, exit 0.
- [ ] **Step 4: Verify a real doc build** - run `$env:RUSTDOCFLAGS='-D warnings'; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo doc -p phoenix-usage-types --no-deps --locked -j 1`. Expected: exit 0.
- [ ] **Step 5: Record** - append the command, exit code and toolchain revision to the Evidence log.

## Task 2: Fix the current workspace compile errors

**Files:**
- Modify (at source, after Task 0): the failing call sites in
  `crates/platform/storage/phoenix-storage-{company,evolution,memory-graph,misc,swarm,work}-repos/`,
  `crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs`,
  and the uncommitted `crates/platform/storage/phoenix-storage-memory-records/src/repositories/session_search.rs`.

**Interfaces:**
- Consumes: Task 0's recorded revision.
- Produces: a workspace that compiles, which every later task requires.

- [ ] **Step 1: Reproduce the first failure** - run `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo check -p phoenix-storage-work-repos --all-targets --locked -j 1 2>&1 | Tee-Object $env:TEMP\phoenix-work-repos.log; exit $LASTEXITCODE`. Expected: FAIL with E0599 `Self::storage_error` not found.
- [ ] **Step 2: Fix the missing helper errors at source** - in each repository that calls `Self::storage`/`Self::storage_error`, use the canonical helper (`phoenix_storage_contracts::repositories::common::storage_error` for `SurrealError`, or the repository's own typed helper where one exists). Do not add a new `#[allow]` and do not add a dummy helper that hides the type mismatch. Keep the existing error kinds.
- [ ] **Step 3: Re-run the same crate** - `cargo check -p phoenix-storage-work-repos --all-targets --locked -j 1`. Expected: exit 0.
- [ ] **Step 4: Fix the remaining failing crates one at a time** - repeat Steps 1-3 for `phoenix-storage-company-repos`, `phoenix-storage-evolution-repos`, `phoenix-storage-memory-graph`, `phoenix-storage-misc-repos`, `phoenix-storage-swarm-repos`, `phoenix-surreal-engine`. For E0061 in `phoenix-surreal-engine/src/connection/mod.rs:4024`, inspect the surrounding test and supply the argument the current signature needs (`&[String]` tables) or update the call to the new API - never delete the test. For the E0252 in `phoenix-storage-evolution-repos/src/repositories/proactive_repository.rs`, delete the duplicate import (keep the canonical one).
- [ ] **Step 5: Verify the whole workspace with warnings denied** - run `$env:CARGO_BUILD_WARNINGS='deny'; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo check --workspace --all-targets --locked -j 1 2>&1 | Tee-Object $env:TEMP\phoenix-strict-check.log; exit $LASTEXITCODE`. Expected: exit 0 and zero `warning:` lines from workspace crates.
- [ ] **Step 6: Record** - append the commands, exit codes and the remaining-warning count to the Evidence log.

## Task 3: Remove the dead code and unused dependencies

**Files:**
- Modify: `crates/platform/storage/phoenix-storage-memory-records/src/repositories/session_search.rs`
- Modify: `Cargo.toml` (remove 8 unused workspace deps)
- Modify: `crates/plugins/agents/phoenix-context-management/Cargo.toml`, `crates/kernel/phoenix-events/Cargo.toml`, `crates/platform/network/phoenix-outbound-proxy/Cargo.toml`

**Interfaces:**
- Consumes: Task 2's clean workspace.
- Produces: a warnings-denied baseline with no dead code.

- [ ] **Step 1: Inspect the dead method** - read `session_search.rs` around `thread_summary_batch` and search the workspace for callers: `rg -n "thread_summary_batch" crates`. If a pending report/handoff says it is about to be wired, wire it; otherwise remove it. Never add `#[allow(dead_code)]`.
- [ ] **Step 2: Remove unused workspace dependencies** - for each of `phoenix-context-management`, `phoenix-desktop-hud`, `phoenix-file-search`, `phoenix-grounding`, `phoenix-outbound-proxy`, `phoenix-sanitization`, `phoenix-sdk-types`, `phoenix-speech`: confirm no member references it (`rg -n "<name>\.workspace" crates`), then delete its line from `[workspace.dependencies]`.
- [ ] **Step 3: Remove unused crate dependencies** - delete `include_dir` from `phoenix-context-management`, and `phoenix-core` from `phoenix-events` and `phoenix-outbound-proxy` manifests (confirmed unused by Cargo).
- [ ] **Step 4: Verify** - rerun Task 2 Step 5. Expected: exit 0, and Cargo reports no `unused workspace dependency`, `unused dependency`, or `unused workspace dependency` warnings.
- [ ] **Step 5: Record** - evidence log entry.

## Task 4: Add the nextest CI profile

**Files:**
- Create: `.config/nextest.toml`

**Interfaces:**
- Consumes: nothing.
- Produces: a real `ci` profile used by `bacon.toml` and CI (`--profile ci`).

- [ ] **Step 1: Write the config**

```toml
[profile.ci]
# Keep running after a failure so one run reports the whole suite.
fail-fast = false
# Warn on tests over 2 minutes, terminate after 3 periods (6 minutes).
slow-timeout = { period = "120s", terminate-after = 3 }

[profile.ci.junit]
path = "junit.xml"
```

- [ ] **Step 2: Verify the profile is loaded** - run `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo nextest show-config version --profile ci`. Expected: exit 0.
- [ ] **Step 3: Verify it runs** - run `cargo nextest list -p phoenix-usage-types --profile ci --locked --build-jobs 1`. Expected: exit 0 and a test list.
- [ ] **Step 4: Record** - evidence log entry.

## Task 5: Strictness ratchet script

**Files:**
- Create: `scripts/qa/rust-strictness-ratchet.mjs`
- Create: `scripts/qa/rust-strictness-baseline.json`
- Test: `scripts/qa/rust-strictness-ratchet.test.mjs`
- Modify: `scripts/integrity/pre-commit.ps1` (call the ratchet after the bypass check)

**Interfaces:**
- Consumes: Task 1-4 baseline (7 lint-inheriting members, current unsafe/forbid counts).
- Produces: `node scripts/qa/rust-strictness-ratchet.mjs` exit 0 when no metric regressed; `--update` that only tightens the baseline.

- [ ] **Step 1: Write the failing test** - `rust-strictness-ratchet.test.mjs` with `node:test` covering: (a) a member without `[lints] workspace = true` counts as non-inheriting; (b) a lower inheritor count than the baseline exits non-zero; (c) a higher count passes and `--update` raises the baseline; (d) a crate with zero unsafe sites and no `#![forbid(unsafe_code)]` is reported.
- [ ] **Step 2: Run it and see it fail** - `node --test --test-concurrency=1 scripts/qa/rust-strictness-ratchet.test.mjs`. Expected: FAIL (module missing).
- [ ] **Step 3: Implement the script** - read workspace members from `cargo metadata --locked --format-version 1 --no-deps`, count members whose manifest matches `(?m)^\[lints\]\s*$` followed by `workspace = true`, scan `src/**.rs` for `unsafe` occurrences and `#![forbid(unsafe_code)]`, and compare against the JSON baseline. Policy: inheritor count and forbid coverage may only increase. Unsafe sites and lint suppressions are ratcheted by the existing `scripts/qa/rust-bypass-check.mjs`; this script does not duplicate that baseline. `--update` writes the tighter values only.
- [ ] **Step 4: Run the test again** - same command. Expected: PASS.
- [ ] **Step 5: Run the script for real** - `node scripts/qa/rust-strictness-ratchet.mjs`. Expected: exit 0 with a summary line reporting member count, lint inheritors, non-inheritors, missing forbid coverage, crates with unsafe sites and total unsafe sites (suppressions are reported by the bypass check).
- [ ] **Step 6: Wire into pre-commit** - add `node scripts/qa/rust-strictness-ratchet.mjs` to `scripts/integrity/pre-commit.ps1` right after the bypass check, with the same exit-on-failure handling.
- [ ] **Step 7: Record** - evidence log entry.

## Task 6: Opt the contracts crates into the lint matrix

**Files:**
- Modify: every `crates/contracts/*/Cargo.toml` that does not yet inherit.
- Modify: `scripts/qa/rust-strictness-baseline.json` after each crate goes clean.

**Interfaces:**
- Consumes: Task 5's ratchet.
- Produces: a clean, inheriting contracts group; the same increment recipe is used by Tasks 7-10.

- [ ] **Step 1: Inventory first** - run `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo clippy --workspace --all-targets --locked -j 1 --keep-going 2>&1 | Tee-Object $env:TEMP\phoenix-clippy-inventory.log` (no `-D` yet), then group findings by crate and lint. This is the prioritization baseline, not a gate.
- [ ] **Step 2: Per crate that does not already inherit, in this order:** `phoenix-usage-types`, `phoenix-model-config`, `phoenix-provider-formats`, `phoenix-provider-types`, `phoenix-provider-contracts`, `phoenix-agent-types-incident`, `phoenix-agent-types-platform`, `phoenix-tui-session`, `phoenix-sdk-types`, `phoenix-desktop-types`, `phoenix-agent-types`:
  1. Add `[lints]` + `workspace = true` at the end of the manifest.
  2. Run `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo clippy -p <crate> --all-targets --locked -j 1 -- -D warnings`.
  3. Fix every finding at source (typed errors, no `unwrap`/`expect`/`panic`, no wildcard imports, no lossy casts). Never add an attribute.
  4. Re-run step 2 until exit 0.
  5. Run `node scripts/qa/rust-strictness-ratchet.mjs --update`. Expected: baseline raised by one.
- [ ] **Step 3: Verify the group** - run the same Clippy command for each crate in one PowerShell loop and record each exit code.
- [ ] **Step 4: Record** - evidence log entry with each crate and exit code.

## Task 7: Opt the kernel and platform crates into the lint matrix

**Files:**
- Modify: every `crates/kernel/*/Cargo.toml` and `crates/platform/**/Cargo.toml` that does not yet inherit.
- Modify: `scripts/qa/rust-strictness-baseline.json`.

**Interfaces:**
- Consumes: Task 6's recipe and ratchet state.
- Produces: a clean kernel/platform group.

- [ ] **Step 1: Apply the Task 6 Step 2 recipe** to each non-inheriting member under `crates/kernel/` and `crates/platform/`. Work strictly one crate at a time; never leave a crate opted-in but failing.
- [ ] **Step 2: Verify each crate** - record the exit code of `cargo clippy -p <crate> --all-targets --locked -j 1 -- -D warnings`.
- [ ] **Step 3: Record** - evidence log entry with the crate list and exit codes.

## Task 8: Opt the plugin crates into the lint matrix

**Files:**
- Modify: every `crates/plugins/**/Cargo.toml` that does not yet inherit.
- Modify: `scripts/qa/rust-strictness-baseline.json`.

**Interfaces:**
- Consumes: Task 6's recipe and ratchet state.
- Produces: a clean plugins group.

- [ ] **Step 1: Apply the Task 6 Step 2 recipe** to each non-inheriting member under `crates/plugins/`, one crate at a time.
- [ ] **Step 2: Verify each crate** - record the exit code.
- [ ] **Step 3: Record** - evidence log entry.

## Task 9: Opt the host crates into the lint matrix

**Files:**
- Modify: every `crates/hosts/**/Cargo.toml` that does not yet inherit.
- Modify: `scripts/qa/rust-strictness-baseline.json`.

**Interfaces:**
- Consumes: Task 6's recipe and ratchet state.
- Produces: the full 174/174 inheritance state.

- [ ] **Step 1: Apply the Task 6 Step 2 recipe** to each non-inheriting member under `crates/hosts/`, one crate at a time.
- [ ] **Step 2: Verify the final state** - `node scripts/qa/rust-strictness-ratchet.mjs` prints `lint-inheritors=174`.
- [ ] **Step 3: Run the authoritative gate** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo strict-clippy`. Expected: exit 0.
- [ ] **Step 4: Record** - evidence log entry.

## Task 10: Extend the workspace lint table

**Files:**
- Modify: `Cargo.toml` (`[workspace.lints.rustdoc]`, optional rust lints)
- Modify: `scripts/qa/rust-strictness-baseline.json`

**Interfaces:**
- Consumes: Task 9's 174/174 clean state.
- Produces: the wider lint surface the design approved.

- [ ] **Step 1: Add the rustdoc table**

```toml
[workspace.lints.rustdoc]
all = "warn"
```

- [ ] **Step 2: Run the doc gate with warnings denied** - `$env:RUSTDOCFLAGS='-D warnings'; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo doc --workspace --no-deps --locked -j 1`. Expected: exit 0 after fixing every finding at source.
- [ ] **Step 3: Decide `unused_crate_dependencies` per crate** - for a crate whose feature matrix is green (Task 12) and has no platform/macro-only dependency false positive, add `unused_crate_dependencies = "warn"` to its manifest's lint override and fix findings. Record the reason for each crate left out.
- [ ] **Step 4: Verify the ratchet** - `node scripts/qa/rust-strictness-ratchet.mjs --update` then `node scripts/qa/rust-strictness-ratchet.mjs`. Expected: exit 0.
- [ ] **Step 5: Record** - evidence log entry.

## Task 11: Per-feature compile matrix with cargo-hack

**Files:**
- Create: `docs/superpowers/plans/strictness/cargo-hack-feature-report.md` (results and documented exclusions)
- Modify: `powershell/build/install-rust-tools.ps1` (pin `cargo-hack`)

**Interfaces:**
- Consumes: Task 9's clean default-feature build.
- Produces: a per-crate feature report and a list of genuinely broken feature gates.

- [ ] **Step 1: Install** - `cargo install --locked cargo-hack` (record the version).
- [ ] **Step 2: Run per group, one crate at a time** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo hack check -p <crate> --each-feature --no-dev-deps -j 1`.
- [ ] **Step 3: Fix each failure at source** - a feature must gate the code and its dependencies correctly; if a feature is obsolete, remove it from the manifest and code rather than excluding it.
- [ ] **Step 4: Document exclusions** - only genuinely mutually exclusive features go in `--exclude-features`, with the reason in the report (e.g. the `compile_error!` in `phoenix-model-providers`).
- [ ] **Step 5: Record** - evidence log entry with per-crate exit codes and excluded sets.

## Task 12: Feature powerset, all-features, no-default and cross-target

**Files:**
- Modify: `docs/superpowers/plans/strictness/cargo-hack-feature-report.md`

**Interfaces:**
- Consumes: Task 11's report.
- Produces: the exhaustive matrix evidence.

- [ ] **Step 1: Powerset depth 2 per crate** - `cargo hack check -p <crate> --feature-powerset --depth 2 --no-dev-deps -j 1`. Cap each crate at 200 combinations, recording the cap in the report.
- [ ] **Step 2: All features where compatible** - `cargo check --workspace --all-features --all-targets --locked -j 1`; for crates with mutually exclusive features, run `cargo check -p <crate> --features <compatible set>` and document the exclusion.
- [ ] **Step 3: CLI no-default gate** - `cargo check -p phoenix-cli --no-default-features --locked -j 1`. Expected: exit 0.
- [ ] **Step 4: Linux cross-target check** - `rustup target add x86_64-unknown-linux-gnu --toolchain 1.100.1-x86_64-pc-windows-msvc`, then `cargo check --workspace --locked --target x86_64-unknown-linux-gnu -j 1`; list every blocked crate with its reason (the ubuntu CI job remains the Linux evidence).
- [ ] **Step 5: Record** - evidence log entry.

## Task 13: Documentation and doctest gates

**Files:**
- Modify: any crate with rustdoc/doctest findings.

**Interfaces:**
- Consumes: Task 1's rustdoc and Task 10's rustdoc lints.
- Produces: a green documentation gate.

- [ ] **Step 1: Doc build** - `$env:RUSTDOCFLAGS='-D warnings'; $env:CARGO_TARGET_DIR='C:\phx-t'; cargo doc --workspace --no-deps --locked -j 1`. Fix every finding at source (real intra-doc links, escaped generics, no `#[doc(hidden)]` dodges).
- [ ] **Step 2: Doctests** - `cargo test --workspace --doc --locked -j 1`. Fix failing doctests; if a doctest needs the database, run it through `powershell/tests/Run-IsolatedDbTests.ps1`.
- [ ] **Step 3: Verify both again** - record exit codes.
- [ ] **Step 4: Record** - evidence log entry.

## Task 14: Wire the new gates into pre-commit and CI

**Files:**
- Modify: `lefthook.yml` (add the Rust pre-commit job) or install `core.hooksPath`
- Modify: `.github/workflows/production-verification.yml`

**Interfaces:**
- Consumes: Tasks 5, 9, 11-13.
- Produces: enforcement so the ratchet cannot rot.

- [ ] **Step 1: Pre-commit** - add a lefthook job that runs `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/integrity/pre-commit.ps1` when staged files match `crates/**/*.rs` or `**/Cargo.toml` (the script already serializes on a busy Cargo).
- [ ] **Step 2: CI ratchet step** - add `node scripts/qa/rust-strictness-ratchet.mjs` to the verification job next to the existing bypass check.
- [ ] **Step 3: CI feature-matrix job** - add a separate ubuntu job (long timeout, pinned `cargo-hack`) running the per-feature matrix; start it non-blocking (`continue-on-error: false` only once findings are zero; until then report-only with the standard ratchet note).
- [ ] **Step 4: Verify YAML** - `node -e "require('fs');"` is not a YAML check; run `python -c "import yaml,sys; yaml.safe_load(open('.github/workflows/production-verification.yml'))"` if Python exists, otherwise validate with the editor's YAML parser and record that no automated YAML gate exists.
- [ ] **Step 5: Record** - evidence log entry.

## Task 15: Final verification

**Files:** none.

**Interfaces:**
- Consumes: every prior task.
- Produces: the release evidence set.

- [ ] **Step 1: Run the complete gate set, one command at a time, recording exit codes:**

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
cargo strict-clippy
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo test --workspace --doc --locked -j 1
node scripts/qa/rust-strictness-ratchet.mjs
node scripts/qa/rust-bypass-check.mjs
```

- [ ] **Step 2: Compare against the spec's goals** - every goal in the design doc must have a green command. Any blocked case is listed with its reason; it is never marked passed.
- [ ] **Step 3: Record** - write the final table (command, exit code, counts, revision, working-tree state) into the Evidence log and summarize it to the operator.

---

## Deferred (other scopes)

- **Scope B:** `cargo deny` remediation (147 wildcard path deps, 10 unmaintained crates, `surrealdb-cbor` license, duplicates), `cargo-machete`/`cargo-udeps`, `cargo-semver-checks`, `cargo-vet`, `typos`/`taplo`.
- **Scope C:** Miri, `cargo-careful`, sanitizers, loom, Kani, cargo-fuzz, cargo-mutants, `cargo-llvm-cov`.
- Whole-workspace `rustfmt` cleanup (291 files) as its own reviewed change.
- Edition 2024 migration.

## Evidence log

| Date | Task | Command | Exit | Notes |
|---|---|---|---|---|
| 2026-12-20 | baseline | `cargo check --workspace --all-targets --locked -j 1` (warnings denied) | 101 | first warning denied: dead `thread_summary_batch` |
| 2026-12-20 | baseline | `cargo check --workspace --all-targets --locked -j 1 --keep-going` | 101 | 76 coded errors in 7 crates |
| 2026-12-20 | baseline | `cargo fmt --all -- --check` | 101 | 291 files with drift |
| 2026-12-20 | baseline | `cargo deny check` | 7 | 147 wildcard, 10 unmaintained, 1 unlicensed |
| 2026-12-20 | Task 5 | `node --test --test-concurrency=1 scripts/qa/rust-strictness-ratchet.test.mjs` | 0 | 13/13 pass |
| 2026-12-20 | Task 5 | `node scripts/qa/rust-strictness-ratchet.mjs` | 0 | members=174 lint-inheritors=7 non-inheritors=167 missing-forbid=5 crates-with-unsafe=8 unsafe-sites=74 |
| 2026-12-20 | Task 5 | `powershell -File scripts/integrity/pre-commit.ps1` | 0 | both ratchets passed; fmt/clippy skipped while Cargo busy |
| 2026-12-20 | Task 5 | task review + scoped re-review | clean | 2 findings addressed (1 fixed, 1 ruled), no new breakage |
