# Verification & Supply-Chain Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the missing repo-side verification, supply-chain, and review-enforcement gates so failing or unsafe code cannot land on `main` or be released without evidence.

**Architecture:** Extend the existing Lefthook + PowerShell/Node gate scripts + GitHub Actions model instead of adding a parallel CI system. Repo files define checks; GitHub branch protection (manual admin setting) makes required checks merge-blocking. Every new gate starts as a real command with a clear pass/fail exit code; noisy/slow scans start report-only only when explicitly marked, then ratchet to blocking.

**Tech Stack:** GitHub Actions (`.github/workflows/*.yml`), Lefthook (`lefthook.yml`), PowerShell gate scripts (`powershell/qa/gates/*.ps1`), Node scripts (`scripts/**/*.mjs`), Bun (`frontend/`, `bun@1.5.0`), Rust/Cargo (`rust 1.100.1`, cargo-deny, cargo-audit, cargo-nextest, clippy/rustfmt), SurrealDB external test service, GitHub dependency/secret scanning settings.

**Spec:** User request (2026-12-24): “give me a full advanced plan to add all thiss” following the gap analysis (branch protection/required checks, full Rust fmt gate, frontend dependency vulnerability scan, release supply-chain hardening/SBOM/provenance/attestations, Dependabot/Renovate, CODEOWNERS, dedicated secret/SAST scanning, coverage/fuzz with baselines). Grounded in current repo state (`lefthook.yml`, `.github/workflows/*`, `scripts/qa/rust-bypass-check.mjs`, `scripts/integrity/integrity-baseline.json`).

## Global Constraints

- Preserve current behavior and architecture; do not weaken or delete tests/gates to make them pass (AGENTS.md “Strict Rust build integrity”, “Evidence and verification”).
- Never add lint suppression, unsafe shortcuts, `--no-verify`, `|| true`, or `continue-on-error` for a required gate.
- Do not commit secrets/live operator config (`phoenix.toml`, `.env`, `operator.toml` are read-only to tooling).
- Pinned tool versions come from `config/versions.json` (`node 26.15.1`, `bun 1.5.0`, `rust 1.100.1`, `surrealdb 4.1.0`); do not hardcode alternate versions.
- Commands that run Cargo use the existing serialized/isolated pattern (`CARGO_TARGET_DIR` short path, `-j 1`, isolated SurrealDB for DB-backed tests; never embedded DB).
- GitHub branch protection/rulesets are admin settings outside the repo; plan repo-side artifacts and verification, mark admin actions manual.
- New checks must have an owner file, exact command, and evidence (command + exit code). Report-only mode is allowed only for a newly introduced noisy scan and must have a dated ratchet task to blocking.

## Review Focus

- Bypass path: a required check exists in YAML but is not a required GitHub status check / is bypassable by admin or `--no-verify`, so failing code can still merge.
- False-green formatting: `production-verification.yml` currently reports workspace Rust fmt drift and exits 0; a change can pass CI while the workspace is not fmt-clean.
- Dependency blind spot: frontend Bun deps are not audited in CI (`cargo audit` covers Rust only), so a vulnerable JS package can ship.
- Release provenance gap: a tag can be built/packaged without a proven green verification run or artifact attestation/SBOM, making releases hard to trust/trace.
- Flaky/non-actionable scan: a new secret/SAST/coverage/fuzz job fails on noise or lacks a baseline, causing developers to disable it (would violate policy) or ignore it.

---

### Task 1: Gate Inventory and GitHub Enforcement Contract

**Files:**
- Create: `docs/security/verification-gates.md`
- Create: `.github/CODEOWNERS`
- Modify: `.github/PULL_REQUEST_TEMPLATE.md` (only if missing a verification/evidence checkbox)
- Test: `node --test scripts/docs/tracked-files.test.mjs` (or add `scripts/docs/verification-gates.test.mjs` if a doc contract test is needed)

