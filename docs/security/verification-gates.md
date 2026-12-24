# Verification Gates

This document is the canonical map of checks that block bad code before it lands or is released. Repo files define the commands; GitHub branch protection/rulesets make the CI checks merge-blocking.

## Local hooks

Managed by `lefthook.yml`. Hooks are installed in `.git/hooks/pre-commit` and `.git/hooks/pre-push` (run `bunx lefthook install` from `frontend/`).

| Hook | Gate | Command / source | Blocking |
|---|---|---|---|
| pre-commit | biome | `bun x biome lint --write {staged_files}` (`frontend/`) | Yes (staged frontend TS/TSX) |
| pre-commit | oxlint | `bun x oxlint {staged_files}` (`frontend/`) | Yes (staged frontend TS/TSX) |
| pre-push | frontend-verification | `bun run verify:pre-push` (`frontend/`) | Yes |
| pre-push | architecture-boundaries | `bun x depcruise src --config ../.dependency-cruiser.cjs --output-type err` (`frontend/`) | Yes |
| pre-push | unused-code-inventory | `bun x knip --no-exit-code` (`frontend/`) | No (report only) |
| pre-push | powershell-contract-tests | `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/tests/Run-PowerShellTests.ps1` | Yes |
| pre-push | surrealql-static-validation | `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-surrealql.ps1` | Yes |
| pre-push | endpoint-config-drift | `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/check-endpoint-drift.ps1` | Yes |
| pre-push | secret-and-machine-path-sweep | `powershell -NoProfile -ExecutionPolicy Bypass -File powershell/qa/gates/verify-hardcodes.ps1` | Yes |
| pre-push | generated-documentation-facts | `node scripts/docs/generate-facts.mjs --check` | Yes |
| pre-push | documentation-generator-regression | `node --test scripts/docs/tracked-files.test.mjs` | Yes |
| pre-push | documentation-contracts | `node scripts/docs/check-docs.mjs` | Yes |
| pre-push | documented-environment-variables | `node scripts/docs/check-env-vars.mjs --check` | Yes |
| pre-push | changed-scope-rust | `node scripts/qa/pre-push-gate.mjs` (uses pushed refs, checks exact pushed commit in temp worktree, serializes Cargo/isolated DB) | Yes |

**Bypass policy:** do not use `--no-verify` or `LEFTHOOK=0` (AGENTS.md). Local hooks are convenience/speed gates; GitHub required checks are the enforcement backstop.

## CI required checks

All run on pull requests and pushes to `main` unless noted. The **Required check name** column is the exact GitHub status check name to select in branch protection/rulesets (it matches `scripts/qa/verify-required-checks.mjs`).

| Required check name | Workflow / job | Source | What it blocks |
|---|---|---|---|
| `Repository safety and type checks` | Hardcode checks / Repository safety and type checks | `.github/workflows/hardcode-check.yml` | Secret/PII sweep, endpoint drift, plugin format/status consistency, PowerShell contract tests, version/model/config/protocol/generated-artifact checks, SurrealQL validation, frontend typecheck, frontend dependency audit |
| `Documentation consistency` | docs-check / Documentation consistency | `.github/workflows/docs-check.yml` | Generated facts, docs links/JSON/versions/index targets, env-var documentation |
| `Rust, frontend and isolated E2E (ubuntu-latest)` | Production foundation checks / Rust, frontend and isolated E2E (ubuntu-latest) | `.github/workflows/production-verification.yml` | Warnings-denied Cargo check/clippy, nextest workspace tests, doctests, rustdoc `-D warnings`, frontend verify, isolated browser E2E, gate contracts |
| `Rust, frontend and isolated E2E (windows-latest)` | Production foundation checks / Rust, frontend and isolated E2E (windows-latest) | `.github/workflows/production-verification.yml` | Same as Ubuntu matrix leg |
| `Rust dependency security audit` | Production foundation checks / Rust dependency security audit | `.github/workflows/production-verification.yml` | `cargo audit` |
| `Rust formatting checks` | Production foundation checks / Rust formatting checks | `.github/workflows/production-verification.yml` | Changed-scope fmt enforcement + workspace `cargo fmt --all --check` |
| `Secret leak scan` | Security scan / Secret leak scan | `.github/workflows/security-scan.yml` | Committed secret leaks (full history scan) |
| `CodeQL (JavaScript/TypeScript)` | Security scan / CodeQL (JavaScript/TypeScript) | `.github/workflows/security-scan.yml` | JavaScript/TypeScript code scanning alerts |
| `Actionlint / workflow lint` | Actionlint / workflow lint | `.github/workflows/actionlint.yml` | GitHub workflow YAML/action expression correctness |
| `Dependency review` | Dependency review / Dependency review | `.github/workflows/dependency-review.yml` | PR dependency vulnerability/license policy |
| `Build image and scan for vulnerabilities` | Container scan / Build image and scan for vulnerabilities | `.github/workflows/container-scan.yml` | Container image HIGH/CRITICAL vulnerabilities (Trivy) |

## Release checks

| Workflow / job | Source | What it blocks |
|---|---|---|
| Release Local Binaries / build (matrix) | `.github/workflows/release.yml` | Version/tag mismatch, release build/package failures; emits checksums/SBOM/provenance attestations |
| Release Local Binaries / windows-desktop-app | `.github/workflows/release.yml` | Windows desktop package build and release asset integrity |

Release tags must match `config/versions.json` (`v<phoenix>`). Release workflow verifies tag/source before building.

## GitHub admin settings

These are repository settings (not enforceable by committed files alone). An admin must configure:

- Protect `main` (branch protection or ruleset).
- Require pull request before merging; require at least 1 approving review; dismiss stale approvals on new commits.
- Require review from Code Owners for owned paths (`.github/CODEOWNERS`).
- Require status checks to pass before merging; require branches to be up to date.
- Required status checks (exact GitHub check names):
  - `Repository safety and type checks` (Hardcode checks)
  - `Documentation consistency` (docs-check)
  - `Rust, frontend and isolated E2E (ubuntu-latest)` (Production foundation checks)
  - `Rust, frontend and isolated E2E (windows-latest)` (Production foundation checks)
  - `Rust dependency security audit` (Production foundation checks)
  - `Rust formatting checks` (Production foundation checks)
  - `Secret leak scan` (Security scan)
  - `CodeQL (JavaScript/TypeScript)` (Security scan)
- Disallow force pushes and branch deletion for `main`.
- Restrict bypass actors; do not allow admins to bypass required checks except emergency break-glass with documented incident.
- Enable GitHub secret scanning and push protection (repo/org setting).
- Enable Dependabot alerts and security updates (Dependabot config is in `.github/dependabot.yml`).

Verification (read-only): `node scripts/qa/verify-required-checks.mjs --repo <owner>/<repo> --branch main` (uses `gh api repos/<owner>/<repo>/branches/<branch>/protection`; exits 2 with "NOT VERIFIED" when gh auth/admin access is unavailable). Record evidence when applied.
