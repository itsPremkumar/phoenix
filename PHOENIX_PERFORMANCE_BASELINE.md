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

### Local OCR model install (OAR-OCR, no inference)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-20 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\ocr\Install-OcrModels.ps1`; Windows PowerShell; source revision `632af22d2784fe9c513ca5c10a48784e4267426c` plus the uncommitted install script | First install of the pinned PP-OCRv6 Tiny detector, PP-OCRv5 English mobile recognizer and English dictionary from GitHub release assets; every SHA-256 checked against the value recorded in the script | Downloaded 9,658,020 bytes into `%LOCALAPPDATA%\phoenix\models\ocr`: `det.onnx` 1,780,590 B, `rec.onnx` 7,876,014 B, `dict.txt` 1,416 B. No repository writes. | Exit 0; stdout was only the root path. |
| 2026-12-20 | Same command and install | Immediate re-run (cache check) | Printed `cached det.onnx`, `cached rec.onnx`, `cached dict.txt`; no download; file timestamps unchanged; stdout was only the root path. | Exit 0. |
| 2026-12-20 | Same command; `PHOENIX_OCR_MODELS_DIR` pointed at a temp copy with a corrupted `det.onnx` | Checksum-mismatch handling | Replaced `det.onnx` from the verified `.downloads` copy without network access; restored hash `193bab7a04fca699a6c82e6abb5b81bdb28177f0abd4062552b04908dafb19f8`. | Exit 0. |

These are install and integrity checks, not inference benchmarks. The performance
targets for the local OCR engine (model load < 1 s; < 300 ms per 1000×1000 px page
on 4 CPU threads) remain unmeasured here because they require the Rust engine and
the gated `real_ocr` integration test; they are to be recorded when that test runs
with these models.

### Browser engines (agent-browser + Obscura install and smoke)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-20 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-AgentBrowser.ps1`; Windows PowerShell; source revision `632af22d2784fe9c513ca5c10a48784e4267426c` plus the uncommitted install scripts | First install of the pinned agent-browser `0.45.1` Windows x64 asset from its GitHub release; SHA-256 and size checked against the values recorded in the script | Downloaded 25,354,752 bytes; installed `%LOCALAPPDATA%\phoenix\browser\agent-browser\agent-browser.exe`. `agent-browser --version` printed `agent-browser 0.45.1` (exit 0). | Exit 0; stdout was only the binary path. |
| 2026-12-20 | Same command and install | Immediate re-run (cache check) | Printed `cached agent-browser 0.45.1`; no download; stdout was only the binary path. | Exit 0. |
| 2026-12-20 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\browser\Install-Obscura.ps1`; same revision and scripts | First install of the pinned Obscura `0.2.9` Windows x64 render-enabled archive from its GitHub release; SHA-256 and size checked against the values recorded in the script | Downloaded 72,908,826 bytes and extracted 154,053,336 bytes: `obscura.exe` 80,203,776 B, `obscura-worker.exe` 73,622,528 B, `vcruntime140.dll` 176,488 B, `vcruntime140_1.dll` 50,544 B, plus the 64-byte install marker. `obscura --version` printed `obscura 0.2.9` (exit 0). | Exit 0; stdout was only the binary path. |
| 2026-12-20 | Same command and install | Immediate re-run (cache check) | Printed `cached obscura 0.2.9`; no download or extraction; stdout was only the binary path. | Exit 0. |
| 2026-12-20 | `obscura fetch --allow-private-network --dump text http://127.0.0.1:8765/index.html`; local Python HTTP fixture; `OBSCURA_ALLOW_PRIVATE_NETWORK` not set (flag used) | Standalone engine smoke: fetch a local two-page fixture | Output contained `Hello smoke` and `next`; page loaded from the local fixture. | Exit 0. |
| 2026-12-20 | `agent-browser --engine obscura --executable-path <obscura.exe> --session install-smoke3 --idle-timeout 60s open http://127.0.0.1:8765/index.html`, then `snapshot -i`, `click '@e2'`, `get url`, `close`; `NO_PROXY` cleared; `OBSCURA_ALLOW_PRIVATE_NETWORK=1` | Driver + engine e2e on the same local fixture: open, snapshot, click a link, assert the URL changed | Snapshot showed `heading "Hello smoke" [ref=e1]` and `link "next" [ref=e2]`; after the click `get url` printed `http://127.0.0.1:8765/next.html`; browser closed. All five commands exit 0. | Passed functionally. Latency and memory per engine were not instrumented and remain unmeasured. |

These are install, integrity and functional-smoke results only. The project-published
Obscura speed/memory comparisons against headless Chrome, and any Phoenix latency or
peak-RSS figure per engine, are not measured here. The `chrome_cdp` path was not re-run
in this slice. No inference or benchmark claim should be attached to this section.

