# Full-strict Rust verification master plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Take Phoenix from "strict policy on paper" to every additive Rust check green: universal lint inheritance, exhaustive feature/target/doc coverage, a clean supply chain, and scoped runtime verification (UB, concurrency, proofs, fuzzing, mutation, coverage) - with no suppressions, no `unsafe` shortcuts and no compiler bypasses.

**Architecture:** Four stages, each a gate for the next. Stage 1 finishes the static core (the already-approved plan `2026-12-20-strict-rust-static-analysis.md` plus refinements from the deep analytics). Stage 2 cleans manifests and the dependency graph. Stage 3 adds runtime verifiers where they pay off. Stage 4 keeps the loop fast and machine-readable. Every stage is a ratchet: measured baseline, no growth, drive to zero.

**Tech Stack:** Rust 1.100.1 (pinned), Cargo, Clippy, rustdoc, cargo-nextest, cargo-hack, cargo-deny/audit/vet, cargo-machete/udeps, cargo-semver-checks, Miri, cargo-careful, loom, Kani, cargo-fuzz, proptest, cargo-mutants, cargo-llvm-cov, Node.js QA scripts, PowerShell gates, GitHub Actions.

**Specs:** `docs/superpowers/specs/2026-12-20-strict-rust-static-analysis-design.md` (Stage 1) and the research record in this conversation (Stages 2-4). Stage 1 is planned in detail in `docs/superpowers/plans/2026-12-20-strict-rust-static-analysis.md`; this master plan does not repeat its per-crate steps.

## Global Constraints

- Toolchain: Rust **1.100.1** pinned; MSRV floor **1.87**; edition 2021.
- **No bypasses, ever:** no `#[allow]`, no `-A`, no `--cap-lints allow/warn`, no `RUSTC_BOOTSTRAP`, no `-Z` on stable, no `unsafe` shortcuts, no deleted/weakened tests. A narrow `#[expect(reason)]` only through the reviewed baseline-diff policy.
- One Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.
- External SurrealDB only; DB-backed tests through `powershell/tests/Run-IsolatedDbTests.ps1`.
- Preserve concurrent lanes' uncommitted work; never rewrite their history.
- **No commits** unless the operator authorizes them; checkpoints record evidence instead.
- Every gate reports exact command, feature set, target and exit code. An unrun gate is never "passed": record it as blocked with the reason.
- Nightly-only tools (Miri, Kani, fuzz, sanitizers, `-Z` diagnostics) run in an advisory job or are recorded as blocked; they never replace the stable gate.
- Never add a dependency, `[patch]`, or version override merely to silence a finding.

## Review Focus

- A crate that compiles only with default features - `cargo-hack` is the only compile-time proof.
- A crate left half-opted-in to `[workspace.lints]` - it keeps the strict gate red; finish or revert the increment.
- A lint triggered by macro expansion or generated code (derives, `thiserror`) - fix at the source or take a reviewed policy decision, never an attribute.
- `cfg(windows)` / `cfg(unix)` code that only compiles on the host - cross-target check or CI OS matrix is the only evidence.
- A gate that quietly became report-only (`continue-on-error`, `-ReportOnly`, a filter matching nothing) - a gate that cannot fail is not a gate.

---

## Current state (2026-12-20)

- Stage 1's plan is approved and running. **Task 5 (strictness ratchet) is complete** and reviewed: `scripts/qa/rust-strictness-ratchet.mjs`, baseline `members=174 lint-inheritors=7 non-inheritors=167 missing-forbid=5 crates-with-unsafe=8 unsafe-sites=74`, wired into `scripts/integrity/pre-commit.ps1`, 13/13 Node tests.
- 7 of 174 members inherit `[workspace.lints]`.
- Workspace currently does not compile: 76 coded error occurrences in 7 storage/surreal-engine crates (in-flight lane).
- `cargo deny` red: 147 wildcard path deps, 10 unmaintained crates, 1 unlicensed crate, 128 duplicate warnings.
- `rustdoc.exe` missing locally; no `.config/nextest.toml` (added, unverified).
- 291 files of rustfmt drift; ~81 `#[allow]` attributes and 71 unsafe sites in `crates/` (stale reviewed baselines: 1,177 and 137).
- Installed: nextest, deny, audit, sccache, nightly toolchain. Missing: hack, machete, udeps, semver-checks, careful, llvm-cov, mutants, geiger, public-api, vet, fuzz, kani, bacon, watchexec, typos, taplo, miri component.