**Interfaces:**
- Consumes: existing workflow job names from `.github/workflows/hardcode-check.yml`, `docs-check.yml`, `production-verification.yml`; Lefthook job names from `lefthook.yml`.
- Produces: canonical human-readable gate matrix (`docs/security/verification-gates.md`) listing gate name, command, blocking scope (local/PR/main/tag), owner file, and required GitHub status-check name; CODEOWNERS review routing.

- [ ] **Step 1: Write the failing doc-contract test (only if adding a contract)**
Add `tests/docs/verification-gates.test.mjs` (or extend existing docs test) asserting `docs/security/verification-gates.md` exists and contains required headings `## Local hooks`, `## CI required checks`, `## Release checks`, and `## GitHub admin settings`.
```js
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
test("verification gate doc has required sections", () => {
  const doc = fs.readFileSync("docs/security/verification-gates.md", "utf8");
  for (const heading of ["## Local hooks", "## CI required checks", "## Release checks", "## GitHub admin settings"]) {
    assert.match(doc, new RegExp(`^${heading}`, "m"));
  }
});
```

- [ ] **Step 2: Run test to verify it fails**
Run: `node --test tests/docs/verification-gates.test.mjs`
Expected: FAIL with missing file/heading.

- [ ] **Step 3: Create `docs/security/verification-gates.md`**
Document the actual gates (names/commands copied from `lefthook.yml` and workflows). Include a “GitHub admin settings (manual)” section requiring: protect `main`, require PR, require status checks to pass, require branches up to date, disallow force-push/delete, restrict bypass, require CODEOWNERS review for owned paths. List exact status checks to require: `Hardcode checks / Repository safety and type checks`, `docs-check / Documentation consistency`, `Production foundation checks / Rust, frontend and isolated E2E (ubuntu-latest)`, `Production foundation checks / Rust, frontend and isolated E2E (windows-latest)`, `Production foundation checks / Rust dependency security audit`, `Production foundation checks / Rust formatting checks` (after Task 2 makes it fully blocking), and any new jobs added by later tasks.

- [ ] **Step 4: Create `.github/CODEOWNERS`**
Use conservative ownership (adjust team handles to real GitHub teams before merge):
```text
* @PHOENIX_OWNER_TEAM
/.github/workflows/ @PHOENIX_OWNER_TEAM
/lefthook.yml @PHOENIX_OWNER_TEAM
/scripts/qa/ @PHOENIX_OWNER_TEAM
/powershell/qa/ @PHOENIX_OWNER_TEAM
/config/versions.json @PHOENIX_OWNER_TEAM
/deny.toml @PHOENIX_OWNER_TEAM
```

- [ ] **Step 5: Run verification**
Run: `node --test tests/docs/verification-gates.test.mjs` (if added) and `node scripts/docs/check-docs.mjs`
Expected: PASS / exit 0.

- [ ] **Step 6: Manual admin step (record evidence)**
Run (read-only): `gh api repos/<owner>/<repo>/branches/main/protection` (or GitHub UI screenshot) after admin applies settings.
Expected: required status checks/reviews/force-push rules match the doc. Do not guess; record “not verified” if no admin access.

- [ ] **Step 7: Commit**
```bash
git add docs/security/verification-gates.md .github/CODEOWNERS .github/PULL_REQUEST_TEMPLATE.md tests/docs/verification-gates.test.mjs
git commit -m "docs: define verification gate matrix and code ownership"
```

### Task 2: Make Rust Formatting Fully Blocking

**Files:**
- Modify: `.github/workflows/production-verification.yml` (`rust-format` job)
- Modify: `lefthook.yml` (optional pre-push/commit fast fmt check for changed Rust files, only if cheap and non-conflicting)
- Modify/Create: `powershell/qa/gates/check-rust-format.ps1` (only if needed to support `-All` blocking mode)
- Test: `powershell/tests/Run-PowerShellTests.ps1` (add/extend contract test if script behavior changes)

**Interfaces:**
- Consumes: existing `powershell/qa/gates/check-rust-format.ps1` modes (`-Changed`, `-All`).
- Produces: CI job that fails when any workspace Rust file is not formatted (`cargo fmt --all --check` equivalent via script).

