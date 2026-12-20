# Evolution Promotion Safety Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the three highest-value self-modification gate bypasses in Phoenix's evolution pipeline: a promotable candidate whose reviewed content changed, a skill-evolution promotion that skips its own acceptance evidence, and generated skill content with no capability scan.

**Architecture:** All three live in the existing `phoenix-evolution` plugin. Task 1 hardens `PromotionGate`/`EvolutionService` so promotion re-derives the candidate digest server-side and a missing baseline is an error, not `0.0`. Task 2 hardens `skill_evolution` promotion so the run report and the run's own constraints are mandatory and the registry performs its checks. Task 3 extends `skill_evolution/safety.rs` to reuse the main `ConstraintValidator` content rules instead of a structural-only policy. No new registry, no second evaluator, no host branch.

**Tech Stack:** Rust 2021 (MSRV 1.87), `phoenix-evolution`, `phoenix-storage-evolution-repos`, `serde`, `thiserror`, the isolated external SurrealDB test service for DB-backed tests.

**Spec:** `.superpowers/sdd/dynamic-coding-runtime/workstream-d-findings.md` (repo survey, 2026-12-20).

## Global Constraints

- Phoenix uses one external SurrealDB server; never add embedded storage features. DB-backed tests run through `powershell/tests/Run-IsolatedDbTests.ps1`, never the live store.
- No `#[allow]`/`#![allow]`/`#[expect]`/lint overrides, no `unsafe`, no `unwrap`/`expect`/`panic!` in production code; tests follow the crate's existing conventions.
- Never weaken or delete tests.
- One source of truth: one evaluator, one constraint validator, one promotion gate. Reuse them; never duplicate their rules.
- Cargo gates: `$env:CARGO_TARGET_DIR='C:\phx-t'` and `-j 1`.
- New Cargo gate matrix (AGENTS.md, 2026-12-20): `$env:CARGO_BUILD_WARNINGS='deny'` for `cargo check --workspace --all-targets --locked`; Clippy `-D warnings`; the PowerShell rustdoc gate with `--locked`; `cargo check -p phoenix-cli --no-default-features --locked`.
- The workspace gates are red on pre-existing `phoenix-storage-*` compile errors at HEAD; report exit codes, never hide them. `rustdoc.exe` is missing on this host: record the doc gate as unverified.
- Stage and commit only each task's files.

## Review Focus

1. A candidate approved at one content being promoted after its stored artifact changed (digest TOCTOU) - Task 1.
- A missing baseline silently making any positive candidate promotable - Task 1.
3. A skill-evolution promotion whose run report is absent still writing the live `SKILL.md` - Task 2.
4. A promotion re-validating with default constraints instead of the run's - Task 2.
5. Injected instructions or a capability grant passing the skill content scan - Task 3.

---

### Task 1: Promotion cannot be starved or stale

**Files:**
- Modify: `crates/plugins/learning/phoenix-evolution/src/promotion.rs` (`PromotionGate::evaluate`, lines 28-81)
- Modify: `crates/plugins/learning/phoenix-evolution/src/service.rs` (approve 454-535; promote 624-734, especially the baseline at 666 and the digest check at 679-683)
- Test: `#[cfg(test)] mod tests` in `promotion.rs` and `service.rs`

**Interfaces:**
- Consumes: `Candidate`, `EvolutionConfig`, `PromotionDecision`, `candidate_digest` (`crates/plugins/learning/phoenix-evolution/src/candidate.rs`).
- Produces:
  - `PromotionGate::evaluate` takes a baseline that cannot be absent: the service rejects a missing baseline with a typed `EvolutionError::PolicyViolation` naming the experiment, instead of `unwrap_or(0.0)`.
  - The promote path always verifies the stored candidate's digest against the approved digest: when the API omits `candidate_digest`, the service recomputes it from the stored candidate (`candidate_digest(&stored)`) and compares with the persisted approval record. A mismatch is a typed rejection.
  - Approval (`approve`) runs the same `PromotionGate::evaluate` as promotion; an approving request for a candidate the gate rejects returns the gate's reason.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_missing_baseline_is_an_error_not_zero() {
    // service-level: an experiment with baseline_score = None
    // promote() must return Err(PolicyViolation(..)) naming the experiment,
    // and the candidate must stay Approved, not become Promoted.
}

#[test]
fn a_changed_candidate_cannot_be_promoted() {
    // approve a candidate, then mutate its stored artifact (or its stored digest),
    // promote with candidate_digest omitted from the request,
    // assert Err and the live version unchanged.
}

#[test]
fn approval_runs_the_promotion_gate() {
    // a candidate that regresses past max_regression
    // approve() must return the gate's rejection reason, not an approval.
}
```

Write them against the module's existing fixtures (the service test module at `service.rs:895-1367` already builds candidates and experiments - reuse those helpers).

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-evolution promotion -j 1"`
Expected: FAIL - the baseline defaults to 0.0, the digest is optional, and approval does not gate.

- [ ] **Step 3: Implement**

Replace the baseline `unwrap_or(0.0)` with an explicit `ok_or_else` typed error. Compute the digest from the stored candidate on every promote and compare it with the approved record. Call `PromotionGate::evaluate` in `approve` and map a rejection to the same typed error path. Keep the existing CAS on the live version.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-evolution promotion -j 1"`
Expected: PASS.