## Stage dependency map

| Stage | Needs | Produces |
|---|---|---|
| 1. Static core | Cargo slot, settled storage lane | green check + strict Clippy + feature matrix + docs |
| 2. Supply chain | Stage 1 check green (does not need Clippy) | green `cargo deny`/audit, clean manifests |
| 3. Runtime verification | Stage 1 tests green | Miri/careful/loom/Kani/fuzz/mutants/coverage results |
| 4. Feedback loop | Stage 1 | one-command diagnostics, editor/bacon/CI integration |

---

# Stage 1 - Static core (finish + refinements)

Detailed per-crate tasks live in `2026-12-20-strict-rust-static-analysis.md` (Tasks 0-15). These refinement tasks are new and follow the same increment/review rules.

## Task 1.1: Tighten the stale ratchet baselines

**Files:**
- Modify: `scripts/integrity/integrity-baseline.json`
- Modify: `scripts/qa/rust-bypass-baseline.json`

**Interfaces:**
- Consumes: the current tree (71 unsafe / 81 allow-expect; reviewed baselines 137 / 1,177).
- Produces: baselines that match reality, so future deltas are meaningful.

- [ ] **Step 1: Confirm the current delta** - `node scripts/integrity/check-integrity.mjs`. Expected: exit 0, `Totals delta: unsafe -66, allow/expect -1096`.
- [ ] **Step 2: Write the tightened baseline** - `node scripts/integrity/check-integrity.mjs --write` (if the CLI rejects `--write`, use the documented flag in its header). Then `node scripts/qa/rust-bypass-check.mjs --update-baseline`.
- [ ] **Step 3: Review the diff** - the baseline diff must contain only removals or unchanged entries; any added or replaced entry is a defect to investigate, not to accept.
- [ ] **Step 4: Verify** - re-run both checks. Expected: exit 0 with zero deltas.
- [ ] **Step 5: Record** - evidence log entry.

## Task 1.2: Mechanically enforce "no allow attributes"

**Files:**
- Modify: whichever crate sources carry the ~81 `#[allow]` attributes
- Modify: `Cargo.toml` (workspace Clippy table, only at the end)

**Interfaces:**
- Consumes: Task 1.1's accurate baseline.
- Produces: `clippy::allow_attributes` + `clippy::allow_attributes_without_reason` as deny lints.

- [ ] **Step 1: Inventory** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo clippy --workspace --all-targets --locked -j 1 -- -W clippy::allow_attributes -W clippy::allow_attributes_without_reason 2>&1 | Tee-Object $env:TEMP\phoenix-allow-lints.log`. Group findings by crate.
- [ ] **Step 2: Drive the count to zero, crate by crate** - for each `#[allow(lint)]`: delete it if the lint no longer fires; otherwise convert to `#[expect(lint, reason = "<why>")]` only when the code genuinely cannot change, or fix the underlying code. Never add a new attribute.
- [ ] **Step 3: Add the lints to the workspace table** - only when the count is zero:

```toml
allow_attributes = "deny"
allow_attributes_without_reason = "deny"
```

- [ ] **Step 4: Verify** - `cargo strict-clippy`. Expected: exit 0.
- [ ] **Step 5: Record** - evidence log entry.

## Task 1.3: MSRV verification

**Files:**
- Modify: `Cargo.toml` only if resolver policy must change (`resolver.incompatible-rust-versions`)

**Interfaces:**
- Consumes: `cargo-hack` from Task 11 of `2026-12-20-strict-rust-static-analysis.md`.
- Produces: proof that the 1.87 floor still builds, or a recorded blocker.

