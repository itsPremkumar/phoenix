# Phoenix performance baseline

This file contains narrowly scoped measurements. Each result applies only to its recorded
workload. Full Phoenix startup and real tray-to-window timing remain unmeasured until recorded
below.

## Method (from the plan, section 11 R05)

For every measurement record: units, sample count, percentiles where meaningful, concurrency,
duration, dataset size, hardware, model/provider, workload and whether an external dependency was
involved. Define the threshold and workload for a release profile BEFORE running the benchmark.
Establish an isolated reference and a staged provider baseline separately. Keep raw fixture timing
local and associate regression points with redacted trace IDs.

## Measures to capture

| Measure | Capture points | Threshold |
|---|---|---|
| Time to first streamed text | client submit/admission -> first visible token | TBD (define before measuring) |
| Terminal turn latency | admission -> terminal event | TBD |
| Collaboration propagation | committed version/event ID -> each observer's applied version | TBD |
| Scheduling latency and backlog | intended fire time -> admission -> claim -> outcome | TBD |
| Worker fan-out, load, budgets | per-run/per-workspace children, queued steps, provider attempts, spend | TBD |
| Recovery and durability | fault time -> first readiness -> first recovered operation; before/after digests | TBD |
| Cold/warm startup, idle/peak memory, CPU | process metrics | TBD |
| Model calls and tokens per successful task | usage records | TBD |

## Recorded results

### Tray startup readiness detection (loopback fixture)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-19 | `powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File .\powershell\tests\Measure-TrayReadiness.ps1 -Samples 3`; Windows PowerShell; source revision `58c2a7ce46c8059e9de58276d19294cd42b729c0`; one local fixture, no Phoenix process or database | The current `Test-PhoenixHealth` function receives HTTP 503, then the loopback fixture switches to 200. Probe calls follow the tray's 1,000 ms timer cadence. | Ready detection: 3 samples; median 11,402 ms, minimum 11,197 ms, maximum 12,446 ms. | Exit 0. This measures tray readiness polling only, not browser launch or rendering. It is the before result for the tray poll change. |
| 2026-12-19 | Same command and fixture; modified working tree based on `58c2a7ce46c8059e9de58276d19294cd42b729c0` | Same controlled 503-to-200 transition after unready polling moved to the existing 1,000 ms WinForms timer cadence | Ready detection: 3 samples; median 1,038 ms, minimum 1,036 ms, maximum 1,139 ms. Median fell by 10,364 ms (90.9%). Isolated open-function checks observed one direct URL launch and zero Phoenix CLI launches for a ready default URL; two consecutive requests coalesced to one launch; local-frontend, unready, and missing-URL cases retained the CLI fallback. | Exit 0. Readiness and open-function behavior only; real click-to-window and render latency remain unmeasured. |

### Storage dashboard query budget (functional integration check)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-19 | `powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test --locked -p phoenix-storage-surrealdb --test storage_facade session_usage_dashboard_batches_database_reads_and_preserves_totals -j 1"`; isolated SurrealDB test store; `C:\phx-t` | Several owner-scoped sessions, including one with no usage records | One dashboard call issued exactly 3 SELECT statements regardless of the number of sessions in the fixture; session titles, previews, token totals, cost totals, and unknown-cost state matched expectations | Passed; 1 test, 0 failed. This checks query count and behavior, not latency. |
| 2026-12-19 | `powershell -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test --locked -p phoenix-storage-surrealdb --test task_dispatch -j 1"`; isolated SurrealDB test store; `C:\phx-t` | Task-plan creation, approval replacement, and rollback/retry cases | Batched task/dependency writes and retry path exercised | Exit 0; 10 passed, 0 failed. |
| 2026-12-19 | `powershell -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test --locked -p phoenix-storage-surrealdb --test explain_plans -j 1"`; isolated SurrealDB test store; `C:\phx-t` | Session thread/message summary query plans | Both summary queries selected their intended composite indexes | Exit 0; 1 passed, 0 failed. |
| 2026-12-19 | `powershell -NoProfile -File powershell/tests/Run-IsolatedDbTests.ps1 -Command "cargo test --locked -p phoenix-storage-memory-records --lib -j 1"`; isolated SurrealDB test store; `C:\phx-t` | Memory-records unit and DB-backed library tests | Session search batching and read/scroll coverage passed; untouched recall ranking/scope assertions failed | Exit 101; 7 passed, 2 failed. Failures: `canonical_query_adapter_keeps_owner_scope_pool_and_all_scopes` and `canonical_order_signals_match_the_plugin_ranking`; neither test file was changed in this optimization. |