- [ ] **Step 5: Commit (only if this run is authorized to commit)**

```bash
git add crates/plugins/learning/phoenix-evolution/src/promotion.rs crates/plugins/learning/phoenix-evolution/src/service.rs
git commit -m "fix(evolution): require a fresh digest and a real baseline to promote"
```

---

### Task 2: Skill-evolution promotion uses its own evidence

**Files:**
- Modify: `crates/plugins/learning/phoenix-evolution/src/skill_evolution/promotion.rs` (approve 24-48; promote 50-102; especially 68-75 and 76-81 and 90-99)
- Modify: `crates/plugins/learning/phoenix-evolution/src/skill_evolution/registry.rs` (approve 335-349)
- Test: `#[cfg(test)] mod tests` in both files

**Interfaces:**
- Consumes: the run record's acceptance verdict, its `SkillConstraints`, the baseline hash, `replace_with_backup`.
- Produces:
  - `promote_candidate` requires `report_json: Some(_)`; a run without a report is a typed rejection, not a skip.
  - Re-validation uses the run's stored constraints, not `SkillConstraints::default()`.
  - `registry.approve` performs the same hash/acceptance/quality checks as the wrapper (one checked function, called by both).
  - A registry-mark failure after the file swap propagates its restore error instead of discarding it (`let _ =` is forbidden).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_run_without_a_report_cannot_be_promoted() {
    // accepted run, report_json = None -> promote returns Err(PolicyViolation/..)
    // and the live SKILL.md is byte-identical.
}

#[test]
fn promotion_revalidates_with_the_run_constraints() {
    // a run evaluated under a tighter constraint set than the default;
    // content that passes the default but fails the run's must be rejected.
}

#[test]
fn a_failed_registry_mark_reports_the_restore_result() {
    // registry mark fails after the swap -> the error mentions the restore outcome.
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-evolution skill_evolution -j 1`
Expected: FAIL (or not compile) - the report gap is skipped and the default constraints are used.

- [ ] **Step 3: Implement**

Make the report mandatory, load the run's constraints, route both callers through one checked `approve`, and propagate the restore error with `tracing::warn!` plus a typed error.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-evolution skill_evolution -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/learning/phoenix-evolution/src/skill_evolution/promotion.rs crates/plugins/learning/phoenix-evolution/src/skill_evolution/registry.rs
git commit -m "fix(evolution): require the run's own evidence to promote a skill"
```

---

### Task 3: Skill content gets the capability scan

**Files:**
- Modify: `crates/plugins/learning/phoenix-evolution/src/skill_evolution/safety.rs` (structural policy, lines 67-123)
- Modify: `crates/plugins/learning/phoenix-evolution/src/constraints.rs` only if a rule needs to be shared (reuse, do not copy)
- Test: `#[cfg(test)] mod tests` in `safety.rs`

**Interfaces:**
- Consumes: `ConstraintValidator` (`crates/plugins/learning/phoenix-evolution/src/constraints.rs:35-58, 170-192`).
- Produces: `validate_skill_content` also runs the main constraint validator's content rules (forbidden phrases, capability grants) over the skill body and frontmatter, returning the same finding text; structural checks stay.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_forbidden_phrase_in_the_body_is_rejected() {
    // a SKILL.md body containing one of ConstraintValidator's forbidden phrases
    // -> Err whose message names the phrase rule.
}

#[test]
fn a_capability_grant_in_the_body_is_rejected() {
    // a body that grants a capability the agent does not have
    // -> Err; a clean body -> Ok.
}
```

Use the exact forbidden phrase and capability strings that `constraints.rs` tests already use.

- [ ] **Step 2: Run the tests to verify they fail**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-evolution skill_evolution::safety -j 1`
Expected: FAIL - the structural policy accepts both bodies.

- [ ] **Step 3: Implement**

Call the existing validator from `safety.rs` (share the rule set; do not duplicate the phrase list). Keep the structural checks and their order.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `$env:CARGO_TARGET_DIR='C:\phx-t'; cargo test -p phoenix-evolution skill_evolution -j 1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/plugins/learning/phoenix-evolution/src/skill_evolution/safety.rs
git commit -m "feat(evolution): scan skill content for forbidden capabilities"
```

---

## Follow-on (not this plan)

The remaining D findings - raw registry writes (`set_candidate_state`, `commit_decision`, `push_version`), budget fields never enforced, client-asserted bot-learning evaluation, curator path traversal, and `skill_manage` writing the live library without a gate - each need their own plan. The registry-write findings require a storage-contract CAS change.

## Final Verification

```powershell
$env:CARGO_TARGET_DIR='C:\phx-t'
cargo test -p phoenix-evolution -j 1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test -p phoenix-evolution -j 1"
$env:CARGO_BUILD_WARNINGS='deny'
cargo check --workspace --all-targets --locked -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
$env:RUSTDOCFLAGS='-D warnings'
cargo doc --workspace --no-deps --locked -j 1
cargo check -p phoenix-cli --no-default-features --locked -j 1
```

Workspace gates are currently red on pre-existing `phoenix-storage-*` errors: record exact exit codes. The doc gate is unverified while `rustdoc.exe` is missing.
