# Production-Readiness Program (no feature deletion)

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Status: adopted · Created: 2026-12-06 · Owner: engineering

Goal: take Phoenix from "feature-rich but partially verified" to production-ready by
replacing bypasses and unverified work with proven, strictly checked code - without
deleting any feature. Every item below has a gate; nothing is marked done without a
command result.

## Definition of production-ready

1. The exact production binary builds and starts from the current source.
2. The full test suite passes with asserted counts; DB suites run on the isolated store.
3. Clippy is clean with `-D warnings`; the suppression/unsafe ratchet has not increased.
4. Every UI view renders live data; every probed endpoint answers; no unexplained log errors.
5. API authentication is enabled; a restore drill has been verified.
6. One install home, one frontend dist, one supervisor registration.

## Workstreams

### A. Verification integrity (P0, blocks everything)
- Cargo queue drains and reports each wip commit green; fix-forward failures.
- Every test filter must match at least one test (a no-op filter is a failure).
- DB tests through `powershell/tests/Run-IsolatedDbTests.ps1`, never the live store.
- Deploy the rebuilt binary; apply migrations 0102-0104.

### B. Compiler strictness (P0)
Per AGENTS.md strict rules (1720e9d4):
- Ratchet baseline 137 unsafe / 1,177 allow attributes; only decreases.
- Remove 911 trivial suppressions (unused variables/imports/dead code) by fixing the cause.
- Resolve 260 deliberate Clippy allows (too_many_arguments -> parameter structs,
  cast truncation -> checked conversion, unwrap_used -> error propagation).
- Triage 137 unsafe sites: FFI boundary (keep, SAFETY comment, safe wrapper, test) vs
  unnecessary (rewrite) vs bypass (fix root cause).
- Workspace `[workspace.lints]` table + per-crate opt-in only when the crate is clean;
  `#![forbid(unsafe_code)]` where no FFI is needed.
- `cargo geiger` thresholds only decrease.

### C. Correctness ladder (P0 -> P1)
Live matrix (docs/consolidation/LIVE-FEATURE-MATRIX.md, 4bec4f24):
- BUG-01 SSE terminal event - fixed in source (c689e3c2), verify.
- BUG-02 default model provider transport failure - open.
- BUG-03 companies RFC3339 timestamps - fixed (090af199), verify + deploy.
- BUG-04 API unresponsive under load - mitigations in source; monitor after deploy.
- BUG-05 empty model/provider surfaces - boot-bridge fix (20c820fb), verify.
- BUG-06 autopilot status 503 - open.
- BUG-07 memory-budget/embedder degradation - honest warning fix (effc9b2e), verify.
Backend shape mismatches from the view sweeps:
- intelligence/control-plane payload mismatch (view expects alpha.control-plane.v1).
- autonomy/status never sends supervisor/config.
- harness/runs 501 (no typed harness repository wired).
- admin/config 404 on the running build (route exists in source; deploy).
- phoenix-link messages/identity 503.

### C2. Reliability (P0)
- Watcher termination propagation (3343ae9e) and bounded live-open - verify.
- Bounded chat stream + terminal event (c689e3c2) - verify.
- Supervisor: orphaned kill-switch adoption (a DB engagement from a previous
  generation is never released - observed stuck 15 days; released manually 2026-12-06),
  probe timeout margin over server health timeout, failure-window streak instead of
  full reset.
- Serve-side health-signal timeout and collab stall watchdog.

### D. Data and database (P0 -> P2)
- Migration 0104 indexes applied; EXPLAIN audit document drives more indexes.
- Query-pattern fixes from c0227844: batch N+1 loops, add LIMIT/projections,
  query timeouts, transaction hygiene (2 post-COMMIT selects, 3 long loops).
- CRUD gaps from db1d9a9d: task delete, bot archive, war-room create/contribute/close,
  approval revoke, routine get/update, single skill read, usage record listing.
- Verified logical backup/restore drill (file-level copy while stopped; export over ws
  does not work on this build).
- Duplicate-index cleanup (documented, reviewed, not yet dropped).

### E. Runtime configuration (P1)
Master execution plan ebe75970: wiring G1-G11 (AppState handle, serve boot, admin router,
OnceLock generation keys, watcher feed, provider credential layer), then deploy and the
8-scenario matrix. Nothing runtime-configured is "live" until that wiring is verified.

### F. Build and release (P1)
- Dev/production separation (58528da3): finish PA-10 gating so a lean server profile
  compiles; desktop defaults preserved.
- Feature boundaries CS-01..04: leaf defaults removed (bcae3504); verify
  `--no-default-features`; documents/tree-sitter/peer gates.
- One install home; signed package; checksum-verified bootstrap.
- Root `.dockerignore` (2e4392e5) prevents secret leakage into Docker builds.
- Compile-time slimming: one crypto stack where upstream allows, duplicate majors,
  sccache/nextest/cranelift scripts (01f99e66, 145f4a25).

### G. Frontend (P1)
- Strictness: noUncheckedIndexedAccess etc. + ESLint bans (strict-compiler lane).
- All views verified; fixes: 9ac35298, 35e37bac, 43883f9a, 23d71cbf.
- One dist (DUP-33), bundle optimizations (e1c62587: -232 KiB eager JS, logo -1.8 MB).
- Settings surface for runtime config (914aad88) wired to the live admin API.

### H. Security and access (P0)
- Enable API authentication (`api_token`) before any non-loopback exposure;
  auth-off resolves every caller to local_operator.
- Per-bot approval modes/guardrails runtime settings (inert code exists; wire it).
- Secret handling already typed and redacted (708dd1c3, 38e44234).
- Review CORS, rate limits, command-execution paths.

### I. Performance (P2)
From 81859d41 and the audits: criterion benchmarks for the agent loop, prompt assembly,
SSE, storage; samply + tokio-console profiling; allocator A/B; only evidence-backed fixes.
Applied already: prompt template reuse, off-thread context/skills, SSE line ranges,
text-length (048a7609), pricing cache (c3f319b1), 0104 indexes.

### J. Operations (P0/P1)
- Agent/watchdog/store task settings hardened (PT0S, restart-on-failure, battery-safe).
- Store supervision default (51f7edcc) deployed; store log capture (launcher plan).
- Kill-switch orphan fix (supervisor) + release procedure documented.
- Log rotation and disk budgets verified.

## Waves (execution order)

| Wave | Content | Gate |
|---|---|---|
| 0 | Cargo queue green; deploy binary; migrations | full suite passes |
| 1 | Correctness ladder BUG-01..07 + shape mismatches | matrix rows flip to works |
| 2 | Reliability C2 + kill-switch fix | no restart loops for 24h under load |
| 3 | Compiler strictness B (ratchet lanes) | clippy -D warnings clean; counts down |
| 4 | Database D (indexes, query fixes, CRUD gaps) | EXPLAIN audit + CRUD matrix improved |
| 5 | Runtime config E wiring | 8-scenario matrix passes |
| 6 | Build/release F + frontend G strictness | lean profile check + installer test |
| 7 | Security H + performance I + operations J | auth on; restore verified; benchmarks recorded |

## Rules
No feature deletion; stable plugin IDs/routes/tools/models; adapters before deletion;
external SurrealDB only; append-only migrations; never edit phoenix.toml/.env/operator.toml;
never weaken tests; one cargo command at a time with CARGO_TARGET_DIR=C:\phx-t -j 1.

## Evidence
Every wave appends its command results to the living tracker
(docs/consolidation/BUG-HUNT-2026-12-06-UI.md) and the relevant audit doc. Unverified
work is labelled unverified.