- [ ] **Step 1: Install the floor toolchain** - `rustup toolchain install 1.87-x86_64-pc-windows-msvc --profile minimal`.
- [ ] **Step 2: Check one crate first** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo hack check -p phoenix-core --rust-version --no-dev-deps -j 1`.
- [ ] **Step 3: Triage failures** - a failure in Phoenix code is a real MSRV bug to fix; a failure in a dependency is a lockfile/version-selection issue, fixed by pinning a compatible version (intentional lockfile change) or by an explicit documented MSRV policy decision - never by a lint cap.
- [ ] **Step 4: Run the workspace when the first crate is green** - `cargo hack check --workspace --rust-version --no-dev-deps -j 1`; record blocked crates.
- [ ] **Step 5: Record** - evidence log entry.

## Task 1.4: Advisory nightly diagnostics

**Files:**
- Modify: `.github/workflows/production-verification.yml` only when the job is added (Stage 4)

**Interfaces:**
- Consumes: nightly toolchain (installed).
- Produces: extra borrow/coherence diagnostics that never gate.

- [ ] **Step 1: Polonius probe** - `$env:RUSTFLAGS='-Zpolonius'; cargo +nightly check -p phoenix-core --locked -j 1`. Record every new error; they are advisory only.
- [ ] **Step 2: Next-solver coherence probe** - `$env:RUSTFLAGS='-Znext-solver=coherence'; cargo +nightly check -p phoenix-core --locked -j 1`. Record findings.
- [ ] **Step 3: Macro backtraces for a real error** - `$env:RUSTFLAGS='-Zmacro-backtrace'; cargo +nightly check -p phoenix-core --locked -j 1`. Note whether diagnostics improve; do not change code from this alone.
- [ ] **Step 4: Ruling** - any confirmed issue found only by these probes becomes a normal task fixed under the stable gate. Record which probes were useful.
- [ ] **Step 5: Record** - evidence log entry.

---

# Stage 2 - Supply chain and manifest truth (scope B)

## Task 2.1: Version every path dependency

**Files:**
- Modify: `Cargo.toml` (`[workspace.dependencies]` path entries)
- Modify: member manifests that spell `{ path = ... }` directly

**Interfaces:**
- Consumes: a green Stage 1 check.
- Produces: zero `wildcard` findings in `cargo deny`.

- [ ] **Step 1: Reproduce** - `cargo deny check bans 2>&1 | Tee-Object $env:TEMP\phoenix-deny-bans.log`. Expected: `error[wildcard] ... 147` total.
- [ ] **Step 2: Add versions** - for every path dependency add `version = "<that crate's package version>"` next to `path`. All current workspace crates are 0.1.0; verify each crate's `[package] version` instead of assuming.
- [ ] **Step 3: Verify** - `cargo deny check bans`. Expected: no `error[wildcard]` lines (duplicate warnings may remain).
- [ ] **Step 4: Verify the workspace still resolves** - `cargo metadata --locked --format-version 1 --no-deps`. Expected: exit 0.
- [ ] **Step 5: Record** - evidence log entry.

## Task 2.2: Advisory triage (10 unmaintained crates)

**Files:**
- Modify: `Cargo.lock` and dependent manifests for real upgrades
- Modify: `deny.toml` only for documented, reviewed risk decisions

**Interfaces:**
- Consumes: Task 2.1.
- Produces: a green advisories check or a written risk decision per crate.

The flagged crates: `instant`, `unsafe-libyaml`, `backoff`, `ttf-parser`, `zvariant`, `zbus_names`, `zvariant_derive`, `humantime`, `chrono`, `chrono-tz`.

- [ ] **Step 1: Find the parents** - for each: `cargo tree -i <crate> --workspace --locked`. Record direct vs transitive.
- [ ] **Step 2: Attempt upgrades** - `cargo update -p <crate>` (or upgrade the parent). A lockfile change is intentional: review it, then re-run Stage 1 check on the affected crates.
- [ ] **Step 3: Replace where the parent is ours** - if a Phoenix crate chooses the dependency directly, replace it with a maintained alternative.
- [ ] **Step 4: Risk decision where no option exists** - write the advisory ID, parent, expiry and owner in `deny.toml` with a comment, or record it as a deferred blocker. Never an unexplained `ignore`.
- [ ] **Step 5: Verify** - `cargo deny check advisories`. Expected: exit 0 or only documented decisions. Also `cargo audit`. Expected: no unhandled advisory.
- [ ] **Step 6: Record** - evidence log entry.

## Task 2.3: License truth

**Files:**
- Modify: `deny.toml`

**Interfaces:**
- Consumes: Task 2.1.
- Produces: a green licenses check with no guessed licenses.

- [ ] **Step 1: Reproduce** - `cargo deny check licenses`. Expected: `surrealdb-cbor 4.1.2 is unlicensed`, 2 `license-not-encountered` warnings, `tokio-tungstenite-wasm` no license field.
- [ ] **Step 2: Read the crate's license** - inspect `surrealdb-cbor`'s LICENSE file; if it is BUSL-1.1 like its siblings, add a `[[licenses.clarify]]` entry with the real file hash and a scoped `[[licenses.exceptions]]`.
- [ ] **Step 3: Drop unused allow entries** - the `license-not-encountered` warnings name entries no crate uses; remove them only if truly unused.
- [ ] **Step 4: Verify** - `cargo deny check licenses`. Expected: exit 0.
- [ ] **Step 5: Record** - evidence log entry.

## Task 2.4: Duplicate-version reduction

**Files:**
- Modify: `Cargo.lock` / dependent manifests

**Interfaces:**
- Consumes: Task 2.1.
- Produces: a reduced and documented duplicate set.

- [ ] **Step 1: List them** - `cargo tree --workspace --locked --duplicates 2>&1 | Tee-Object $env:TEMP\phoenix-duplicates.log`. Expected: 128 duplicate families (`cargo deny` count).
- [ ] **Step 2: Rank by cost** - biggest/riskiest first (crypto, TLS, serde, tokio, windows-sys).
- [ ] **Step 3: Unify where safe** - upgrade the older consumer or pin the newer version; re-run Stage 1 checks for affected crates after every lockfile change.
- [ ] **Step 4: Document intentional duplicates** - platform-only alternatives (windows vs unix) are fine; write why in `deny.toml`'s `multiple-versions` context or a short note.
- [ ] **Step 5: Verify** - `cargo deny check bans` exit 0 (warnings allowed only for documented families).
- [ ] **Step 6: Record** - evidence log entry.

## Task 2.5: Unused dependencies

**Files:**
- Modify: manifests flagged by the tools

**Interfaces:**
- Consumes: Task 2.1.
- Produces: no unused dependencies.

- [ ] **Step 1: Fast pass** - `cargo install --locked cargo-machete`, then `cargo machete`. It is imprecise: verify each hit with `rg -n "<crate>" <manifest dir>` before removing.
- [ ] **Step 2: Accurate pass** - `cargo install --locked cargo-udeps`, then `cargo +nightly udeps --workspace --all-targets` (requires nightly).
- [ ] **Step 3: Remove confirmed ones** - one manifest at a time, then check that crate.
- [ ] **Step 4: Verify** - `cargo machete` reports nothing and `cargo +nightly udeps` is clean.
- [ ] **Step 5: Record** - evidence log entry.

## Task 2.6: Public API and semver guard

**Files:**
- Create: `.github/workflows` step (Stage 4) or `scripts/qa/check-public-api.ps1`
- Create: a stored API baseline per contract crate

**Interfaces:**
- Consumes: Stage 1 green.
- Produces: API-diff detection for the contract crates.

- [ ] **Step 1: Decide the baseline** - these crates are private (`publish = false`), so use a git revision baseline (`<rev>`) rather than crates.io. Record the chosen revision.
- [ ] **Step 2: Install** - `cargo install --locked cargo-public-api`.
- [ ] **Step 3: Generate the baseline** - `cargo public-api -p <crate> > <baseline file>` for each contract crate; store under `qa/public-api/`.
- [ ] **Step 4: Write the check** - diff current vs baseline; a removal or signature change fails unless the baseline is deliberately updated in the same reviewed change.
- [ ] **Step 5: Verify** - run the check on an unmodified tree (exit 0) and after a temporary breaking edit (exit 1), then revert the edit.
- [ ] **Step 6: Record** - evidence log entry.

## Task 2.7: Supply-chain attestation decision (`cargo-vet`)

**Files:**
- Create: `supply-chain/` (only if adopted)

**Interfaces:**
- Consumes: Task 2.2-2.4.
- Produces: a recorded decision, not necessarily an adoption.

- [ ] **Step 1: Measure** - `cargo install --locked cargo-vet`, `cargo vet --version`, and estimate the unvetted crate count with `cargo vet init` in a scratch copy (never in the repo until adopted).
- [ ] **Step 2: Decide** - adopt only if the team commits to auditing; otherwise record `Ruling: cargo-vet deferred - requires an audit policy and owner; cargo-deny/audit already cover known advisories`.
- [ ] **Step 3: If adopted** - write the policy, run `cargo vet`, and add it to CI.
- [ ] **Step 4: Record** - evidence log entry.

## Task 2.8: Source hygiene (`typos`, `taplo`)

**Files:**
- Create: `_typos.toml` (only for true false positives)
- Modify: any typo hits

**Interfaces:**
- Consumes: nothing.
- Produces: clean spelling and TOML syntax.

- [ ] **Step 1: Install** - `cargo install --locked typos-cli taplo-cli`.
- [ ] **Step 2: Spell-check** - `typos`. Fix real typos; whitelist a word only with a comment saying why (never blanket-skip a path).
- [ ] **Step 3: TOML validity** - `taplo check` across the workspace. Fix syntax errors only; do not reformat all manifests in this task.
- [ ] **Step 4: Verify** - both exit 0.
- [ ] **Step 5: Record** - evidence log entry.

---

# Stage 3 - Runtime and logic verification (scope C)

Each task is scoped, ratcheted and advisory. A tool unsupported on this Windows host is recorded as blocked and scheduled on the ubuntu CI job instead.

## Task 3.1: Miri on pure-logic crates

**Files:**
- Modify: `Cargo.toml` (no dependency; toolchain component)
- Create: `docs/RUNTIME_VERIFICATION.md` target list

**Interfaces:**
- Consumes: Stage 1 tests green.
- Produces: a UB-checked subset with a recorded target list.

- [ ] **Step 1: Install** - `rustup component add miri --toolchain nightly-x86_64-pc-windows-msvc`; `cargo +nightly miri setup`.
- [ ] **Step 2: Pick targets** - crates with no DB, network, FFI or process deps: start with `phoenix-core`, `phoenix-usage-types`, `phoenix-model-config`, `phoenix-sanitization`, `phoenix-session-format`.
- [ ] **Step 3: Run one** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo +nightly miri test -p phoenix-core --lib -j 1`. If the host target is unsupported, record BLOCKED and run on ubuntu CI.
- [ ] **Step 4: Triage every failure** - a Miri failure is real UB until proven otherwise: fix the code (never `#[cfg(miri)]` it away or ignore the test).
- [ ] **Step 5: Expand** - one crate at a time, recording pass/blocked per crate.
- [ ] **Step 6: Record** - evidence log entry.

