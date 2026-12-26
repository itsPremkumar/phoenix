# Verification Hardening Phase 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the remaining enforcement gaps after phase 1 by making GitHub-side checks mandatory, adding workflow/lint/supply-chain gates, and turning report-only coverage/fuzz into measured baselines.

**Architecture:** Build on the existing Lefthook + `.github/workflows/*` + `scripts/qa/*` + `powershell/qa/gates/*` model. Repo files provide deterministic commands and evidence; GitHub rulesets/branch protection provide the actual push/merge block. New scanners start with a measured baseline or narrow scope, then become required checks.

**Tech Stack:** GitHub Actions/rulesets, actionlint, CodeQL, gitleaks, Bun, Node, PowerShell/PSScriptAnalyzer, Rust (`cargo`/clippy/nextest/deny/audit/fuzz), Trivy or Grype, Syft/GitHub attestations, existing Phoenix gate scripts.

**Spec:** User request (2026-12-24): “give me an advanced plan to implement it” for remaining gaps (branch protection/required checks, workflow/action linting, shell/PowerShell linting, container/image scan, coverage baseline ratchet, fuzz depth, SBOM/provenance attestations, real CODEOWNERS handles, push-protection settings), covering frontend, backend, database, and release.

## Global Constraints

- Do not weaken existing gates, tests, or lint policy (`AGENTS.md`).
- Do not add `allow`/unsafe bypasses, `--no-verify`, `continue-on-error` for required gates, or secret material.
- Pinned tool versions come from `config/versions.json`; new tool versions are added there when they become source-of-truth.
- GitHub rulesets/branch protection/push protection are admin settings; repo changes must document and verify them, not pretend code can enforce them alone.
- Cargo/DB checks keep existing isolation rules: short `CARGO_TARGET_DIR`, `-j 1`, real isolated SurrealDB, no embedded DB.
- Report-only is allowed only for a newly introduced noisy scan with a dated ratchet issue/commit plan; default is blocking.

## Review Focus

- False sense of enforcement: workflow exists but is not a required GitHub check, so push/merge still succeeds.
- Unpinned scanner supply chain: CI downloads “latest” tooling or floating actions, making gates non-reproducible.
- Baseline laundering: a new lint/scan baseline is generated from current failures without review, hiding real defects.
- Release trust gap: checksum exists but artifact provenance/SBOM is missing or unattested.
- Noisy/non-actionable gate: scanner floods false positives and pressures bypass; every new gate needs owner, scope, allowlist schema, and ratchet.

---

### Task 1: Enforce GitHub Push/Merge Protection (Admin + Evidence)

**Files:**
- Modify: `docs/security/verification-gates.md`
- Modify: `.github/CODEOWNERS`
- Create: `scripts/qa/verify-required-checks.mjs`
- Test: `node --test scripts/qa/verify-required-checks.test.mjs`

**Interfaces:**
- Consumes: expected check names from `docs/security/verification-gates.md` (or a small JSON constant in script).
- Produces: read-only verification command for required checks/ruleset; real CODEOWNERS handles.

- [ ] **Step 1: Write failing test for required-check contract**
```js
test("required check list includes security scan jobs", () => {
  assert.ok(REQUIRED_CHECKS.includes("Security scan / Secret leak scan"));
  assert.ok(REQUIRED_CHECKS.includes("Security scan / CodeQL (JavaScript/TypeScript)"));
});
```
Run: `node --test scripts/qa/verify-required-checks.test.mjs`  
Expected: FAIL (missing script/export).

- [ ] **Step 2: Implement `scripts/qa/verify-required-checks.mjs`**
Read-only script: accepts `--repo owner/name` and optional `--branch main`; when `gh` auth is available, calls `gh api repos/$repo/branches/$branch/protection` or rulesets API and compares required status checks to the expected list. Exit 0 on match, 1 on mismatch, 2 on missing auth/permission (report “not verified”, do not guess).

- [ ] **Step 3: Replace CODEOWNERS placeholders**
Update `.github/CODEOWNERS` with real GitHub user/team handles (from repo admin). Keep path coverage for workflows, gates, config, security docs, release scripts.