- [ ] **Step 1: Write the failing contract test for script behavior (if changing script)**
Add a Pester/PowerShell contract test asserting `-All` returns non-zero on a deliberately unformatted temp `.rs` file fixture (use existing PowerShell test style under `powershell/tests/`).

- [ ] **Step 2: Run test to verify it fails**
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1`
Expected: FAIL for the new case.

- [ ] **Step 3: Clean formatting baseline (one-time, scoped)**
Run: `cargo fmt --all`
Then: `cargo fmt --all -- --check`
Expected: exit 0. If the diff is huge, split by crate in separate commits but do not mix behavior changes.

- [ ] **Step 4: Make CI blocking**
In `.github/workflows/production-verification.yml`, replace the non-blocking “Report legacy workspace formatting drift...” step:
```yaml
      - name: Enforce workspace formatting
        shell: pwsh
        run: ./powershell/qa/gates/check-rust-format.ps1 -All
```
Do not keep `exit 0` on failure.

- [ ] **Step 5: Run verification**
Run: `cargo fmt --all -- --check`
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1`
Expected: both exit 0.

- [ ] **Step 6: Commit**
```bash
git add .github/workflows/production-verification.yml powershell/qa/gates/check-rust-format.ps1 powershell/tests
git commit -m "ci: enforce workspace rust formatting"
```

### Task 3: Frontend Dependency Vulnerability Scan

**Files:**
- Create: `scripts/qa/bun-audit.mjs` (wrapper that runs audit and enforces policy)
- Create: `config/bun-audit-allowlist.json` (empty by default; only time-bound reviewed exceptions)
- Modify: `frontend/package.json` (add `audit`/`audit:ci` script if missing)
- Modify: `.github/workflows/hardcode-check.yml` (add blocking audit step after frontend install/typecheck)
- Modify: `lefthook.yml` (optional pre-push `frontend-dependency-audit` job; include only if runtime is acceptable)
- Test: `node --test scripts/qa/bun-audit.test.mjs`

**Interfaces:**
- Consumes: `frontend/bun.lock` / `frontend/package.json`, Bun 1.5.0.
- Produces: failing exit code on unallowlisted vulnerable frontend deps; machine-readable report artifact in CI (optional).

- [ ] **Step 1: Write the failing wrapper test**
Create `scripts/qa/bun-audit.test.mjs` with fixtures:
```js
test("fails when audit report contains unallowlisted vulnerability", async () => {
  const code = await runWrapper({ report: fixture("high-vuln.json"), allowlist: [] });
  assert.equal(code, 1);
});
test("passes when vulnerability is allowlisted with expiry", async () => { /* ... */ });
```

- [ ] **Step 2: Run test to verify it fails**
Run: `node --test scripts/qa/bun-audit.test.mjs`
Expected: FAIL (script missing).

- [ ] **Step 3: Implement `scripts/qa/bun-audit.mjs`**
Implement minimal wrapper: run `bun audit --json` in `frontend/` (or parse `bun audit` output format supported by Bun 1.5.0), compare against `config/bun-audit-allowlist.json` schema `{ "advisories": [{ "id": "...", "package": "...", "expires": "YYYY-MM-DD", "reason": "..." }] }`, fail on unallowlisted or expired allowlist entries. Print exact command, summary counts, and failing advisories.

- [ ] **Step 4: Wire scripts/CI**
Add to `frontend/package.json`:
```json
"audit:ci": "node ../scripts/qa/bun-audit.mjs"
```
Add CI step in `hardcode-check.yml` (after install):
```yaml
      - name: Frontend dependency audit (blocking)
        working-directory: frontend
        run: bun run audit:ci
```

- [ ] **Step 5: Run verification**
Run: `node --test scripts/qa/bun-audit.test.mjs`
Run: `cd frontend && bun run audit:ci`
Expected: PASS, or actionable failure listing real advisories (then fix/update deps before merging).

- [ ] **Step 6: Commit**
```bash
git add scripts/qa/bun-audit.mjs scripts/qa/bun-audit.test.mjs config/bun-audit-allowlist.json frontend/package.json .github/workflows/hardcode-check.yml lefthook.yml
git commit -m "ci: add frontend dependency audit gate"
```

