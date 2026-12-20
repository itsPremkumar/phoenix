# Strict Rust static-analysis setup for Phoenix

Status: proposed, builder check complete, awaiting approval. Scope selected by the operator:
**A - strict static core (Phases 0-2)**.
Date: 2026-12-20. Repository revision at analysis: `75ecc044` (moved from `4bb51b4d` during the check; the
checkout is shared with another active lane).

## Intent and why

Phoenix has a strict Rust lint matrix written down in `Cargo.toml` and `AGENTS.md`, but it is not actually
enforced across the workspace: only 7 of 175 crate manifests inherit it, the workspace does not currently
compile cleanly, and several documented gates cannot run locally. The goal is a "full strict" compiler
setup - every additive rustc, Clippy, rustdoc and configuration check enabled - with **no bypasses**:
no `#[allow]`, no `-A`, no `--cap-lints`, no `RUSTC_BOOTSTRAP`, no `unsafe` shortcuts, and no weakened tests.

Success means: a fresh checkout compiles with warnings denied, every crate inherits the lint policy, and
every feature combination of every crate type-checks.

## Goals

1. `cargo check --workspace --all-targets --locked -j 1` is clean with warnings denied.
2. Every one of the 174 workspace-member manifests (`cargo metadata --no-deps`; vendored third-party
   manifests and workspace-excluded packages are not part of the set) inherits `[workspace.lints]`
   and `cargo strict-clippy` is green.
3. Every crate type-checks under each of its features (`cargo-hack`), plus the CLI's no-default-features
   configuration.
4. `RUSTDOCFLAGS=-D warnings cargo doc` and doctests pass again.
5. A repeatable, recorded verification procedure with exact commands and exit codes.

## Non-goals (this scope)

- Supply-chain gates: `cargo deny`/`cargo audit` remediation, wildcard path deps, unmaintained crates,
  unused-dependency removal beyond what the compiler flags, semver-checks. These belong to scope B.
- Runtime verification: Miri, `cargo-careful`, sanitizers, loom, Kani, fuzzing, mutation testing,
  coverage. These belong to scope C.
- Reformatting the 291 drifted files. Whole-workspace `rustfmt` remains report-only until that is
  scheduled as its own reviewed change; changed files stay formatted via the existing gate.
- Migrating to edition 2024. We only inventory the migration lints; the migration is separate.

## Anti-goals

- Making a gate pass by suppressing a diagnostic, excluding a failing path from the build, or deleting
  a test.
- A big-bang "add lints to all crates in one commit" that leaves the workspace red for weeks.
- Touching the other lane's uncommitted work.
- Raising timeouts or retries to hide a hang.

## Constraints

- Toolchain is pinned to Rust 1.100.1 (`rust-toolchain.toml`, `config/versions.json`); MSRV floor 1.87.
- One Cargo command at a time, `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`; the machine has ~6 GB of RAM.
- The shared checkout may change under us. Preserve uncommitted work; never rewrite another lane's history.
- External SurrealDB only; no embedded storage may be introduced to make a check pass.
- Any new tool runs as an additive check. Nightly-only tools run in an advisory job, never as the stable gate.

## Evidence collected (2026-12-20)

| Gate | Command | Result |
|---|---|---|
| Strict check | `$env:CARGO_BUILD_WARNINGS='deny'; cargo check --workspace --all-targets --locked -j 1` | exit 101 - stopped at first warning |
| Full check | same, without warnings-denied, with `--keep-going` | exit 101 - 76 coded error occurrences (73 E0599, 2 E0061, 1 E0252) in 7 crates: storage-company/evolution/memory-graph/misc/swarm/work-repos + surreal-engine |
| Formatting | `cargo fmt --all -- --check` | exit 101 - 1,117 diff segments across 291 files |
| Dependency policy | `cargo deny check` | exit 7 - 147 wildcard path deps, 10 unmaintained, 1 unlicensed (`surrealdb-cbor`), 128 duplicate warnings, sources OK |
| Docs | `cargo doc` / doctests | blocked - `rustdoc.exe` missing from the pinned toolchain |
| Nextest | `cargo nextest --profile ci` | runs with defaults - no `.config/nextest.toml` exists |
| Manifest lints | `cargo metadata` + compiler output | 167 of 174 workspace members do not inherit `[workspace.lints]`; 7 do |
| Unused deps | compiler output | 8 unused workspace dependencies; 3 unused crate dependencies (`include_dir`, `phoenix-core` x2) |
| Dead code | compiler output | `thread_summary_batch` never used in `phoenix-storage-memory-records/src/repositories/session_search.rs` (uncommitted file) |
| Pre-commit | `lefthook.yml` | frontend jobs only; `scripts/integrity/pre-commit.ps1` is not wired in |
| CI | `.github/workflows/production-verification.yml` | already runs check, strict Clippy, nextest, doctests, rustdoc, deny, audit on Windows + Linux |

