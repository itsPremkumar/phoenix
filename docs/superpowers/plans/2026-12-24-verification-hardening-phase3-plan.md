# Verification Hardening Phase 3 (Complete) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make bad code unable to land on `main` or ship in a release by combining GitHub-side enforcement, required CI gates, local hooks, and frontend/backend/database/release supply-chain checks.

**Architecture:** Use two enforcement layers. (1) GitHub rulesets/branch protection + required status checks + push protection are the real merge/push blocker. (2) Repo-side workflows/scripts/hooks provide deterministic, reproducible evidence. Every gate has one owner file, one command, one pass/fail exit code, and a named required check. No “report-only” gate becomes required until it has a measured baseline and a ratchet.

**Tech Stack:** GitHub rulesets/branch protection, GitHub Actions, Dependabot/dependency review/CodeQL/secret scanning, Lefthook, Node/PowerShell/Bun scripts, Rust (`cargo check/clippy/test/nextest/doc/fmt/deny/audit`), SurrealDB external isolated test service, actionlint, PSScriptAnalyzer, Trivy/Grype, Syft/SBOM, GitHub artifact attestations.

**Spec:** User request (2026-12-24): full detailed plan to implement all remaining checks to prevent bad code pushing directly into GitHub, covering frontend, backend, database, and everything. Grounded in live GitHub/OWASP guidance and current repo state.

## Already Complete (do not redo; keep green)

- Local Lefthook pre-commit (Biome/Oxlint staged TS/TSX) and pre-push (frontend verify, architecture boundaries, PowerShell contract tests, SurrealQL static validation, endpoint drift, secret/machine-path sweep, docs/env checks, changed-scope Rust gate).
- CI: hardcode-check, docs-check, production-verification (warnings-denied cargo check/clippy, nextest, doctests, rustdoc -D warnings, cargo deny/audit, frontend verify, isolated browser E2E, formatting, container/package), security-scan (gitleaks + CodeQL JS/TS), release workflow with tag/version verification and checksums.
- Phase 1 additions committed: gate matrix/CODEOWNERS, frontend dep audit gate, dependabot, gitleaks/CodeQL workflow, release checksum verification, coverage ratchet script/report workflow, fuzz smoke workflow.
- Phase 2 in progress: required-check verifier/CODEOWNERS real handle (Task 1), actionlint gate (Task 2), PowerShell static analysis gate (Task 3 running).

## Global Constraints

- Never weaken/delete tests or gates; no `--no-verify`, no `LEFTHOOK=0`, no `continue-on-error` for required gates, no `|| true` masking (AGENTS.md).
- No lint suppression/unsafe bypass to “fix” diagnostics; no embedded SurrealDB (`kv-mem`/`kv-surrealkv`/`mem://`).
- Pinned versions come from `config/versions.json`; actions/tools are pinned (prefer full SHA for actions, pinned version+checksum for downloaded binaries).
- Cargo commands serialized (`-j 1`, short `CARGO_TARGET_DIR`); DB-backed tests use real isolated SurrealDB only.
- GitHub rulesets/push protection/secret scanning are admin settings: repo must document and verify them read-only; do not claim enforced without evidence.
- No secrets/live operator config committed (`phoenix.toml`, `.env`, `operator.toml`).

## Review Focus

- Bypass: check exists but is not required in GitHub ruleset/branch protection, or runs only on `pull_request` while direct push is possible.
- Name drift: required check name in GitHub does not match workflow job name, causing permanent “Expected” or false green.
- Supply-chain drift: unpinned action/tool/download or release artifact without checksum/SBOM/provenance.
- False green: report-only scan, skipped job treated as success, or workflow `paths` filter makes required check never report.
- Noise gate: new scanner blocks on unreviewed baseline; fix by measured baseline/ratchet, not by disabling.

---

## Task 1: GitHub Ruleset / Branch Protection (Real Push Block)