## Task 3.2: `cargo-careful`

**Files:**
- Create: `docs/RUNTIME_VERIFICATION.md` entries

**Interfaces:**
- Consumes: Task 3.1's target list.
- Produces: extra-checked test runs.

- [ ] **Step 1: Install** - `cargo install --locked cargo-careful` (requires `rust-src`, installed).
- [ ] **Step 2: Run one target** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo +nightly careful test -p phoenix-core --lib -j 1`. If unsupported on Windows, record BLOCKED and schedule on ubuntu CI.
- [ ] **Step 3: Triage failures** - same rule: fix the code, never skip the test.
- [ ] **Step 4: Record** - evidence log entry.

## Task 3.3: loom tests for concurrency-critical state

**Files:**
- Modify: `crates/kernel/phoenix-plugins/Cargo.toml` (dev-dependency `loom`)
- Create: `crates/kernel/phoenix-plugins/tests/loom_*.rs` (or `#[cfg(loom)]` modules)

**Interfaces:**
- Consumes: Stage 1 tests green.
- Produces: model-checked interleavings for plugin reload/registry state.

- [ ] **Step 1: Identify the shared state** - read `plugin_reload.rs` / `reload_order.rs` and list the atomics/locks/channels with their invariants (e.g. "a reload never observes a half-registered plugin").
- [ ] **Step 2: Write the failing model test** - `loom::model(|| { ... })` with the smallest scenario that should violate the invariant if ordering is wrong. Run `$env:RUSTFLAGS='--cfg loom'; cargo test -p phoenix-plugins loom_ --lib -j 1`. Expected: FAIL (or pass - then tighten the scenario until it exercises the race).
- [ ] **Step 3: Fix the implementation if the model finds a real bug** - never weaken the model test.
- [ ] **Step 4: Verify** - the loom test passes and the normal test suite still passes.
- [ ] **Step 5: Repeat for scheduler/channels only if they hold comparable shared state.**
- [ ] **Step 6: Record** - evidence log entry.