### Computer use (`computer-use` CLI install and doctor)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-20 | `powershell -NoProfile -ExecutionPolicy Bypass -File .\powershell\computer\Install-ComputerUse.ps1`; Windows PowerShell; source revision `632af22d2784fe9c513ca5c10a48784e4267426c` plus the uncommitted install script | First install of the pinned `computer-use` `0.3.2` Windows x64 archive from its GitHub release; SHA-256 and size checked against the values recorded in the script (the digest is the release's `computer-use-windows-x64.zip.sha256` and `SHA256SUMS` value) | Downloaded 1,700,674 bytes; extracted `%LOCALAPPDATA%\phoenix\computer-use\0.3.2\computer-use.exe` (4,423,168 B, binary SHA-256 `6a9c92901e524f931563501ed946a45f683018c7c35af0b6aa7727672beedbaf`) plus the install marker. `computer-use --version` printed `computer-use 0.3.2` (exit 0). | Exit 0; stdout was only the binary path. |
| 2026-12-20 | Same command and install | Immediate re-run (cache check) | Printed `cached computer-use 0.3.2`; no download; binary timestamp unchanged; no temporary directory left behind. | Exit 0; stdout was only the binary path. |
| 2026-12-20 | `Install-ComputerUse.ps1` with `PHOENIX_COMPUTER_USE_INSTALL_ROOT` pointing at a scratch directory | Install-root override | Installed `0.3.2\computer-use.exe` under the override root; the scratch directory was removed afterwards. | Exit 0. |
| 2026-12-20 | `Install-ComputerUse.ps1` with `PROCESSOR_ARCHITECTURE=ARM64` in a child process | Non-Windows-x64 refusal | `computer-use 0.3.2 is pinned only for Windows x64; this host is Win32NT ARM64.` | Exit 1; no download, no writes. |
| 2026-12-20 | `computer-use doctor` | Permission and capability report on this Windows host | `ok: true`, `permissions_ok: true`, `accessibility: true`, `missing: []`, `uiaccess: false`, `integrity: null` (the token-integrity probe returned `0x8007007A`, which the tool documents as best-effort and not a required grant). Full JSON below. | Exit 0. |

Full `doctor` stdout (verbatim, 2026-12-20):

```json
{"accessibility":true,"atspi_bus":null,"bundle_id":null,"fix":[],"fixes":[],"identity":{"bundle_id":null,"bundled":false,"path":"\\\\?\\C:\\Users\\PREM KUMAR\\AppData\\Local\\phoenix\\computer-use\\0.3.2\\computer-use.exe","responsible":null,"signature":null,"team_id":null},"input_monitor":null,"input_monitoring":null,"integrity":null,"missing":[],"note":"TokenIntegrityLevel size: The data area passed to a system call is too small. (0x8007007A); P12b: window capture is windows-capture with an xcap crop fallback; doctor does not probe the screen; uiaccess and integrity are best-effort and are not required grants","ok":true,"permissions_ok":true,"portal":null,"post_events":null,"screen_capture":null,"screen_recording":null,"session":null,"text":"permissions_ok: yes\nmissing: none\naccessibility: yes\nscreen_recording: null\npost_events: null\ninput_monitoring: null\ninput_monitor: null\nbinary: \\\\?\\C:\\Users\\PREM KUMAR\\AppData\\Local\\phoenix\\computer-use\\0.3.2\\computer-use.exe\nbundle_id: null\nbundled: no\nsignature: null\nuiaccess: no\nTokenIntegrityLevel size: The data area passed to a system call is too small. (0x8007007A); P12b: window capture is windows-capture with an xcap crop fallback; doctor does not probe the screen; uiaccess and integrity are best-effort and are not required grants","uiaccess":false}
```

These are install, integrity and doctor results only. Per-action latency, peak
memory and a scripted desktop scenario (open an app, act, verify) are
**unmeasured** in this slice; no performance claim should be attached to this
section.

### Phoenix startup readiness (warm service restart)

| Date | Command / profile | Workload | Observed | Result |
|---|---|---|---|---|
| 2026-12-22 | `phoenix service restart`, then poll `/api/ready` until HTTP 200; release build from the `startup-perf` worktree (`a540789e` + uncommitted changes) deployed to `C:\ProgramData\phoenix\bin\phoenix.exe`; external SurrealDB store; gateway on 127.0.0.1:8181; host AMD Ryzen 7 5800H, Windows 11 Home build 22631 | Warm store with the migrated schema; 5 restarts of the gateway service; measured from restart to the first `/api/ready` 200, including the CLI's ~3.4 s config load | 9433, 7930, 7305, 5702, 7180 ms; median 7305 ms | Meets the <= 10 s design target. No provider or model call is involved; this is startup only. |