### Task 4: Automated Dependency Update PRs (Dependabot)

**Files:**
- Create: `.github/dependabot.yml`
- Modify: `docs/security/verification-gates.md` (document update policy)
- Test: YAML parse check / `node` simple validation script (optional)

**Interfaces:**
- Consumes: ecosystem dirs (`/` Cargo, `/frontend` bun/npm, `/` github-actions).
- Produces: scheduled update PRs that must pass existing required checks.

- [ ] **Step 1: Write a failing validation test**
Add `tests/docs/dependabot-config.test.mjs` asserting file exists and contains `package-ecosystem: "cargo"`, `"github-actions"`, and `"npm"` (frontend/bun lock ecosystem) with `directory` entries.
Run: `node --test tests/docs/dependabot-config.test.mjs`
Expected: FAIL.

- [ ] **Step 2: Create `.github/dependabot.yml`**
```yaml
version: 2
updates:
  - package-ecosystem: "cargo"
    directory: "/"
    schedule: { interval: "weekly" }
    open-pull-requests-limit: 10
  - package-ecosystem: "npm"
    directory: "/frontend"
    schedule: { interval: "weekly" }
    open-pull-requests-limit: 10
  - package-ecosystem: "github-actions"
    directory: "/"
    schedule: { interval: "weekly" }
    open-pull-requests-limit: 10
```
Keep groups conservative; do not auto-merge.

- [ ] **Step 3: Run verification**
Run: `node --test tests/docs/dependabot-config.test.mjs`
Run: `node -e "require('fs').readFileSync('.github/dependabot.yml','utf8')"` (basic read) or `bun x yaml-lint` only if already available.
Expected: PASS.

- [ ] **Step 4: Commit**
```bash
git add .github/dependabot.yml docs/security/verification-gates.md tests/docs/dependabot-config.test.mjs
git commit -m "chore: add dependabot update automation"
```

### Task 5: Dedicated Secret Scanning and SAST

**Files:**
- Create: `.github/workflows/security-scan.yml`
- Create: `.gitleaks.toml` (allowlist only for reviewed false positives; empty/default strict first)
- Modify: `docs/security/verification-gates.md`
- Test: workflow YAML parse test; local gitleaks command if available.

**Interfaces:**
- Consumes: full git history on PR/push (`fetch-depth: 0` for secret scan).
- Produces: blocking secret scan results; code scanning alerts for JS/TS; optional scorecard.

- [ ] **Step 1: Write failing workflow-contract test**
Extend/add test asserting `.github/workflows/security-scan.yml` exists, triggers on `pull_request` and `push` to `main`, and contains a `gitleaks` job with no `continue-on-error`.
Run: `node --test tests/docs/security-scan-workflow.test.mjs`
Expected: FAIL.

- [ ] **Step 2: Add `security-scan.yml`**
Include:
```yaml
name: Security scan
on:
  pull_request:
  push:
    branches: [main]
permissions:
  contents: read
  security-events: write
jobs:
  gitleaks:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with: { fetch-depth: 0 }
      - uses: gitleaks/gitleaks-action@<pinned-sha> # pin deliberately
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
  codeql-js:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: github/codeql-action/init@<pinned-sha>
        with: { languages: javascript-typescript }
      - uses: github/codeql-action/analyze@<pinned-sha>
```
Pin action SHAs (same style as existing workflows). Do not add Rust CodeQL unless support is confirmed; document that as follow-up.

- [ ] **Step 3: Add/confirm gitleaks config**
Create `.gitleaks.toml` only if needed for a reviewed false positive; every allowlist entry includes comment/reason.

- [ ] **Step 4: Run verification**
Run: `node --test tests/docs/security-scan-workflow.test.mjs`
Run (if gitleaks installed locally): `gitleaks detect --source . --no-banner --redact`
Expected: exit 0 / no leaks.

- [ ] **Step 5: Commit**
```bash
git add .github/workflows/security-scan.yml .gitleaks.toml docs/security/verification-gates.md tests/docs/security-scan-workflow.test.mjs
git commit -m "ci: add secret scanning and JS/TS code scanning"
```