## Task 3.4: Kani proof harnesses (Linux CI)

**Files:**
- Create: `crates/kernel/phoenix-core/src/proofs.rs` or `#[cfg(kani)] mod proofs` per crate

**Interfaces:**
- Consumes: Stage 1 green.
- Produces: bounded proofs for arithmetic/state machines/parsers.

- [ ] **Step 1: Install** - `cargo install --locked kani-verifier`; `cargo kani setup` (downloads the matching toolchain). On Windows this is expected to be unsupported: verify once, then record BLOCKED locally and run on ubuntu CI.
- [ ] **Step 2: Write one harness** - `#[kani::proof] fn check_<property>() { let input: u32 = kani::any(); kani::assume(input < LIMIT); assert!(<property>); }` for a pure function chosen from the record-key/path/arithmetic code.
- [ ] **Step 3: Run** - `cargo kani -p <crate> --harness check_<property>`. Expected: VERIFICATION SUCCESSFUL, or a concrete counterexample.
- [ ] **Step 4: Fix real violations** - a counterexample is a bug; fix the code, not the harness bound.
- [ ] **Step 5: Record** - evidence log entry.

## Task 3.5: Fuzzing targets (Linux CI)

**Files:**
- Create: `fuzz/Cargo.toml`, `fuzz/fuzz_targets/*.rs`