The warning inventory is incomplete: Cargo stops compiling dependents of a failed crate, so more
warnings will appear once the errors are fixed.

## Approaches considered

- **A. Strict static core (chosen).** Fix the tree, make the lint matrix universal, exhaust the feature
  matrix. Highest value per hour; everything else builds on it.
- **B. A plus supply chain.** Adds `cargo deny`/semver/unused-dep work. Valuable, but blocked behind a
  green compile and a larger tool install.
- **C. Everything including runtime verification.** Adds Miri, loom, Kani, fuzzing, mutants, coverage.
  Expensive and best scheduled per crate after A and B.

## The design

### Phase 0 - trustworthy baseline

1. Wait for the concurrent storage lane to settle; re-read `git status` and `git rev-parse HEAD`.
2. Restore rustdoc: `rustup component add rustc --toolchain 1.100.1-x86_64-pc-windows-msvc`
   (the missing component hides `rustdoc.exe`), then verify with a single-crate `cargo doc`.
3. Add `.config/nextest.toml` with a real `[profile.ci]`: `fail-fast = false`, a slow-test timeout,
   and JUnit output. No retries until a flake baseline exists.
4. Fix every current error at its source: the missing `Self::storage`/`storage_error` helpers, the two
   E0061 call sites, the duplicate import, and the dead method. No suppressions.
5. Remove or use the unused workspace and crate dependencies.
6. Re-run the full gate and record the exact output.

Exit criterion: strict workspace check exits 0 with zero warnings.

### Phase 1 - universal lint inheritance (ratchet)

1. Run a non-denying `cargo clippy --workspace --all-targets --locked -j 1 --keep-going` inventory and
   group findings by crate and lint.
2. For each crate, in dependency order (contracts/kernel first), fix all findings at the source, then add
   `[lints] workspace = true`. Never add an attribute to silence a lint; a narrow `#[expect(reason)]` is
   allowed only through the repository's reviewed baseline-diff policy.
3. Add a small ratchet script (or extend `scripts/qa/rust-bypass-check.mjs`) that records: crates
   inheriting lints, Clippy finding counts, and rustc warning counts. Numbers may only decrease.
4. After the baseline is zero, deliberately extend the workspace lint table: a `[workspace.lints.rustdoc]`
   table, `unused_crate_dependencies`, and an `unsafe_code` policy for crates that already forbid it.

Exit criterion: all manifests inherit, `cargo strict-clippy` exits 0, and the ratchet script passes.

### Phase 2 - exhaustive compile matrix

```powershell
cargo install --locked cargo-hack
cargo hack check --workspace --each-feature --no-dev-deps -j 1
cargo hack check --workspace --feature-powerset --depth 2 --no-dev-deps -j 1
cargo check --workspace --all-features --all-targets --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
cargo check --workspace --locked --target x86_64-unknown-linux-gnu -j 1   # cfg-gated code; host deps may need exclusions
$env:RUSTDOCFLAGS='-D warnings'; cargo doc --workspace --no-deps --locked -j 1
cargo test --workspace --doc --locked -j 1
```

Genuinely mutually exclusive features are documented and excluded explicitly with
`--exclude-features`, never skipped silently. Cross-target failures caused by Windows-only
dependencies are documented per crate, not hidden.