### Task 6: Release Supply-Chain Hardening (Tag/Build/SBOM/Provenance)

**Files:**
- Modify: `.github/workflows/release.yml`
- Modify: `.github/workflows/production-verification.yml` (only if reusable workflow/call needed)
- Create: `scripts/release/verify-release-tag.mjs` (assert tag matches `config/versions.json` and source commit is on allowed branch / has required checks)
- Test: `node --test scripts/release/verify-release-tag.test.mjs`

**Interfaces:**
- Consumes: `config/versions.json` version, git tag ref, GitHub API check-run status (read-only via `gh`/token in CI).
- Produces: release job that refuses mismatched/unverified tags; artifacts with checksums + SBOM + provenance attestation.

- [ ] **Step 1: Write failing tag-verification test**
```js
test("rejects tag that does not match config version", () => {
  assert.equal(validateTag({ tag: "v0.2.0", version: "0.1.0" }).ok, false);
});
```
Run: `node --test scripts/release/verify-release-tag.test.mjs`
Expected: FAIL.

- [ ] **Step 2: Implement `verify-release-tag.mjs`**
Check: tag `v${config.versions.json.phoenix}` matches ref; commit is reachable from `main` (or explicitly allowed release branch); optionally verify required checks via GitHub API when token present. Exit non-zero with actionable message.

- [ ] **Step 3: Harden `release.yml`**
Add before builds:
```yaml
      - name: Verify release tag/source
        run: node scripts/release/verify-release-tag.mjs
        env:
          GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```
Add SBOM generation (e.g. `anchore/sbom-action` pinned SHA) and artifact attestation (`actions/attest-build-provenance` pinned SHA) for release archives/installers. Keep permissions minimal (`contents: write`, `attestations: write`, `id-token: write` only where needed).

- [ ] **Step 4: Run verification**
Run: `node --test scripts/release/verify-release-tag.test.mjs`
Run: `node scripts/version/sync-version.mjs --check`
Expected: PASS.

- [ ] **Step 5: Commit**
```bash
git add .github/workflows/release.yml scripts/release/verify-release-tag.mjs scripts/release/verify-release-tag.test.mjs
git commit -m "ci: harden release tag verification and artifact provenance"
```

### Task 7: Coverage Baseline and Ratchet

**Files:**
- Modify: `frontend/package.json` / frontend coverage config (only where needed)
- Create: `scripts/qa/coverage-ratchet.mjs`
- Create: `config/coverage-baseline.json`
- Modify: `.github/workflows/production-verification.yml` (add non-blocking report first, then blocking after baseline)
- Test: `node --test scripts/qa/coverage-ratchet.test.mjs`

**Interfaces:**
- Consumes: frontend coverage output (`frontend/coverage/*` or existing `test:coverage`), Rust coverage output if added (`cargo llvm-cov` / nextest+llvm-cov) — choose one Rust tool and pin it.
- Produces: coverage report artifact; ratchet that fails only on regression below baseline once baseline is established.

- [ ] **Step 1: Write failing ratchet test**
```js
test("fails when line coverage drops below baseline", () => {
  assert.equal(compare({ lines: 72.1 }, { lines: 73.0 }).ok, false);
});
```
Run: `node --test scripts/qa/coverage-ratchet.test.mjs`
Expected: FAIL.

- [ ] **Step 2: Implement `coverage-ratchet.mjs`**
Read measured summary + `config/coverage-baseline.json`; fail on decrease beyond configured epsilon; allow `--write-baseline` only when coverage >= current baseline.

- [ ] **Step 3: Measure baseline (no gate yet)**
Run: `cd frontend && bun run test:coverage` (or existing coverage scripts).
Record baseline numbers in `config/coverage-baseline.json` with date/command.
Expected: baseline captured from real run.

- [ ] **Step 4: Add CI report job/steps**
Start as report artifact upload (non-blocking) for first run; after baseline is stable, add blocking `node scripts/qa/coverage-ratchet.mjs --check`.