**Interfaces:**
- Consumes: Stage 1 green.
- Produces: coverage-guided fuzzing for parsers.

- [ ] **Step 1: Install** - `cargo install --locked cargo-fuzz` (needs nightly). On Windows, cargo-fuzz/libFuzzer support is expected to be absent: verify once, record BLOCKED, run on ubuntu CI.
- [ ] **Step 2: Choose targets** - session-format parsing, apply-patch parsing, SurrealQL value escaping, config parsing.
- [ ] **Step 3: Write the first target** - `#![no_main] fuzz_target!(|data: &[u8]| { if let Ok(text) = std::str::from_utf8(data) { let _ = parse(text); } });` where the parse result is asserted to never panic.
- [ ] **Step 4: Run a short campaign** - `cargo +nightly fuzz run <target> -- -max_total_time=60`. Expected: no crash; a crash is a real bug to fix.
- [ ] **Step 5: Record** - evidence log entry.

## Task 3.6: Property tests (proptest, stable)

**Files:**
- Modify: `[dev-dependencies]` of 2-3 pure crates
- Create: `proptest!` test modules

**Interfaces:**
- Consumes: Stage 1 tests green.
- Produces: invariant coverage that examples miss.

- [ ] **Step 1: Pick invariants** - e.g. path normalization is idempotent; JSON serialize/deserialize round-trips; sanitization never returns a forbidden token; record-key parsing never panics on arbitrary input.
- [ ] **Step 2: Write the failing property** - `proptest! { #[test] fn <name>(input in <strategy>) { prop_assert!(<invariant>); } }`. Run it. Expected: FAIL if the invariant is false.
- [ ] **Step 3: Fix the code, never shrink the input domain** to dodge the failure.
- [ ] **Step 4: Verify** - the property passes and the crate's suite is green.
- [ ] **Step 5: Record** - evidence log entry.

