Historical snapshot as of 2026-11-25. Current status: docs/STATUS.md.
# Phoenix AI Agent — Production Readiness & Full Bug-Fix Plan

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Prepared:** 2026-11-25
**Status:** Proposed
**Scope:** find and fix all bugs; verify every feature, full CRUD, and end-to-end agent workflows.

---

## 1. Measured baseline

| Item | Value |
|---|---:|
| API host crates | 19 (`phoenix-api*`) |
| Registered API endpoints | ~818 (`.route("...")` across crates) |
| Largest route families | execution 116, parity-rest 113, cognitive 83, collaboration 81, company-workforce 80 |
| Frontend unit tests | 192 |
| Frontend E2E specs | 5 (`five-systems`, `runtime`, + setup) |
| Rust tests | present across crates (not yet run as a suite) |
| Existing guards | `scripts/check-endpoint-drift.ps1`, `check-parity-drift.ps1` |
| Live state | `phoenix serve` PID 7800, health 200, doctor 8 ok / 0 failed |
| Known warnings | ollama unreachable, auth disabled, service registered but not running |

---

## 2. Principles

1. **Every bug fix ships with a regression test** — no silent fixes.
2. **Measure before fixing** — snapshot behavior first, then diff.
3. **Test the running binary**, not just `cargo check` — compile success ≠ correct behavior.
4. **All CRUD on all resources**, including negative paths (400/404/409/422) and auth modes.
5. **No destructive changes** to user data; tests use an ephemeral/dedicated namespace (`:memory:` or `qa_*`).
6. **Commit only green** — full check + test suite before each commit.

---

## 3. Phase 0 — Baseline & inventory (no fixes)

- Generate an **endpoint manifest**: method + path + handler crate + auth requirement + expected status.
  - Use `scripts/check-endpoint-drift.ps1` style scanning, extended to dump a machine-readable `config/qa/endpoint-manifest.json`.
- Snapshot current live behavior: for every safe GET, record status and JSON shape into `config/qa/baseline/`.
- Run and archive: `cargo test --workspace --no-fail-fast`, frontend unit (192), E2E, both drift scripts.
- **Gate:** baseline archive committed; zero "unknown" endpoints.

## 4. Phase 1 — Static & structural audit

- Re-export integrity: every `pub use phoenix_*::...` resolves (reuse the static verifier scripts from the split work).
- Dependency graph: no cycles (`cargo metadata --format-version 1`).
- Hardcoded values/PII/credentials: run `check-endpoint-drift.ps1` (currently `ReportOnly`) and clean all findings.
- Clippy with `-D warnings` on touched crates; fix or justify each.
- Check for `todo!()`, `unimplemented!()`, `panic!()` in request paths.
- **Gate:** zero findings in static audits.

## 5. Phase 2 — Unit & integration tests

- `cargo test --workspace --no-fail-fast` — fix every failing test, not just the binary path.
- Run the 192 frontend unit tests; fix failures.
- Add focused Rust integration tests for the shared crates changed in the splits (memory, storage, api helpers).
- **Gate:** all Rust + frontend unit tests pass.

## 6. Phase 3 — Live API contract & CRUD matrix (core of "everything works")

Drive the running `phoenix serve` (port 8181) against an ephemeral SurrealDB namespace.

For **every resource family** (threads, runs, goals, tasks, projects, memory, models, agents, approvals, automations, workflows, integrations, parity surfaces, company/enterprise, governance, collaboration, execution):

| Operation | Test |
|---|---|
| CREATE | POST valid → 200/201, correct schema, ID returned |
| READ | GET by ID → 200, fields match create |
| LIST | GET collection → 200, created item present |
| UPDATE | PATCH/PUT → 200, field changed |
| DELETE | DELETE → 200/204, subsequent GET → 404 |
| INVALID | malformed JSON → 400/422; unknown ID → 404; duplicate → 409 |
| AUTH | with auth off (current) and with auth on (token required, wrong token → 401) |

- Auto-generate the matrix from `endpoint-manifest.json`; record status/body per case.
- Flag any endpoint that returns 500, hangs, or violates its documented contract.
- **Gate:** 818 endpoints × CRUD/negative cases executed; zero 500s; all CRUD round-trips pass.

## 7. Phase 4 — End-to-end agent workflows

Exercise real multi-step flows, not isolated endpoints:
1. Create thread → create run → stream/await model response (openrouter key present) → verify message persisted.
2. Tool use: shell/file/web/browse tool invocation → verify result + audit record.
3. Memory: write memory → recall → verify retrieval.
4. Goal engine: create goal → decompose → task spawned → complete → verify state.
5. Approvals/governance: action requiring approval → ledger recorded → approve/deny → verify outcome.
6. Automation: create job → scheduler tick → run executed.
7. Parity/compat surface: representative endpoints from every parity family.
8. Company/enterprise: company create → member → project → war room flow.
- **Gate:** each workflow completes with expected final state; no orphaned records.

## 8. Phase 5 — Failure & chaos tests

- SurrealDB killed mid-request → clean error, no panic, recovers on restart.
- Provider down (ollama unreachable is already a live case) → routes around it.
- Malformed/oversized payloads, invalid UTF-8, boundary limits.
- Concurrent create/delete races on the same resource.
- Restart persistence: create data → restart `phoenix serve` → data still present (use persistent namespace for this case).
- **Gate:** no panics, no data corruption, graceful degradation.

## 9. Phase 6 — Frontend E2E & production build

- Run the 5 Playwright specs (`five-systems`, `runtime`, etc.) against the live backend.
- `cargo build --release -p phoenix-cli --bin phoenix` — verify release binary starts and health passes.
- `scripts/package-production.test.mjs`, `production-build.test.mjs`, `production-inventory.test.mjs`, `verification-binary.test.mjs`.
- **Gate:** E2E green, release binary healthy.

## 10. Phase 7 — Fix loop & regression guard

- Triage each defect: severity, reproducible request, root cause, owning crate.
- Fix → add regression test (Rust unit/integration or QA script case) → re-run the exact failing phase → full CLI check → commit.
- Maintain `docs/QA_FINDINGS.md`: open/fixed defects with test IDs.
- Re-run the entire plan after each batch of fixes; diff against baseline.

## 11. Deliverables

- `config/qa/endpoint-manifest.json`, `config/qa/baseline/*`
- `scripts/qa-full-crud.ps1`, `scripts/qa-workflows.ps1`, `scripts/qa-chaos.ps1`
- `docs/QA_FINDINGS.md` (defect ledger)
- Green: full check, all tests, 818-endpoint CRUD matrix, E2E, release binary health

## 12. Execution note

This machine has ~1 GB free RAM and a cold cache costs hours; therefore:
- Use one persistent target dir with `-j 1` and `debuginfo=0`.
- Run QA scripts against the already-running binary (no rebuild per test).
- Only rebuild when source changes, once per batch.

**Start order:** Phase 0 → 1 → 2 → 3 → 4 → 5 → 6 → 7, fixing as discovered, committing green batches only.