- [ ] **Step 5: Run verification**
Run: `node --test scripts/qa/coverage-ratchet.test.mjs`
Run: `node scripts/qa/coverage-ratchet.mjs --check`
Expected: PASS.

- [ ] **Step 6: Commit**
```bash
git add scripts/qa/coverage-ratchet.mjs scripts/qa/coverage-ratchet.test.mjs config/coverage-baseline.json frontend/package.json .github/workflows/production-verification.yml
git commit -m "ci: add coverage baseline ratchet"
```

### Task 8: Fuzz / Property Security Lane (Scoped)

**Files:**
- Create: `fuzz/` (cargo-fuzz targets) or `tests/fuzz/` harness docs if using bolero/proptest; prefer existing project test style.
- Create: `.github/workflows/fuzz.yml` (scheduled + manual, not PR-blocking initially)
- Modify: `docs/security/verification-gates.md`
- Test: local smoke run of each fuzz target for a fixed short duration.

**Interfaces:**
- Consumes: parser/input-boundary surfaces (SurrealQL/query builders, config parsers, protocol/message parsers) — pick real targets from code.
- Produces: time-bounded fuzz smoke command; scheduled CI fuzz job storing crashes as artifacts.

- [ ] **Step 1: Identify real fuzz targets (no speculative harness)**
Run: `rg -n "parse|from_str|deserialize|decode" crates --glob '*.rs'` and select 1-2 high-risk input boundaries.
Record chosen targets in plan/commit message.

- [ ] **Step 2: Add minimal fuzz target(s)**
Create a cargo-fuzz target per chosen boundary with a small seed corpus. No new unsafe.

- [ ] **Step 3: Run local smoke**
Run: `cargo +nightly fuzz run <target> -- -max_total_time=30` (or project-supported equivalent)
Expected: no crash; command exits 0.

- [ ] **Step 4: Add scheduled workflow**
`.github/workflows/fuzz.yml` with `workflow_dispatch` and weekly schedule; short time budget; upload crash artifacts; non-blocking for PRs initially.

- [ ] **Step 5: Commit**
```bash
git add fuzz .github/workflows/fuzz.yml docs/security/verification-gates.md
git commit -m "test: add scheduled fuzz smoke for input boundaries"
```

### Task 9: Align Baseline/Doc Drift and Final Verification

**Files:**
- Modify: `AGENTS.md` (only the stale integrity-baseline numbers sentence) or `scripts/integrity/integrity-baseline.json` reference note — make source of truth explicit.
- Modify: `docs/security/verification-gates.md` (final status/check names)
- Test: docs checks + relevant scripts.

**Interfaces:**
- Consumes: `scripts/integrity/integrity-baseline.json` measured values; actual workflow job names.
- Produces: no doc drift for baseline numbers; verification evidence.

- [ ] **Step 1: Write/update a small doc consistency assertion (if present)**
If there is an existing test that checks AGENTS/baseline consistency, extend it; otherwise add a focused test comparing AGENTS baseline section to `scripts/integrity/integrity-baseline.json` values or change AGENTS to reference the JSON as source of truth.

- [ ] **Step 2: Fix the drift**
Update AGENTS baseline line to match `scripts/integrity/integrity-baseline.json` (measured 2026-12-24: 102 unsafe / 157 allow-expect, per JSON) or replace hard numbers with “see `scripts/integrity/integrity-baseline.json`”.

- [ ] **Step 3: Run full local verification for touched scope**
Run: `node scripts/docs/check-docs.mjs`
Run: `node --test tests/docs/*.test.mjs scripts/release/verify-release-tag.test.mjs scripts/qa/bun-audit.test.mjs scripts/qa/coverage-ratchet.test.mjs`
Run: `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1` (if PS touched)
Expected: all exit 0; report exact command + exit code.

- [ ] **Step 4: Record evidence**
Update the PR/commit notes with commands, exit codes, and any manual GitHub admin steps still pending.

- [ ] **Step 5: Commit**
```bash
git add AGENTS.md docs/security/verification-gates.md tests/docs
git commit -m "docs: align verification baseline references"
```
