# Phoenix Guard: Strict Compiler and Zero-Bypass Program

> **Point-in-time document (2026-12-07).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: adopted · Created: 2026-12-07 · Owner: engineering

Goal: a production-ready Phoenix where every compiler diagnostic is fixed at its cause,
no lint is suppressed, and every remaining `unsafe` is a minimal, audited OS/FFI boundary
behind a tested safe wrapper. No feature is deleted.

## 1. Baseline (measured, one-way)

| Metric | Baseline 2026-12-06 | Current 2026-12-07 | Direction |
|---|---:|---:|---|
| crate-source `unsafe` sites | 137 | **100** | down only |
| `allow`/`expect` attributes | 1,177 | **1,117** (+11 cfg_attr) | down only |
| crate roots with `#![forbid(unsafe_code)]` | 0 | **157 roots / 155 crates** | up only |
| Clippy-verified crates | 0 | 1 (`phoenix-provider-contracts`) | up |
| Automated bypass baseline | none | 2,679 files / 216 unsafe / 1,300 suppressions | down only |

The two different suppression totals are methodology: the register counts workspace
`crates/` source; the bypass checker scans every tracked `.rs` (tests, examples, vendored
skills) and counts every occurrence.

## 2. Tools and approved configuration

| Tool | Role | Approval |
|---|---|---|
| `sccache` | compiler cache (`Enable-Sccache.ps1`, session only) | **Approved wrapper** - the only one |
| `cargo-nextest` | test execution (`Enable-Nextest.ps1`) | approved |
| Cranelift (`rustc_codegen_cranelift`) | faster dev/test codegen (`Enable-Cranelift.ps1`, nightly) | dev/test only; releases stay LLVM |
| `rust-lld` | linker | kept (fastest on Windows) |
| `cargo-clippy` / `rustfmt` / `cargo check` / `cargo test` / `cargo doc` | gates | required |
| `cargo-geiger` | unsafe accounting | ratchet input |
| `cargo-machete` / `cargo-udeps` / `cargo-deny` / `cargo-audit` | dependency policy | required in the pipeline |

No other compiler wrapper, `RUSTFLAGS` downgrade, `--cap-lints`, `RUSTC_BOOTSTRAP` or
`-Z` on stable is permitted. `CARGO_ENCODED_RUSTFLAGS` follows the same rule.

## 3. Enforcement layers (all three must agree)

1. **Policy** - `AGENTS.md`: Strict architecture rules, Strict Rust build integrity,
   the Phoenix Guard table (`e6c80fd8`), the strict compiler/Clippy matrix (`3bf28cc5`),
   the unsafe review format and the ratchet policy.
2. **Machine gates**
   - `scripts/qa/rust-bypass-check.mjs`: per-file multiset ratchet for unsafe sites and
     suppressions; refuses any baseline update that increases counts (`d3b023f2`).
   - `scripts/integrity/check-integrity.mjs`: repo-wide count gate + pre-commit hook.
   - Per-crate `cargo clippy --all-targets -j 1 -- -D warnings` and the four strict
     gates in `AGENTS.md`.
3. **Measurement** - the unsafe register (`docs/consolidation/audits/unsafe-boundary-register.md`)
   and the tracker scoreboard (`docs/consolidation/BUG-HUNT-2026-12-06-UI.md`).

## 4. Workstreams

### W0 - Verification foundation (gate for all)
Deploy the current binary; the shared Cargo queue must report each wip commit green.
Acceptance: full suite passes with asserted counts; DB suites on the isolated store
(`Run-IsolatedDbTests.ps1`); no environment-class failure mixed with product failures.

### W1 - Suppression elimination (ratchet)
Remove `allow`/`expect` crate by crate, smallest first, fixing the cause:
unused import deleted, intentional binding renamed `_`, dead code deleted after a
zero-dependents proof, `too_many_arguments` -> parameter struct, lossy cast -> checked
conversion, `unwrap` -> `?`, deprecated API migrated.
Never add an allow; revert and report if removal exposes an out-of-scope error.
Acceptance per crate: attribute count 0 (or each remaining one justified in review),
`clippy -D warnings` and tests green.
Current: 1,117 -> target 0-or-justified.

