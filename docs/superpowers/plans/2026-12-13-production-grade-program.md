# Production-Grade Program Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Take Phoenix from "feature-rich but not production-ready" to a verified, self-hosted production release, with every release gate closed by reproducible evidence rather than claims.

**Architecture:** This is a program plan, not a code plan. Each workstream below is one subsystem that gets its own detailed TDD plan when it starts (the planning skill's sub-project rule). The program owns sequencing, exit criteria and evidence; the subsystem plans own file-level tasks. It supersedes the point-in-time `2026-12-06-production-readiness-program.md` while reusing its adopted workstream structure (A–J) and the `production-readiness-2026-12-06` audit.

**Tech Stack:** Rust 1.99.1 workspace (external SurrealDB 4.1.0 only), Axum API, React/Vite frontend, PowerShell QA scripts, Node documentation/facts checks, GitHub Actions.

**Spec:** [`docs/STATUS.md`](../../STATUS.md) (generated gate roll-up), [`docs/consolidation/audits/production-readiness-2026-12-06.md`](../../consolidation/audits/production-readiness-2026-12-06.md) (audit + recommended order), [`docs/architecture/ARCHITECTURE_INDEX.md`](../../architecture/ARCHITECTURE_INDEX.md), [`docs/FEATURE_MATRIX.md`](../../FEATURE_MATRIX.md), [`docs/ROADMAP.md`](../../ROADMAP.md).

## Definition of production-grade (the program's exit contract)

Phoenix is production-grade for a **self-hosted single-operator/team deployment** (not multi-tenant SaaS) when all of the following hold, each backed by a checked-in evidence artifact:

1. `docs/STATUS.md` reports `production_ready: true` and all seven release gates are closed with evidence.
2. Workspace gates pass: `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo nextest run --profile ci --workspace` on the isolated store with asserted test counts, doctests, `cargo doc` with `RUSTDOCFLAGS="-D warnings"`, `cargo check -p phoenix-cli --no-default-features`, frontend `verify`, Playwright E2E, Windows package build and Linux container build.
3. Every test file in the tree is a declared Cargo target that runs, or has been deleted through the delete gate. Zero orphan test files.
4. The strict lint matrix is opted into by every crate, or each exception is a reviewed, documented waiver.
5. One current unsafe/suppression baseline; the ratchet gate compares against it and cannot silently pass a stale-high baseline.
6. Security: checksum-verified installers, a tracked and reviewed vulnerability baseline, host-enforced API namespaces/ownership, and a clean `cargo audit`/`cargo deny check`.
7. Data safety: reference-based persistence parity, populated-schema upgrade and interruption recovery, and a live backup/restore drill all proven on the isolated store.
8. Operations: a packaged production artifact, documented install/upgrade/rollback, supervised service, monitoring and a 30-day soak with no open P0 incident.
9. The release workflow refuses to publish unless the gates above pass.
10. An independent reviewer (not the implementer) signs the final readiness review. Self-approval is not accepted.

## Global Constraints

- No feature or plugin surface is removed without a `docs/PLUGIN_MIGRATIONS.md` row and signed delete-gate evidence.
- No gate is weakened to reach the exit contract; additions only.
- SurrealDB remains external; no embedded engine in any configuration.
- No new `unsafe`, `#[allow]`/`#[expect]`, `unwrap()`/`expect()`/`panic!` in production paths.
- DB-backed tests use `powershell/tests/Run-IsolatedDbTests.ps1`; never the live store.
- Live operator config (`phoenix.toml`, `.env`, `llm.yaml`, `.endpoints.env`) is read-only; propose patches instead.
- Every claim carries the exact command, feature set, target and exit code.
- Effort ranges below are estimates, not commitments; no dates are promised.

## Review Focus

- **Populated old database upgraded to HEAD**: an operator with real data from months ago must keep it through migrations, or the upgrade must refuse safely.
- **Crash in the middle of a migration**: restart must resume or roll back, never leave a half-applied schema.
- **Restore over an active store**: the live database must never be overwritten; the staged switch must be the only path.
- **Unauthenticated API path**: an unknown `/api/*` route with no credential must return 401, and a known route must never bypass ownership.
- **Background worker hitting a gated tool**: the run must park for approval, not fail or execute unapproved.

---

## Program map

```mermaid
flowchart LR
  P0[0. Baseline] --> P1[1. Verification integrity]
  P1 --> P2[2. Data durability]
  P2 --> P3[3. Security and tenancy]
  P3 --> P4[4. Runtime and plugins]
  P4 --> P5[5. Interfaces and E2E]
  P5 --> P6[6. Packaging and release]
  P6 --> P7[7. Soak and independent review]
```

Rationale: verification integrity first (you cannot trust any later evidence otherwise), then data safety (the highest-consequence failures), then security/tenancy, then runtime/plugin readiness, then interface E2E, then packaging, then soak.

---

### Task 0: Baseline freeze and truth snapshot

**Files:**
- Modify: `docs/STATUS.md`, `qa/status.json` (generated)
- Create: `docs/superpowers/plans/evidence/2026-12-13-production-baseline.md`

**Interfaces:**
- Produces: the frozen commit, the exact list of failing gates, and the owner of each.

- [ ] **Step 1: Freeze feature work** and record `git rev-parse HEAD` plus any uncommitted work in the baseline document.
- [ ] **Step 2: Regenerate the status** with `node scripts/inventory/production-inventory.mjs`; commit the result.
- [ ] **Step 3: Run each workspace gate once** and record the exact command, exit code and first failure:
  `cargo check --workspace --all-targets -j 1`, `cargo clippy --workspace --all-targets -j 1 -- -D warnings`, isolated-store nextest, doctests, `RUSTDOCFLAGS="-D warnings" cargo doc`, `--no-default-features`, frontend `verify`.
- [ ] **Step 4: Assign each failure to a workstream below**; anything unassigned becomes a new workstream item.
- [ ] **Step 5: Commit**

```bash
git add docs/STATUS.md qa/status.json docs/superpowers/plans/evidence/2026-12-13-production-baseline.md
git commit -m "docs(status): freeze the production baseline"
```

---

### Task 1: Verification integrity

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-test-target-registration.md`
- Modify: `.github/workflows/production-verification.yml`, `release.yml`
- Modify: `Cargo.toml` (lint opt-in rollout, per crate), crate manifests
- Modify: `scripts/integrity/integrity-baseline.json` (re-record once)

**Interfaces:**
- Consumes: Task 0 baseline.
- Produces: `production_ready` evidence rows for the verification gates; a green, asserted test count.

- [ ] **Step 1: Write the test-registration subsystem plan.** For each of the ~185 undeclared test files (78 `tests/integration`, 107 `tests/crates`), decide register-or-delete with the delete gate. No file stays undeclared. Include the 43 archived `tests/test-named-files` and the 93 `tests/cfg` mirrors (delete or document as fixtures).
- [ ] **Step 2: Roll out `[lints] workspace = true`** crate by crate, smallest first, fixing findings at the cause. Any crate that cannot yet pass gets a dated waiver in a tracked file, never an inline allow.
- [ ] **Step 3: Harden CI**: add `RUSTDOCFLAGS="-D warnings"` to the doc step, add `cargo check -p phoenix-cli --no-default-features`, make full-workspace rustfmt blocking, and add a test gate to `release.yml`.
- [ ] **Step 4: Re-record the unsafe/suppression baseline** once from the current tree; delete the stale competing baselines or document which is authoritative.
- [ ] **Step 5: Exit gate**

```powershell
$env:CARGO_TARGET_DIR = "C:\phx-t"
cargo check --workspace --all-targets -j 1
cargo clippy --workspace --all-targets -j 1 -- -D warnings
powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci --workspace --locked -j 1"
```

- [ ] **Step 6: Commit** the plan, the wiring, the waivers and the baseline update.

---

### Task 2: Data durability and recovery

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-data-durability.md`
- Modify areas: `crates/platform/storage/**`, `crates/platform/durable/**`, migration tests

**Interfaces:**
- Produces evidence for the STATUS gates: reference-based persistence parity, populated schema upgrades and interruption recovery, live backup/restore.

- [ ] **Step 1: Write the subsystem plan** covering: persistence parity against a reference store; migration of a **populated** old database to HEAD; crash injection during migration (resume/rollback); backup → verify → restore staged switch; `EXPLAIN` regression for hot queries.
- [ ] **Step 2: Implement and run each scenario on the isolated store**, saving the command output as evidence under `docs/superpowers/plans/evidence/`.
- [ ] **Step 3: Resolve the known storage debt in scope**: the 140 `unavailable()` compat operations (implement or delete-gate each), the duplicated SurrealDB connection factories (see `docs/superpowers/plans/2026-12-13-surreal-connection-centralization.md`), and the default non-semantic embedder decision.
- [ ] **Step 4: Exit gate** `powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo nextest run --profile ci -p phoenix-storage-surrealdb -p phoenix-surreal-engine -p phoenix-durable-storage -j 1"` with asserted counts.
- [ ] **Step 5: Commit** each scenario separately.

---

### Task 3: Security and tenancy

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-security-tenancy.md`
- Modify areas: `crates/hosts/phoenix-api-kernel`, `crates/platform/security/**`, `install.sh`, `install.ps1`, `deny.toml`

**Interfaces:**
- Produces evidence for the STATUS gate: host-enforced API namespaces and ownership; plus installer and supply-chain evidence.

- [ ] **Step 1: Write the subsystem plan** covering: authn/authz matrix for every route family; namespace/ownership enforcement tests with hostile callers; secret handling; sandbox/approval posture; installer checksum verification; tracked vulnerability baseline; action pinning.
- [ ] **Step 2: Add negative tests first** (unauthenticated, wrong owner, wrong namespace, cookie without Origin, non-loopback without wss/credentials).
- [ ] **Step 3: Implement fixes and run** the API integration suites on the isolated store.
- [ ] **Step 4: Supply chain**: make `cargo audit`/`cargo deny check` clean with a tracked, reviewed ignore list; SHA-pin remaining actions; decide the `.safe-anything-baseline.json` location.
- [ ] **Step 5: Exit gate** the API suites plus `cargo deny check` and a checksum-verified installer dry run.
- [ ] **Step 6: Commit**.

---

### Task 4: Runtime and plugin readiness

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-runtime-plugin-readiness.md`
- Modify areas: `crates/hosts/phoenix-host-composition`, `crates/hosts/phoenix-cli`, `crates/plugins/**`

**Interfaces:**
- Produces evidence for the STATUS gate: runtime bindings and required-plugin readiness.

- [ ] **Step 1: Write the subsystem plan** covering: every required plugin bound and reachable at startup; the 12 unresolved registration waivers resolved before expiry; the 20 exported-but-unconstructed plugin types mounted or delete-gated; `phoenix-python` removed or implemented; `phoenix-workflow` kept with the documented reason or delete-gated; superagent delegation handles wired; background-worker approval parking.
- [ ] **Step 2: Add a startup readiness test** that boots the full composition against the isolated store and asserts each required service key and route exists.
- [ ] **Step 3: Implement and run** `cargo test -p phoenix-host-composition -j 1` plus the reachability gate.
- [ ] **Step 4: Commit** per plugin family.

---

### Task 5: Interfaces and end-to-end

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-interface-e2e.md`
- Modify areas: `crates/hosts/phoenix-api/**`, `frontend/**`, `frontend/src-tauri/**`

**Interfaces:**
- Produces evidence for the STATUS gate: browser-to-database E2E; plus the API contract.

- [ ] **Step 1: Write the subsystem plan** covering: Playwright E2E across all 43 views (or explicit per-view waivers), browser → API → agent → SurrealDB proof, API contract snapshot (OpenAPI or a checked route manifest), Tauri production origin, error-shape consistency (`detail` vs `error`).
- [ ] **Step 2: Add the failing E2E tests first**, then fix or waive each with evidence.
- [ ] **Step 3: Exit gate** `cd frontend; bun run verify; bun run test:e2e` and the API integration suite.
- [ ] **Step 4: Commit**.

---

### Task 6: Packaging, operations and release

**Files:**
- Create: `docs/superpowers/plans/2026-12-13-packaging-operations-release.md`
- Modify areas: `deploy/**`, `powershell/**`, `.github/workflows/release.yml`, `docs/implementation/PRODUCTION_PACKAGING.md`

**Interfaces:**
- Produces evidence for the STATUS gate: all intended/excluded package builds; live production deployment.

- [ ] **Step 1: Write the subsystem plan** covering: production artifact build, install/upgrade/rollback runbook, service supervision, log rotation/disk budgets, monitoring/alerting, release workflow gated on tests, version/tag process, signed artifacts and checksums.
- [ ] **Step 2: Run a clean-machine install → upgrade → rollback rehearsal**, recording each command and result.
- [ ] **Step 3: Exit gate** the Windows package build, the Linux container build, and the rehearsal transcript.
- [ ] **Step 4: Commit**.

---

### Task 7: Soak, incident burn-down and independent review

**Files:**
- Create: `docs/superpowers/plans/evidence/2026-12-13-soak-log.md`
- Create: `docs/superpowers/plans/2026-12-13-production-readiness-review.md`

**Interfaces:**
- Consumes: all previous exit gates.
- Produces: the final signed readiness review and `production_ready: true` status regeneration.

- [ ] **Step 1: Run a 30-day soak** (minimum; the architecture doc requires 30–90 days) with the service under normal use; record every P0/P1 incident with a root cause and fix.
- [ ] **Step 2: Close or explicitly waive every remaining gate** in `docs/STATUS.md`, with the evidence link per row.
- [ ] **Step 3: Regenerate the status** and confirm `production_ready: true`.
- [ ] **Step 4: Independent review** by a maintainer or agent who did not implement the change; address every finding.
- [ ] **Step 5: Tag the release** only after the review, with the release workflow running the full gate set.
- [ ] **Step 6: Commit** the review and the regenerated status.

---

## Recommended first move

Start with **Task 1 (verification integrity)** and, in parallel, **Task 2's subsystem plan** (data durability). Verification integrity is the prerequisite for trusting every later exit gate, and data durability carries the highest consequence if wrong. Each workstream should be executed as its own plan with its own commits; this program plan tracks their exit gates.

## Self-review

- Spec coverage: every one of the seven STATUS gates maps to Tasks 2–6; the audit's quality findings map to Tasks 1, 3 and 4; packaging and soak map to Tasks 6–7.
- Types/names: `docs/STATUS.md` fields (`production_ready`, `unverified_release_gates`) are used exactly as generated.
- Proportion: this plan stays at the workstream level on purpose; each subsystem plan will carry the file-level steps.
- Review focus items each have an owning task (upgrade/crash/restore → Task 2; auth → Task 3; background approval → Task 4).