## Task 3.7: Mutation testing (cargo-mutants)

**Files:**
- Create: `mutants.toml` (scope and timeouts)

**Interfaces:**
- Consumes: Stage 1 tests green for the chosen crate.
- Produces: a measured test-quality baseline.

- [ ] **Step 1: Install** - `cargo install --locked cargo-mutants`.
- [ ] **Step 2: Run scoped** - `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo mutants -p phoenix-core -- --locked -j 1 --timeout 120`. Expected: a list of caught/missed mutants.
- [ ] **Step 3: Triage** - a missed mutant means a weak test: add the test that kills it (TDD), or document it as an equivalent mutant with a reason.
- [ ] **Step 4: Set a floor** - record the kill rate; it may only rise.
- [ ] **Step 5: Record** - evidence log entry.

## Task 3.8: Coverage floor (cargo-llvm-cov)

**Files:**
- Create: `codecov.yml` or a coverage policy note

**Interfaces:**
- Consumes: Stage 1 tests green.
- Produces: per-crate line coverage with a rising floor.

- [ ] **Step 1: Install** - `cargo install --locked cargo-llvm-cov` (llvm-tools already installed).
- [ ] **Step 2: Measure one crate** - `cargo llvm-cov nextest -p phoenix-core --lcov --output-path $env:TEMP\phoenix-core.lcov -j 1`.
- [ ] **Step 3: Set the floor** - record the measured value; the policy is that it may only rise.
- [ ] **Step 4: Repeat for the contract crates only** - coverage on UI/glue crates is noise.
- [ ] **Step 5: Record** - evidence log entry.

## Task 3.9: Sanitizers (ubuntu CI only)

**Files:**
- Modify: `.github/workflows/production-verification.yml` (new advisory job)

**Interfaces:**
- Consumes: Stages 1-3 green on Linux CI.
- Produces: ASan/TSan evidence that Windows cannot give.

- [ ] **Step 1: Write the CI job** - on ubuntu-latest: `RUSTFLAGS="-Zsanitizer=address" cargo +nightly test -Zbuild-std --target x86_64-unknown-linux-gnu -p <crate>`; start with one crate.
- [ ] **Step 2: Verify in CI** - push the workflow change only when authorized, or run the equivalent in a Linux environment. Record the run URL.
- [ ] **Step 3: Record** - evidence log entry.

---

# Stage 4 - Feedback loop

## Task 4.1: JSON diagnostics aggregator

**Files:**
- Create: `scripts/qa/rust-diagnostics-summary.mjs`
- Test: `scripts/qa/rust-diagnostics-summary.test.mjs`

**Interfaces:**
- Consumes: Stage 1.
- Produces: `node scripts/qa/rust-diagnostics-summary.mjs` - one grouped inventory of every rustc/Clippy diagnostic.

- [ ] **Step 1: Write the failing test** - feed a fixture JSON stream with 3 compiler-message entries (2 errors with codes, 1 warning with a lint) and assert the summary groups by level, code/lint and crate, and totals correctly.
- [ ] **Step 2: Run it and watch it fail** - `node --test --test-concurrency=1 scripts/qa/rust-diagnostics-summary.test.mjs`.
- [ ] **Step 3: Implement** - spawn `cargo check --workspace --all-targets --locked -j 1 --message-format=json-diagnostic-rendered-ansi`, parse `reason == "compiler-message"`, aggregate `code.code`/`code.explanation` and `message.level`, write `target/qa/rust-diagnostics.json`, print a table.
- [ ] **Step 4: Run the test again** - PASS.
- [ ] **Step 5: Run for real** - record the actual totals.