### W2 - Unsafe boundary program
For each of the 100 remaining sites: safe std API -> existing workspace wrapper ->
locked-crate safe API -> minimal SAFETY-documented FFI. One operation per block.
Every retained site: `// SAFETY:` invariant, safe wrapper, test (or an honest
"untestable in CI: reason" register note). Crates reaching zero get
`#![forbid(unsafe_code)]`.
Acceptance: register 100% documented, 100% wrapped, test coverage rising
(48/95 tested now), counts only decrease.

### W3 - Strict Clippy per crate
`cargo clippy -p <crate> --all-targets -j 1 -- -D warnings` for each crate, fixing
warnings by class; crates that pass opt into the workspace lint table.
Acceptance: every crate passes, then the full workspace gate passes.

### W4 - Dangerous memory API policy
Outside reviewed FFI crates the Guard list (transmute, zeroed, ptr::read/write/copy,
from_raw_parts(_mut), from_utf8_unchecked, Box/Arc/Rc::from_raw,
Pin::into_inner_unchecked) is prohibited; inside FFI crates each use is part of the
documented boundary.

### W5 - Build manipulation guards
No `-A`/`--cap-lints`/wrapper changes in `.cargo/config.toml` or `build.rs`; no
profile weakening to hide errors (documented speed tuning allowed); sccache is the
only wrapper and is session-scoped.

### W6 - Test and verification integrity
No deleted/disabled/weakened tests, no `#[ignore]` to dodge a fix, no doctest
removal, no no-op filters, no `|| true`, no `continue-on-error`, no unchecked exit
codes in scripts.

### W7 - Guard self-protection and independence
Hash the guard policy (`AGENTS.md`) and protected workflows in the pre-commit check;
no agent may approve its own exception; any exception requires independent
verification (another agent or a human).

### W8 - Documentation and scoreboard
The register, tracker and this plan carry exact numbers; each landing updates them.

## 5. Phases and gates

| Phase | Work | Gate |
|---|---|---|
| P0 | W0 queue green + deploy | full suite passes |
| P1 | W1 next 10 ratchet slices | per-crate clippy+tests |
| P2 | W2 next unsafe rounds (test coverage first) | register tested % rises |
| P3 | W3 Clippy per crate (start with the 44 zero-suppression crates) | per-crate exit 0 |
| P4 | W4-W6 policy checks wired | guard/ratchet/pre-commit green |
| P5 | W7 policy hash + independent verification rule | pre-commit fails on policy edit |
| P6 | Full workspace gates | all four strict commands exit 0 |
| P7 | Rebuild, deploy, live matrix | 8 scenarios pass |

## 6. Metrics (only these may move in the allowed direction)

unsafe sites (down) · allow/expect (down) · forbid roots (up) · Clippy-verified crates
(up) · register tested % (up) · bypass baseline counts (down) · strict gate exit codes
(0).

## 7. Risks and rollback

| Risk | Mitigation |
|---|---|
| Removing a suppression exposes a real error | Fix the cause; if out of scope, revert that site and record it |
| Splitting unsafe blocks raises literal counts | The register counts sites by category and tracks per-block documentation; the safety property is the metric, not the regex count |
| Lean feature profile breaks | Per-feature `cargo check` gates; desktop defaults preserved |
| sccache hides a rebuild | Gates report the exact command; cache misses are visible in `sccache --show-stats` |
| Shared index sweeps | Explicit-pathspec commits always |

Rollback: every crate is one commit; `git revert` restores it, and the ratchet refuses
any reintroduced increase.

## 8. Definition of done

1. `cargo clippy --workspace --all-targets -j 1 -- -D warnings` exits 0.
2. `cargo test --workspace` passes with asserted counts on the isolated DB store.
3. `cargo check -p phoenix-cli --no-default-features` passes in every supported feature set.
4. The bypass checker passes at a baseline with no increases; the register shows every
   remaining unsafe site documented, wrapped and either tested or explicitly untestable.
5. The production binary is deployed and the live matrix passes with API auth enabled.