**Files:**
- Modify: `docs/security/verification-gates.md`
- Modify: `.github/CODEOWNERS`
- Modify: `scripts/qa/verify-required-checks.mjs`
- Test: `scripts/qa/verify-required-checks.test.mjs`

- [ ] **Step 1: Define required checks as one constant list**
Include exact job/check names: `Repository safety and type checks`, `Documentation consistency`, `Rust, frontend and isolated E2E (ubuntu-latest)`, `Rust, frontend and isolated E2E (windows-latest)`, `Rust dependency security audit`, `Rust formatting checks`, `Secret leak scan`, `CodeQL (JavaScript/TypeScript)`, `Actionlint / workflow lint` (after Task 2 lands), plus any new blocking jobs added below.
Run: `node --test scripts/qa/verify-required-checks.test.mjs` (failing first when names change).

- [ ] **Step 2: Add admin runbook in doc**
Document ruleset settings for `main`: require PR, 1+ approval, dismiss stale approvals, require last push approval (if team size allows), require Code Owner review, require conversation resolution, require status checks, require up-to-date branch, block force push/deletion, restrict bypass, require signed commits (if org policy supports), optional linear history/merge queue.

- [ ] **Step 3: Apply admin settings (manual)**
Admin enables ruleset + secret scanning + push protection + Dependabot alerts/security updates.
Verify: `node scripts/qa/verify-required-checks.mjs --repo <owner>/<repo> --branch main` (exit 0) and GitHub UI screenshot/API evidence recorded.

- [ ] **Step 4: Re-run tests**
Run: `node --test scripts/qa/verify-required-checks.test.mjs`  
Expected: PASS.

- [ ] **Step 5: Commit**
`git add docs/security/verification-gates.md .github/CODEOWNERS scripts/qa/verify-required-checks.mjs scripts/qa/verify-required-checks.test.mjs && git commit -m "ci: enforce required GitHub checks contract"`

## Task 2: Dependency Review (PR Supply-Chain Gate)

**Files:**
- Create: `.github/workflows/dependency-review.yml`
- Modify: `docs/security/verification-gates.md`
- Test: `node --test tests/docs/dependency-review-workflow.test.mjs`

- [ ] **Step 1: Write failing workflow contract test**
Assert workflow exists, triggers on `pull_request`, uses `actions/dependency-review-action` pinned SHA, sets `fail-on-severity: high` (or stricter), denies forbidden licenses if policy chosen, no `continue-on-error`.
Run: `node --test tests/docs/dependency-review-workflow.test.mjs` — FAIL.

- [ ] **Step 2: Add workflow**
```yaml
name: Dependency review
on: [pull_request]
permissions:
  contents: read
jobs:
  dependency-review:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/dependency-review-action@<pinned-sha>
        with:
          fail-on-severity: high
          comment-summary-in-pr: always
```
Pin SHA and record version comment.

- [ ] **Step 3: Make required in ruleset**
Add `dependency-review` job name to required checks list/doc.

- [ ] **Step 4: Verify**
Run: `node --test tests/docs/dependency-review-workflow.test.mjs` — PASS.
Run: actionlint over workflows (after Task 3/actionlint is present).

- [ ] **Step 5: Commit**
`git add .github/workflows/dependency-review.yml docs/security/verification-gates.md tests/docs/dependency-review-workflow.test.mjs && git commit -m "ci: add dependency review PR gate"`

## Task 3: Actionlint + Workflow Hardening

**Files:**
- Create: `.github/workflows/actionlint.yml`
- Create: `scripts/qa/run-actionlint.mjs`
- Modify: `config/versions.json`
- Modify: `lefthook.yml`
- Test: `scripts/qa/actionlint-config.test.mjs`

- [ ] **Step 1: Add pinned version**
Add `actionlint` to `config/versions.json`.

- [ ] **Step 2: Implement checksum-verified runner**
Runner reads version from config, downloads pinned release, verifies SHA256, runs `actionlint -color` over `.github/workflows`.