## Task 4.2: Editor and watch-loop configuration

**Files:**
- Create: `.vscode/settings.json` (or the editor the operator uses)
- Modify: `bacon.toml` (new jobs)

**Interfaces:**
- Consumes: Stage 1-2 gate names.
- Produces: feedback before the gate runs.

- [ ] **Step 1: rust-analyzer** - set `"rust-analyzer.check.command": "clippy"`, `"rust-analyzer.check.allTargets": true`, and a dedicated `rust-analyzer.cargo.targetDir` to avoid fighting the shared target dir.
- [ ] **Step 2: bacon jobs** - add `hack`, `ratchet`, `miri` (nightly), `mutants` and `coverage` jobs mirroring the plan's commands.
- [ ] **Step 3: Verify** - run `bacon` non-interactively for one job (or validate the command by running it directly).
- [ ] **Step 4: Record** - evidence log entry.

## Task 4.3: CI wiring for Stages 2-4

**Files:**
- Modify: `.github/workflows/production-verification.yml` (and add a scheduled advisory workflow)

**Interfaces:**
- Consumes: Tasks 2.x, 3.x, 4.1.
- Produces: continuous enforcement.

- [ ] **Step 1: Blocking additions** - `cargo deny check` and `cargo audit` are already there; add `node scripts/qa/rust-strictness-ratchet.mjs`, `cargo machete`, `typos`, and the diagnostics summary artifact once each is green.
- [ ] **Step 2: Advisory job** - a scheduled (weekly) ubuntu job for Miri, Kani, fuzz smoke, mutants and coverage; it may fail without blocking merges, but every failure opens a tracked item.
- [ ] **Step 3: Non-blocking start** - each new gate starts report-only per the repo ratchet policy and flips to blocking at zero findings; `continue-on-error` is recorded as a ratchet state, never left silently.
- [ ] **Step 4: Verify YAML** - parse the workflow file with a real YAML parser (e.g. `taplo check` does not read YAML; use the repo's existing YAML tooling or a Node one-liner with the `yaml` package if present).
- [ ] **Step 5: Record** - evidence log entry.

---

## Deferred (not in this master plan)

- Whole-workspace `rustfmt` cleanup (291 files).
- Edition 2024 migration.
- Frontend/TypeScript strictness (covered by the frontend's own gates).
- Live-provider, load and deployment testing.

## Evidence log

| Date | Stage | Command | Exit | Notes |
|---|---|---|---|---|
| 2026-12-20 | 1 | `node scripts/integrity/check-integrity.mjs` | 0 | 71 unsafe / 81 allow-expect; delta -66 / -1096 |
| 2026-12-20 | 1 | `node scripts/integrity/check-integrity.mjs --write` then check | 0 | baseline 137/1177 -> 71/81; zero deltas; phoenix-sandbox 12->22 is register-documented |
| 2026-12-20 | 1 | `node scripts/qa/rust-bypass-check.mjs --update-baseline` | 1 | refused (225 new files, 7 replaced/increased entries); baseline untouched - needs explicit reset approval |
| 2026-12-20 | 4 | `node --test --test-concurrency=1 scripts/qa/rust-diagnostics-summary.test.mjs` | 0 | 8/8 pass; task review approved with 5 minors deferred; real Cargo run pending |
| 2026-12-20 | 1 | `node scripts/qa/rust-strictness-ratchet.mjs` | 0 | members=174 lint-inheritors=7 missing-forbid=5 unsafe-sites=74 |
| 2026-12-20 | 2 | `cargo deny check` | 7 | 147 wildcard, 10 unmaintained, 1 unlicensed |
