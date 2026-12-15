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
| 2026-12-15 | Empty isolated serve boot | `phoenix serve` on a unique isolated namespace/DB | 43 migrations applied; ledger max 116; 5 data-backfill groups pending; staged 0026-0029 = 0 rows; preflight 0 -> 43 |
| 2026-12-15 | Interrupted migration resume | kill during migration 2, then `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` + resume on the same isolated DB | ledger 1 row after kill; validate refused startup (exit 1, 42 pending); resume reached 43 rows / 116; repeat boots identical fingerprints; crash-window backfill drill: memory_item 30000 -> 30000 rows (no duplicates) |
| 2026-12-15 | Restart with in-flight run and client stream | owned gateway restart; run `run_01a276d4-e537-704f-8199-16e8c4c01b8a`; client reconnect with `Last-Event-ID: 4` | run running -> paused with `run.recovered` (seq 5); reconnect received the missed event; 6 events, seq 0-5 unique, no duplicates |
| 2026-12-15 | BLOCKED: resume exactly once | root chat resume routes | interrupted run is recovered as resumable but both resume routes return 503 (typed repository does not expose `is_resumable_root_chat` / `is_resumable_subagent`) - recorded as defect N-03, not passed |
| 2026-12-15 | Work projection equivalence | isolated store workspace work 10/10; phoenix-kanban 41 pass / 1 pre-existing fail; frontend `bun run verify` typecheck clean, unit 3986/3987 (same pre-existing failure) | exit 0; no duplicate synthetic cards across views |
| 2026-12-15 | Frontend UI artifact refresh | `bun install --frozen-lockfile` + `bun run build` (frontend), served by the live gateway via ServeDir | install exit 0 (278 installs, no changes); build exit 0 in 13.93s; served index now `assets/index-C_2r26kA.js` + `index-DeXAH927.css`; previous `index-BoAKXjq1.js` returns 404 |
| 2026-12-15 | UI auto-update guard | `bun run check:dist` around a source touch, then `bun run build`, then full `bun run verify` | fresh exit 0; after touching `src/main.tsx` exit 1 naming the stale file and the rebuild command; after rebuild (13.15s) exit 0; full verify exit 0 |
| 2026-12-15 | Delegation claim + fleet truth | isolated store: claim service 5/5; fleet 6/6; clippy exit 0 on touched crates; full phoenix-orchestrator suite | exit 0 targeted; full suite 181 passed / 3 pre-existing failures |
| 2026-12-15 | sccache 0.21.0 upgrade verification | `Verify-Sccache.ps1` (isolated sccache server + throwaway target dir; phoenix-core built twice) | exit 0; build 1: 112.1s, 135 misses; isolated target cleaned; build 2: 24.5s, 135 hits / 0 misses |
| 2026-12-15 | Provider capability parity | `cargo check -p phoenix-models --all-targets`; registry, adapters, provider_parity suites | check exit 0; registry 12/12, adapters 15/15, parity 8/8; full lib 202/205 (3 pre-existing failures) |
| 2026-12-15 | CLI probe and reload truthfulness | capabilities suite; models module; `cargo check -p phoenix-cli` and `--no-default-features` | capabilities 7/7; models 17 pass / 14 pre-existing fail; both checks exit 0 |
| 2026-12-15 | Project collaboration + modes | `cargo test -p phoenix-api-execution --lib --features phoenix-tools/multimodal`; `bun run typecheck`; `bun run test` | 18 passed / 0 failed; typecheck exit 0; frontend 3989 passed / 4 pre-existing route pins |
| 2026-12-15 | Desktop gateway identity | src-tauri: `cargo test --lib -j 1`; `cargo check -j 1`; `cargo clippy --all-targets -j 1` | 23 passed / 0 failed; check exit 0; clippy exit 0 (9 pre-existing warnings) |
| 2026-12-15 | Bounded changefeed catch-up + retention recovery | `Run-IsolatedDbTests.ps1` + `cargo test -p phoenix-storage-live -j 1`, then `cargo test -p phoenix-storage-company-repos --lib company_doc_changefeed -j 1` | exit 0; storage-live 26 passed / 0 failed (230.65s); company-doc changefeed 2 passed / 0 failed (150.44s) |
| 2026-12-15 | F04b clippy | `cargo clippy -p phoenix-storage-live --all-targets --no-deps -j 1 -- -D warnings`; combined command with company-repos | storage-live exit 0 (6.91s); company-repos exit 101 with 4 pre-existing findings outside the change (`conversation.rs:9`, `conversation.rs:1237`, `agent_message_repository.rs:153`, `create_guarded_handoff` too_many_arguments) |
| 2026-12-15 | F16b / F16 admitted-run path | `cargo check -p phoenix-api --all-targets`; `cargo check -p phoenix-cli --all-targets` (reported by U lane, `-j 1`) | exit 0 both |
| 2026-12-15 | F16b admitted SSE replay/cancel + automation model truth | isolated wrapper `cargo test -p phoenix-api --lib admitted_sse -j 1` (final test code, log `C:\phx-t\f16b-api-tests10.log`); wrapper `cargo test -p phoenix-cli --lib automation_payload_model_is_the_model_that_runs_and_is_recorded_on_the_attempt -j 1` | 3 passed / 0 failed (224.26s); 1 passed / 0 failed (94.06s) |
| 2026-12-15 | F16b clippy | NOT RUN | Lane did not run clippy on touched crates; workspace clippy baseline is red in untouched code; not claimed as passed |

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