- [ ] **Step 3: Add blocking workflow + optional pre-push hook**
No `continue-on-error`. Hook runs only when `.github/workflows/*.yml` changed.

- [ ] **Step 4: Verify**
Run: `node --test scripts/qa/actionlint-config.test.mjs` — PASS.
Run: `node scripts/qa/run-actionlint.mjs -color` — exit 0.

- [ ] **Step 5: Commit**
`git add .github/workflows/actionlint.yml scripts/qa/run-actionlint.mjs config/versions.json lefthook.yml scripts/qa/actionlint-config.test.mjs && git commit -m "ci: add blocking actionlint workflow gate"`

## Task 4: Pin Actions to SHAs and Least-Privilege Workflow Permissions

**Files:**
- Modify: `.github/workflows/*.yml`
- Create: `scripts/qa/check-workflow-pins.mjs`
- Test: `scripts/qa/check-workflow-pins.test.mjs`

- [ ] **Step 1: Write failing pin checker test**
Fail when a workflow uses `uses:` with a mutable tag (except explicitly allowlisted local actions) or missing `permissions:`.

- [ ] **Step 2: Implement checker**
Parse workflow files; require SHA-pinned actions (`owner/action@<40-char sha> # vX.Y.Z`) and top-level permissions. Allow `./...` local actions.

- [ ] **Step 3: Pin workflows**
Replace mutable tags with reviewed SHAs; keep version comments. Add minimal permissions to every workflow.

- [ ] **Step 4: Verify**
Run: `node --test scripts/qa/check-workflow-pins.test.mjs` — PASS.
Run: `node scripts/qa/check-workflow-pins.mjs` — exit 0.
Run: `node scripts/qa/run-actionlint.mjs -color` — exit 0.

- [ ] **Step 5: Commit**
`git add .github/workflows scripts/qa/check-workflow-pins.* && git commit -m "ci: pin workflow actions and enforce least privilege"`

## Task 5: Frontend PR Security/Quality Gates

**Files:**
- Modify: `.github/workflows/hardcode-check.yml`
- Modify: `lefthook.yml` (optional)
- Modify/Create: `scripts/qa/bun-audit.mjs` (already added; extend if needed)
- Test: existing `scripts/qa/bun-audit.test.mjs` + workflow contract tests

- [ ] **Step 1: Ensure frontend dependency audit is blocking in CI**
`node scripts/qa/bun-audit.mjs` runs after frozen install.

- [ ] **Step 2: Add dependency review (Task 2) as required PR check**
Covers newly introduced vulnerable deps/licenses.

- [ ] **Step 3: Add bundle/asset budget check (if not present)**
Use existing frontend build output; fail on measured regression threshold from a checked-in baseline.

- [ ] **Step 4: Keep frontend E2E required**
Confirm production-verification browser E2E remains required on PR/main.

- [ ] **Step 5: Verify**
Run: `cd frontend && bun install --frozen-lockfile && bun run verify:pre-push` (or affected subset)  
Run: `node --test scripts/qa/bun-audit.test.mjs`  
Expected: PASS.

- [ ] **Step 6: Commit**
`git add .github/workflows/hardcode-check.yml frontend/package.json scripts/qa/bun-audit.* config/bun-audit-allowlist.json && git commit -m "ci: enforce frontend dependency and build gates"`

## Task 6: Backend/Rust Security and Correctness Gates

**Files:**
- Modify: `.github/workflows/production-verification.yml`
- Modify: `scripts/qa/rust-bypass-check.mjs` (only tighten, never weaken)
- Test: `scripts/qa/rust-bypass-check.test.mjs`

- [ ] **Step 1: Confirm required Rust gates remain blocking**
`check --workspace --all-targets -D warnings`, clippy strict, nextest, doctests, rustdoc `-D warnings`, fmt full check, deny, audit, bypass check.

- [ ] **Step 2: Add targeted unsafe-UB lane (scheduled)**
Add scheduled workflow for Miri on selected unsafe-sensitive crates (not PR-blocking unless fast/stable).