## Builder-check resolutions (my calls, correctable at approval)

1. **When the storage lane counts as settled.** The lane is settled when `git status --short` under the
   storage paths is unchanged across two consecutive reads separated by a full gate run, or when the
   handoff note or the operator says it is done. Until then this session edits only paths the lane does
   not own (docs, tooling config). Once settled, this session fixes the remaining errors, including the
   dead method in the uncommitted `session_search.rs` (operator decision).
2. **Shared checkout, not a worktree.** The other lane's fixes are uncommitted, so a fresh worktree from
   HEAD cannot see them and the strict check could not pass there. Work happens in the shared checkout;
   every run records the revision and a `git status` snapshot it started from.
3. **Acceptance set.** The 174 workspace members from `cargo metadata --no-deps`. Vendored third-party
   manifests, the workspace-excluded `phoenix-workflow`, and separate workspaces (`rust-frontend`,
   `apps/downloader`) are out of the set - applying the strict matrix to vendored code would be wrong.
4. **Rustdoc surface.** The initial `[workspace.lints.rustdoc]` table enables `rustdoc::all` at warn.
   `missing_docs` is a rust lint and a separate documentation project, explicitly out of scope for A.
   `--document-private-items` is advisory only; the required gate stays `cargo doc --workspace --no-deps`
   as written in `AGENTS.md`.
5. **Exit criterion when the host cannot run a command.** Per `AGENTS.md`: run what the host allows,
   record each blocked case with its reason, and never count an unrun case as passed. Phase 2 is done when
   every member is checked per feature and the powerset is checked to depth 2 where the combination count
   is tractable (a per-crate cap is recorded), `--all-features` is limited to crates with compatible
   features (mutually exclusive sets documented, e.g. the `compile_error!` in `phoenix-model-providers`),
   and the Linux cross-target check is best-effort with blocked crates listed - the ubuntu CI job is the
   Linux evidence. Work continues across sessions through the ratchet rather than one marathon.
6. **`unused_crate_dependencies`.** Enabled per crate, only after that crate's feature matrix is green;
   never in the shared table while the powerset is unstable. Macro-only, test-only or platform-specific
   dependencies are documented per crate with a reason instead of being suppressed.
7. **`unsafe_code` policy.** The workspace table keeps no `unsafe_code` entry (a workspace `forbid` would
   fail the ~75 existing FFI sites and `forbid` cannot be lowered). Instead every crate with zero unsafe
   sites carries `#![forbid(unsafe_code)]` (164 files already do), and a script enforces that for new
   crates. FFI crates keep reviewed, registered unsafe blocks.
8. **Wiring.** The ratchet script and strict check run in pre-commit (fast, changed crates) and in CI
   (authoritative). `cargo-hack` gets its own ubuntu CI job with a longer timeout, pinned like the other
   tools, and starts non-blocking per the repository's ratchet policy until the findings reach zero.

## Decisions already made

- Scope A, with storage errors owned by this session after the other lane settles.
- Ratchet, not big bang; per-crate opt-in as `AGENTS.md` requires.
- All checks are additive; no suppression, no unsafe, no compiler bypass.

## Left to the builder

- Exact crate ordering and how many crates per increment.
- Whether the ratchet lives in a JSON file, a script, or both.
- How to treat a lint triggered by a third-party type in our code (fix locally vs. a reviewed narrow
  exception under the existing policy).
- When the 291-file formatting cleanup gets its own change.

## Risks

- Clippy `pedantic` over ~1.07M lines may produce thousands of findings; the ratchet keeps the tree
  green while they are worked down.
- The concurrent lane can change the tree mid-run; every result must record the revision it ran on.
- The 6 GB machine and the 73 GB warm target dir make full runs slow; checks are serialized and scoped.
- `unused = deny` and `unwrap_used = deny` may surface test-only items; these are fixed properly
  (`clippy.toml` already allows unwrap/expect/panic in tests).
- Feature powersets can explode combinatorially; `--depth 2` plus documented exclusions bound the cost.
