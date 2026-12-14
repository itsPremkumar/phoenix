# Phoenix live test results

Only commands that actually ran are listed. A declaration is not a result. Counts are exact.

## Executed and passing

| Date | Gate | Command | Result |
|---|---|---|---|
| 2026-12-13 | Frontend typecheck + unit | `bun run verify` (from `frontend`) | exit 0; typecheck clean; unit counts 3966 + 46 + 5 + 36, 0 failures |
| 2026-12-13 | Browser discovery | `bun run test:e2e --list` | exit 0; 22 tests in 3 files (runtime 11, five-systems 6, ui-surfaces 5). Discovery only - no browser executed |
| 2026-12-13 | Messages reply admission | `cargo test -p phoenix-messages` (isolated SurrealDB) | exit 0; 2 unit tests + 1 isolated-DB admission test passed |
| 2026-12-13 | Inventory | `node scripts/inventory/production-inventory.mjs --no-cargo` | exit 0; docs/STATUS.md + qa/status.json regenerated at `3268f55b` |
| 2026-12-13 | Endpoint manifest check | `node scripts/api/endpoint-manifest.mjs --check` | exit 1 before regeneration (stale); fresh generation 1592 endpoints at HEAD |
| 2026-12-14 | Storage-live delivery | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-storage-live` | exit 0; 20 passed / 0 failed |
| 2026-12-14 | Company-doc changefeed replay | isolated-store test | exit 0; 1 passed |
| 2026-12-14 | Clippy touched crates | `cargo clippy -p phoenix-storage-live --all-targets -- -D warnings`; `-p phoenix-surreal-engine --lib` | exit 0; clean |
| 2026-12-14 | Room isolation stream | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-api --test group_isolation_integration` | exit 0; 2 passed / 0 failed (cross-tenant + same-name no-cross-delivery with positive control) |
| 2026-12-14 | Messages admission/scoping | `Run-IsolatedDbTests.ps1` → `cargo test -p phoenix-messages` | exit 0; 3 unit, bot_reply_admission 1, owner_scoping 1 |
| 2026-12-14 | Workflow plan pinning | `Run-IsolatedDbTests.ps1` → workflow_plan_pinning_integration T1–T4; kernel workflow_executor; phoenix-api-execution | T1–T4 4 passed / 0 failed; executor 8 passed; execution 13 passed; `cargo check --all-targets` exit 0 |
| 2026-12-15 | Gateway binary | `cargo build --locked -p phoenix-cli --bin phoenix -j 1` (`C:\phx-t`) | exit 0 in 9m30s; `phoenix 0.1.0` (171,530,240 bytes) |
| 2026-12-15 | Schema migration on external store | gateway startup against `ws://127.0.0.1:8000` | preflight database_latest=101 binary_latest=116 pending=15; migrations 102–116 applied with per-migration finish logs; repositories opened ok |
| 2026-12-15 | Gateway health | existing supervised instance (`C:\ProgramData\phoenix\bin\phoenix.exe`, PID 3352) on 127.0.0.1:8181; own launch exited 10048 (port in use) after migrations | `GET /health` → 200 `{"status":"ok","version":"0.1.0","autopilot_suppressed":false}` |
| 2026-12-15 | Real agent turn (scripted-output prompt) | `phoenix exec --json "Reply with exactly PHOENIX-READY. Do not use tools."` | exit 0; streamed `PH` → `PHOENIX` → `PHOENIX-READY`; `turn.completed` usage input 12122 / output 48 (reasoning 39); thread `thr_01a27654-0418-7427-9b61-e2c82a93e967` |
| 2026-12-15 | Scheduler automation durability | isolated store: work-repos automation 6/6; automations service 35/35; full phoenix-scheduler 127/127; `cargo check` exit 0 | exit 0; 0 failed |
| 2026-12-15 | Company-work atomicity | isolated store: company-work capability 9/9; host unit 3/3; phoenix-kanban 38/39 | exit 0; 1 pre-existing failure in untouched policy_hooks.rs |

## Blocked / unrun (with the exact reason)

| Gate | Status | Reason |
|---|---|---|
| Full browser E2E (`bun run test:e2e`) | BLOCKED | Needs `phoenix-verification` binary (Cargo) + fresh Vite verification artifact + external SurrealDB fixture |
| Workspace Rust gates (check/rustc/clippy/doc) | BLOCKED | Cargo slot saturated by parallel lanes; cold `-j 1` builds |
| Isolated DB workspace tests | BLOCKED | Same Cargo slot; isolated store wrapper available |
| Live gateway smoke (chat/bot/board/workflow/proactive/evolution) | BLOCKED | No fresh `phoenix.exe` until the shared target dir finishes rebuilding |
| Real provider turns | BLOCKED | Gateway not running yet; provider key present in `.env` |
| Performance measurements | NOT RUN | Requires a running gateway and fixtures; see PHOENIX_PERFORMANCE_BASELINE.md |

Rule: a zero-test or skipped result is never a pass. Unavailable integrations are BLOCKED or UNRUN, never PASSED.
