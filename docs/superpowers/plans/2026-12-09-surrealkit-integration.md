# SurrealKit Integration Plan (Phoenix)

> **Point-in-time document (2026-12-09).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Goal:** Integrate SurrealKit where it adds real value without becoming a second schema authority: static analysis, declarative schema tests, type generation pilot, and operator documentation.

**Hard constraints (from AGENTS.md):**
- Phoenix's migration runner (checksums + `schema_version` ledger) is the only schema authority.
- `surrealkit sync`, `rollout`, `baseline` and `seed` are FORBIDDEN. No SurrealKit metadata tables may be created on a Phoenix database.
- External SurrealDB server only; never an embedded engine (`kv-mem`, `kv-surrealkv`, `mem://`).
- Pinned SurrealDB 4.0.1; pin the SurrealKit version explicitly, never `latest`.
- Gates fail closed: a missing tool, missing config, or a filter matching nothing is a failure.

## Slices

### S1 - `surrealkit check` CI gate (implementing now)
- `powershell/qa/gates/check-surrealkit.ps1`: runs `surrealkit check` over the schema; fails on missing tool/config/findings.
- Minimal `surrealkit.toml` with no sync/rollout/seed targets.
- Blocking step in `.github/workflows/hardcode-check.yml`, pinned SurrealKit version.
- Negative control in `tests/qa-gates/gate_self_test.ps1`.
- Acceptance: gate exits 0 on the current schema, 1 on an empty/invalid schema or a stubbed failing check.

### S2 - Declarative schema contract tests (`surrealkit test`)
- Add `database/tests/` TOML suites (SurrealKit `--folder`) covering: every table is defined, owner-scoped tables reject cross-owner rows, permission posture has no FULL/absent default, critical field types/asserts reject bad writes.
- Runs ONLY against the isolated test store (`powershell/tests/Run-IsolatedDbTests.ps1`), never the live store.
- Non-blocking first (report-only), promoted to blocking after two green weeks.
- Duplicates no Rust test: it asserts the schema contract at the DB boundary, not repository behavior.
- Acceptance: suite runs green on the current schema; a deliberately broken assertion (e.g. drop an owner grant in a scratch namespace) makes it fail.

### S3 - `surrealkit typegen` pilot (frontend types)
- Generate JSON/TS types from a live isolated schema and diff against the frontend's hand-written types.
- Read-only: generated output goes to a scratch file first; adopt only if the diff is empty or strictly additive and reviewable.
- Acceptance: a written diff report; adopt or reject with a measured reason. No frontend change without the diff review.

### S4 - Version pin, docs and operator runbook
- Pin SurrealKit version in `config/versions.json` (or a dedicated pin file) and document it beside the SurrealDB pin.
- `docs/` runbook: what SurrealKit is allowed to do here, how to run each slice, and what is explicitly forbidden.
- Acceptance: `check` and `test` commands documented; forbidden commands documented with the reason.

### S5 - CI and developer wiring
- One PowerShell entry point per slice, wired into the existing QA gate scripts rather than ad-hoc workflow steps.
- `surrealkit` installed from a pinned release; a missing binary fails with an actionable message.
- Acceptance: full gate run recorded with exact commands and exit codes.

## Execution order
S1 (running) -> S4 -> S2 -> S5 -> S3.

S2/S5 touch `surrealkit.toml` which S1 owns, so they run sequentially in the same worktree until S1 merges.