- [ ] **Step 4: Update gate doc with exact required check names**
Add the phase-1 security scan jobs as required. Include admin steps: require PR, 1+ approval, CODEOWNER review, dismiss stale approvals, up-to-date branch, no force-push/delete, no bypass, secret scanning + push protection enabled.

- [ ] **Step 5: Run verification**
Run: `node --test scripts/qa/verify-required-checks.test.mjs`  
Run (admin environment): `node scripts/qa/verify-required-checks.mjs --repo <owner>/<repo> --branch main`  
Expected: tests PASS; script PASS or explicit “not verified”.

- [ ] **Step 6: Commit**
```bash
git add docs/security/verification-gates.md .github/CODEOWNERS scripts/qa/verify-required-checks.mjs scripts/qa/verify-required-checks.test.mjs
git commit -m "ci: codify required GitHub checks and code owner enforcement"
```

### Task 2: Workflow Linting (actionlint) as Blocking Gate

**Files:**
- Create: `.github/workflows/actionlint.yml` (or add job to `hardcode-check.yml`)
- Create: `scripts/qa/actionlint.ps1` or `scripts/qa/run-actionlint.mjs`
- Modify: `config/versions.json` (add `actionlint` version)
- Modify: `lefthook.yml` (optional pre-push local actionlint when workflow files changed)
- Test: `node --test scripts/qa/actionlint-config.test.mjs`

**Interfaces:**
- Consumes: `.github/workflows/*.yml`.
- Produces: blocking actionlint result with pinned version.

- [ ] **Step 1: Write failing config test**
Assert `config/versions.json` has `actionlint` and workflow uses that version (no `latest`).
Run: `node --test scripts/qa/actionlint-config.test.mjs` — FAIL.

- [ ] **Step 2: Add pinned actionlint runner**
Install pinned actionlint binary in CI (checksum verified) or use a pinned action SHA. Run:
```bash
actionlint -color
```
Expected: exit 0.

- [ ] **Step 3: Wire to CI/local**
Add workflow/job `Actionlint / workflow lint`. Optionally add lefthook job when `glob: ".github/workflows/*.yml"`.

- [ ] **Step 4: Run verification**
Run: `node --test scripts/qa/actionlint-config.test.mjs`  
Run: local actionlint command (record exact command/exit code).  
Expected: PASS.

- [ ] **Step 5: Commit**
```bash
git add .github/workflows/actionlint.yml scripts/qa/run-actionlint.mjs config/versions.json lefthook.yml tests/...
git commit -m "ci: add blocking actionlint workflow gate"
```

### Task 3: PowerShell and Shell Static Analysis (Baselined, then Blocking)

**Files:**
- Create: `powershell/qa/gates/check-powershell-lint.ps1`
- Create: `config/psscriptanalyzer-baseline.json` (or settings file)
- Modify: `.github/workflows/hardcode-check.yml`
- Modify: `lefthook.yml` (optional changed-scope)
- Test: `powershell/tests/PSScriptAnalyzerGate.Tests.ps1` (or existing contract test style)

**Interfaces:**
- Consumes: `powershell/**/*.ps1`.
- Produces: PSScriptAnalyzer results; fails on new/high-severity violations.