### Build artifact cleanup

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-19 | `powershell/build/clean-dev-artifacts.ps1 -CargoProfile fast -Apply -AcknowledgeSharedTarget -Confirm:$false` | Shared Cargo target `C:\phx-t`, fast profile | Removed 7,574 generated files / 4.32 GiB; free space changed from 46.44 GiB to 50.34 GiB. Debug held 109.02 GiB / 155,840 files and was guarded because Phoenix PID 19412 was running from that profile. | Exit code 0 for fast cleanup; debug cleanup not run. |

### Compiler and documentation gates

| Date | Command / profile | Scope | Result |
|---|---|---|---|
| 2026-12-19 | `cargo check --workspace --all-targets -j 1`; `C:\phx-t`; default features | Workspace, all targets | Exit 0 after 12m06s. Existing warnings were reported; this was not the warning-denying gate. |
| 2026-12-19 | `cargo check -p phoenix-cli --no-default-features -j 1`; `C:\phx-t` | CLI without default features | Exit 0 after 4m47s. |
| 2026-12-19 | `cargo clippy --workspace --all-targets -j 1 -- -D warnings`; `C:\phx-t` | Workspace, all targets, default features | Exit 101. Clippy reached `phoenix-storage-facade` and reported 11 `too_many_arguments` findings on existing public wrappers. No lint suppression was added. |
| 2026-12-19 | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps -j 1`; `C:\phx-t` | Workspace documentation | A completed attempt exited 101 on a private intra-doc link, which was changed to plain code text. The subsequent run reached `phoenix-projects` but its command session was interrupted and returned `-1`; full rustdoc completion is unverified. |
| 2026-12-19 | `cargo rustc --workspace --all-targets -j 1 -- -D warnings` | Workspace rustc warning-denying gate | Cargo rejected the unsupported `--workspace` flag (exit 1). No equivalent full-workspace `cargo rustc` invocation was run. |

These are integration query-count and disk snapshots, not latency or daily-growth
benchmarks. The warning-denying Clippy gate, completed strict rustdoc run, and
remaining feature matrix are still open.

### Synthetic config model validation (no datastore connection)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-19 | `cargo test -p phoenix-config --test model_validation_perf -j 1 -- --nocapture`; `C:\phx-t`; default features; unoptimized test profile; source baseline from `3737abc5e3ec044588c85ddbe83cea90e31c68d5` | Pure `Config::validate()` call on 9,049 models with one unique alias each; 15 samples per run. Config carried an unused `ws://127.0.0.1:8000` value only to satisfy validation; no connection was opened. Host: AMD Ryzen 7 5800H, Windows 11 Home build 22631, 6,139,972 KiB visible memory. | Two baseline medians: 552,604 µs and 535,607 µs. Each run had one 5.1–5.3 s scheduling outlier; remaining samples ranged 532–603 ms. | Both commands exited 0; each selected 1 test, with 1 passed, 0 failed, 0 ignored. |
| 2026-12-19 | Same command, target, workload and host; optimized `phoenix-config/src/lib.rs` working-tree source | Same two 15-sample runs | Optimized medians: 541,842 µs and 569,828 µs. The first was 1.95% below its baseline; the adjacent run was 6.39% above its baseline. Each also had one multi-second outlier. | Both commands exited 0; each selected 1 test, with 1 passed, 0 failed, 0 ignored. These results do not establish a reliable speedup; the change is not counted as a performance win. |