- [ ] **Step 3: Add cargo-vet or dependency provenance policy (optional)**
Only if team adopts the workflow; otherwise document decision.

- [ ] **Step 4: Verify**
Run: `node --test --test-concurrency=1 scripts/qa/rust-bypass-check.test.mjs`  
Run: `node scripts/qa/rust-bypass-check.mjs`  
Expected: PASS.

- [ ] **Step 5: Commit**
`git add .github/workflows/production-verification.yml scripts/qa/rust-bypass-check.* && git commit -m "ci: tighten backend security verification"`

## Task 7: Database/SurrealDB Migration and Integrity Gates

**Files:**
- Create: `powershell/qa/gates/check-db-migrations.ps1`
- Create: `scripts/qa/db-migration-smoke.mjs` (or PS equivalent)
- Modify: `.github/workflows/production-verification.yml` or `hardcode-check.yml`
- Test: PowerShell contract tests + integration smoke

- [ ] **Step 1: Add clean-DB migration smoke**
Start isolated SurrealDB, apply migrations from empty namespace/db, run app schema checks.

- [ ] **Step 2: Add upgrade smoke**
Restore/load previous fixture snapshot (synthetic) then apply current migrations; assert success and invariants.

- [ ] **Step 3: Add destructive-migration lint**
Fail on unreviewed destructive statements in new migrations unless allowlisted with reason.