- [ ] **Step 1: Write failing contract test**
Test that gate exits non-zero on a known-bad fixture and zero on a clean fixture.
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1` — FAIL for new test.

- [ ] **Step 2: Implement gate**
Run PSScriptAnalyzer with a checked-in settings file. First run records baseline only for existing violations; new violations fail. Avoid `-ErrorAction SilentlyContinue` masking.

- [ ] **Step 3: Wire CI**
Add `PowerShell static analysis (blocking)` step in `hardcode-check.yml`.

- [ ] **Step 4: Run verification**
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-powershell-lint.ps1`  
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1`  
Expected: PASS.

- [ ] **Step 5: Commit**
```bash
git add powershell/qa/gates/check-powershell-lint.ps1 config/psscriptanalyzer-baseline.json .github/workflows/hardcode-check.yml powershell/tests
git commit -m "ci: add PowerShell static analysis gate"
```

### Task 4: Container/Image Vulnerability Scan

**Files:**
- Modify: `.github/workflows/production-verification.yml` (`container-build` job) or create `.github/workflows/container-scan.yml`
- Create: `config/container-scan-allowlist.json` (empty default, time-bound exceptions only)
- Create: `scripts/qa/container-scan.mjs` (optional wrapper)
- Test: `node --test scripts/qa/container-scan.test.mjs`

**Interfaces:**
- Consumes: built `phoenix:verification` image.
- Produces: blocking high/critical vulnerability report; SBOM optional.

- [ ] **Step 1: Write failing wrapper/policy test**
Test allowlist expiry and severity threshold logic.
Run: `node --test scripts/qa/container-scan.test.mjs` — FAIL.

- [ ] **Step 2: Add scanner step**
Use pinned Trivy/Grype action/SHA. Scan local image:
```yaml
- name: Scan container image
  run: trivy image --exit-code 1 --severity HIGH,CRITICAL --ignore-unfixed false phoenix:verification
```
(Exact command depends on chosen tool; pin version.)

- [ ] **Step 3: Upload report artifact**
Upload JSON report for audit; do not upload secrets.

- [ ] **Step 4: Run verification**
Run: local scan command against built image (record exit code).  
Run: `node --test scripts/qa/container-scan.test.mjs`  
Expected: PASS or actionable vulnerabilities fixed/allowlisted with expiry+reason.

- [ ] **Step 5: Commit**
```bash
git add .github/workflows/production-verification.yml config/container-scan-allowlist.json scripts/qa/container-scan.mjs scripts/qa/container-scan.test.mjs
git commit -m "ci: add container vulnerability scan gate"
```

### Task 5: Coverage Baseline Measurement and Blocking Ratchet

**Files:**
- Modify: `config/coverage-baseline.json`
- Modify: `.github/workflows/coverage-report.yml`
- Modify: `scripts/qa/coverage-ratchet.mjs` (only if needed for real coverage format)
- Test: `node --test scripts/qa/coverage-ratchet.test.mjs`

**Interfaces:**
- Consumes: real frontend coverage summary (`frontend/coverage/coverage-summary.json`) and optionally Rust coverage report.
- Produces: measured baseline numbers; blocking ratchet after measurement.

- [ ] **Step 1: Measure real frontend coverage**
Run: `cd frontend && bun run test:coverage`  
Expected: coverage summary generated.

- [ ] **Step 2: Write baseline from measured output**
Run: `node scripts/qa/coverage-ratchet.mjs --write-baseline --summary frontend/coverage/coverage-summary.json --baseline config/coverage-baseline.json`  
Expected: `config/coverage-baseline.json` contains measured numbers/date.

- [ ] **Step 3: Make ratchet blocking**
Update `coverage-report.yml` to run `--check` blocking when baseline is measured (or move into required workflow once stable). Add Rust coverage lane separately if tooling is pinned and stable.

- [ ] **Step 4: Run verification**
Run: `node scripts/qa/coverage-ratchet.mjs --check --summary frontend/coverage/coverage-summary.json --baseline config/coverage-baseline.json`  
Run: `node --test scripts/qa/coverage-ratchet.test.mjs`  
Expected: PASS.

- [ ] **Step 5: Commit**
```bash
git add config/coverage-baseline.json .github/workflows/coverage-report.yml scripts/qa/coverage-ratchet.mjs scripts/qa/coverage-ratchet.test.mjs
git commit -m "ci: measure and enforce coverage baseline ratchet"
```

### Task 6: Real Fuzz Targets for Input Boundaries

**Files:**
- Create: `fuzz/Cargo.toml` and `fuzz/fuzz_targets/*.rs` (cargo-fuzz) or `crates/*/tests/fuzz_*.rs` (bolero/proptest) depending chosen harness
- Modify: `.github/workflows/fuzz.yml`
- Modify: `fuzz/README.md`
- Test: local fuzz smoke command

**Interfaces:**
- Consumes: real parse/config/protocol entry points (start with `phoenix-config` model/owner/endpoints parsing).
- Produces: reproducible fuzz smoke command and crash artifacts.

- [ ] **Step 1: Pick one real target**
Target `phoenix-config` TOML/JSON parsing functions used by runtime config load. Record exact function/entry point.

- [ ] **Step 2: Add minimal harness**
Create a cargo-fuzz target that feeds bytes/strings into the parser and asserts “no panic/UB” (result may be Err).

- [ ] **Step 3: Run smoke**
Run: `cargo +nightly fuzz run <target> -- -max_total_time=30` (or pinned equivalent)  
Expected: exit 0, no crash artifact.

- [ ] **Step 4: Wire scheduled CI**
Update `.github/workflows/fuzz.yml` to run the real fuzz target on schedule/workflow_dispatch with bounded time and artifact upload on failure.

- [ ] **Step 5: Commit**
```bash
git add fuzz .github/workflows/fuzz.yml
git commit -m "test: add real fuzz smoke target for config parsing"
```

### Task 7: Release SBOM and Provenance Attestations

**Files:**
- Modify: `.github/workflows/release.yml`
- Create: `scripts/release/generate-sbom.mjs` (optional wrapper) or use pinned action
- Test: `node --test scripts/release/release-artifacts.test.mjs`

**Interfaces:**
- Consumes: release archives/installers produced by existing jobs.
- Produces: SHA256 checksums (already added), SBOM, and GitHub provenance attestation.

- [ ] **Step 1: Write failing artifact-contract test**
Assert release workflow contains SBOM/provenance steps and required permissions (`attestations: write`, `id-token: write`).
Run: `node --test scripts/release/release-artifacts.test.mjs` — FAIL.

- [ ] **Step 2: Add SBOM generation**
Use pinned action/tool (Syft/Anchore action pinned SHA). Generate SBOM per archive:
```yaml
- uses: anchore/sbom-action@<pinned-sha>
  with:
    path: phoenix-${{ matrix.target }}.tar.gz
    artifact-name: phoenix-${{ matrix.target }}.sbom.spdx.json