- [ ] **Step 4: Verify**
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "<migration smoke command>"`  
Expected: exit 0.

- [ ] **Step 5: Commit**
`git add powershell/qa/gates/check-db-migrations.ps1 scripts/qa/db-migration-smoke.mjs .github/workflows/* powershell/tests/* && git commit -m "ci: add SurrealDB migration integrity gates"`

## Task 8: PowerShell/Script Static Analysis Gate

**Files:**
- Create: `powershell/qa/gates/check-powershell-lint.ps1`
- Create: `config/psscriptanalyzer-settings.psd1`
- Create: `config/psscriptanalyzer-baseline.json` (only if needed; dated)
- Modify: `.github/workflows/hardcode-check.yml`
- Modify: `lefthook.yml`
- Test: `powershell/tests/*PSScriptAnalyzer*.ps1`

- [ ] **Step 1: Write failing contract test**
Known-bad fixture fails; clean fixture passes.

- [ ] **Step 2: Implement gate**
Run PSScriptAnalyzer on `powershell/**/*.ps1`. Fail on Error/Warning (or agreed severity) above baseline. Baseline entries require reason/date.

- [ ] **Step 3: Wire CI + pre-push (changed scope)**
Blocking in CI.

- [ ] **Step 4: Verify**
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-powershell-lint.ps1` — exit 0.
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1` — PASS.

- [ ] **Step 5: Commit**
`git add powershell/qa/gates/check-powershell-lint.ps1 config/psscriptanalyzer-* .github/workflows/hardcode-check.yml lefthook.yml powershell/tests && git commit -m "ci: add PowerShell static analysis gate"`

## Task 9: Container Scan + SBOM + Provenance

**Files:**
- Modify: `.github/workflows/production-verification.yml`
- Modify: `.github/workflows/release.yml`
- Create: `scripts/qa/container-scan.test.mjs` (policy helper if used)
- Test: workflow contract tests + local command

- [ ] **Step 1: Add image vulnerability scan**
Scan built image with pinned Trivy/Grype. Fail on HIGH/CRITICAL (with reviewed allowlist only).

- [ ] **Step 2: Generate SBOM**
Produce SPDX/CycloneDX SBOM for release artifacts/image.

- [ ] **Step 3: Add provenance attestation**
Use pinned `actions/attest-build-provenance` for release artifacts.

- [ ] **Step 4: Verify**
Run: scan command against local built image — record exit code.
Run: `node --test scripts/release/*.test.mjs` — PASS.

- [ ] **Step 5: Commit**
`git add .github/workflows/production-verification.yml .github/workflows/release.yml scripts/qa/*container* scripts/release/* && git commit -m "ci: add container scan SBOM and provenance"`

## Task 10: Coverage and Fuzz Ratchets

**Files:**
- Modify: `config/coverage-baseline.json`
- Modify: `scripts/qa/coverage-ratchet.mjs`
- Modify: `.github/workflows/coverage-report.yml`
- Modify: `.github/workflows/fuzz.yml`
- Create: `fuzz/fuzz_targets/*` (real target)

- [ ] **Step 1: Measure real coverage baseline**
Run frontend coverage and record real numbers in `config/coverage-baseline.json`.

- [ ] **Step 2: Make coverage ratchet blocking when baseline exists**
CI fails on regression below baseline.

- [ ] **Step 3: Add one real fuzz target**
Start with config parser/protocol boundary. Smoke in scheduled workflow; promote to PR smoke only if < few minutes and stable.

- [ ] **Step 4: Verify**
Run: `node --test scripts/qa/coverage-ratchet.test.mjs` — PASS.
Run: fuzz smoke command — exit 0/no crash.

- [ ] **Step 5: Commit**
`git add config/coverage-baseline.json scripts/qa/coverage-ratchet.* .github/workflows/coverage-report.yml .github/workflows/fuzz.yml fuzz && git commit -m "ci: enforce coverage ratchet and real fuzz smoke"`

## Task 11: Final Enforcement Audit

**Files:**
- Modify: `docs/security/verification-gates.md`
- Modify: plan/status notes as needed

- [ ] **Step 1: Run repo-side contract tests**
Run: `node --test tests/docs/*.test.mjs scripts/qa/*.test.mjs scripts/release/*.test.mjs` — PASS.

- [ ] **Step 2: Run local gate equivalents**
Run: relevant PowerShell/Node gates touched by the work; record exact commands and exit codes.

- [ ] **Step 3: Verify GitHub required checks**
Run: `node scripts/qa/verify-required-checks.mjs --repo <owner>/<repo> --branch main` — exit 0.

- [ ] **Step 4: Confirm push protection/secret scanning settings**
Record admin evidence (API/UI screenshot). Do not claim enabled without evidence.

- [ ] **Step 5: Commit**
`git add docs/security/verification-gates.md && git commit -m "docs: record complete verification enforcement audit"`

---

## Execution Order (dependency-aware)

1. Task 1 (ruleset/check-name contract) — defines enforcement target.
2. Task 3 (actionlint) — protects workflow edits used by all later tasks.
3. Task 4 (pin actions/permissions) — hardens CI supply chain.
4. Task 2 (dependency review) — PR supply-chain gate.
5. Task 5/6/8 in parallel where files do not overlap (frontend/backend/script lint).
6. Task 7 (DB migration integrity) — needs isolated SurrealDB lane.
7. Task 9 (container/SBOM/provenance).
8. Task 10 (coverage/fuzz baselines).
9. Task 11 (audit + GitHub verification).

## Manual Admin Checklist (cannot be committed)

- [ ] Enable GitHub ruleset/branch protection on `main` with required checks above.
- [ ] Enable secret scanning + push protection.
- [ ] Enable Dependabot alerts/security updates.
- [ ] Enable CodeQL/code scanning default setup (and required check).
- [ ] Replace CODEOWNERS placeholder/team with real maintainers.
- [ ] Restrict bypass actors; audit bypass events.
- [ ] Protect release tags/branch rules as needed.
- [ ] Require signed commits if organization policy allows.

## Done Criteria

- Direct push to `main` blocked (PR required).
- Merge blocked unless all required checks pass on latest commit.
- Required checks include frontend, backend, DB, security, workflow-lint, dependency review, and release safety gates.
- Secret push blocked by GitHub push protection and gitleaks gate.
- Release artifacts have version/tag verification, checksums, SBOM, and provenance.
- New unsafe/lint bypass/regression has a failing gate (local or CI).