```

- [ ] **Step 3: Add provenance attestation**
Use pinned `actions/attest-build-provenance@<pinned-sha>` for release files. Keep permissions minimal.

- [ ] **Step 4: Run verification**
Run: `node --test scripts/release/release-artifacts.test.mjs`  
Run: workflow YAML sanity check/actionlint.  
Expected: PASS.

- [ ] **Step 5: Commit**
```bash
git add .github/workflows/release.yml scripts/release/generate-sbom.mjs scripts/release/release-artifacts.test.mjs
git commit -m "ci: add release SBOM and provenance attestations"
```

### Task 8: Final Enforcement Audit

**Files:**
- Modify: `docs/security/verification-gates.md`
- Modify: `docs/superpowers/plans/2026-12-24-verification-hardening-phase2-plan.md` (checklist state only if used as tracker)

**Interfaces:**
- Consumes: workflow/job names, ruleset evidence, gate scripts.
- Produces: final checklist with evidence/remaining manual admin items.

- [ ] **Step 1: Run repo-side checks**
Run: `node --test tests/docs/*.test.mjs scripts/qa/*.test.mjs scripts/release/*.test.mjs`  
Run: `node scripts/qa/rust-bypass-check.mjs`  
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1` (if PowerShell gates changed)  
Expected: PASS.

- [ ] **Step 2: Verify GitHub-side enforcement**
Run: `node scripts/qa/verify-required-checks.mjs --repo <owner>/<repo> --branch main`  
Expected: PASS, or “not verified” with exact missing admin permission.

- [ ] **Step 3: Record evidence**
Document commands, exit codes, required-check names, and any manual admin actions still pending.

- [ ] **Step 4: Commit**
```bash
git add docs/security/verification-gates.md
git commit -m "docs: record phase 2 verification enforcement evidence"
```
