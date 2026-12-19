# Phoenix tray UI opening performance plan

**Status:** scoped plan and implementation in progress
**Scope:** every supported way the Phoenix notification-area tray opens the Phoenix UI, plus tray and supervisor autostart required for that login flow
**Related lifecycle case:** F19 is related to desktop lifecycle and ownership; this plan does not change its gateway ownership behavior.

## Goal

Reduce the time between a tray open action and the UI opening. Preserve single-click, double-click, context-menu, command-line, manual startup, and login-startup behavior. Keep the tray responsive while Phoenix is starting. Do not change React/frontend code, server/database behavior, or which features are available.

Every claimed speedup must have a comparable before-and-after measurement. A source-level interval or a passing test can establish a bound or correctness property; it does not by itself establish real click-to-window latency.

## Implementation status (2026-12-19)

- [x] Record the loopback 503-to-200 baseline and after measurement: median readiness detection fell from 11,402 ms to 1,038 ms across three samples.
- [x] Retry unready health probes on the existing one-second tray timer and keep the ten-second interval after readiness.
- [x] Open the known ready URL directly for the common path, coalesce repeated click events, and retain the CLI fallback when the local frontend needs preparation, the server is unready, or the host has no URL.
- [x] Verify those PowerShell branches with the loopback harness and the frontend-selection helper with the focused Rust test.
- [x] Fix `service install --no-start` so Windows still registers its boot/logon task without launching Phoenix; add a regression test.
- [ ] Build the updated executable, install the missing system boot task, and verify its trigger and tray launcher.
- [ ] Measure real desktop click-to-browser and first-render latency; verify next-boot behavior at a controlled reboot/sign-in.

## Opening paths to preserve

| User or system action | Current route |
|---|---|
| Left-click the tray icon | PowerShell `MouseClick` handler calls `Open-PhoenixUi`. |
| Double-click the tray icon | PowerShell `MouseDoubleClick` handler also calls `Open-PhoenixUi`. |
| Choose **Open Phoenix** from the context menu | Menu click handler calls `Open-PhoenixUi`. |
| Run `phoenix tray --open` | Rust `tray::run` calls `open_ui`, prepares the configured frontend, and asks Windows to open the URL. |
| Run `phoenix tray` interactively | Rust starts the tray host with `-OpenUi`; the host opens the supplied URL after readiness. |
| Start Phoenix at login | The generated Run-key launcher calls `phoenix tray`, following the same interactive host path. |
| Quiet watchdog restart | Starts the tray host with `-Quiet`; it must not open an extra browser window. |
| Use the legacy `scripts/tray.ps1` entry point | It delegates to `powershell/runtime/tray.ps1`. |

The canonical script is embedded into the Rust executable with `include_str!`; release verification must check the script and the embedded copy are the same revision.

## Autostart diagnosis

The Windows state was inspected read-only on 2026-12-19:

| Check | Observed | Meaning |
|---|---|---|
| Per-user `HKCU\\...\\Run\\PhoenixTray` value | Present; launches `%APPDATA%\\phoenix\\tray\\phoenix-tray.ps1`. | The tray login entry is registered. |
| Generated launcher | Sets `PHOENIX_CONFIG` to the repository `phoenix.toml`, changes to that workspace, and runs `C:\\phx-t\\debug\\phoenix.exe tray`. | The current launcher is valid, but depends on a Cargo debug artifact that can be replaced or removed by build cleanup. |
| Windows StartupApproved override | None recorded for `PhoenixTray`. | No per-user startup-disable override was found. |
| Tray host process and heartbeat | PID 7920 identifies a PowerShell process running `tray.ps1`; heartbeat is current and no stop marker exists. | The tray host is alive now; this does not prove it launched at the previous sign-in. |
| Phoenix service config | `service.enabled = true`, `service.autostart = true`. | Service autostart is enabled in the read-only operator config. |
| Task Scheduler entry `com.phoenix.agent` | Missing. | No supervisor service task is registered for a future boot or logon. The currently running `service run` and `serve` processes are direct processes and will not survive reboot. |

**Confirmed registration gap:** the tray Run-key entry exists, while the Phoenix supervisor's scheduled autostart registration does not. `phoenix tray --install` registers the tray; `phoenix service install` registers the service task. A user Run-key launcher can start the tray after interactive logon. A Task Scheduler `ONSTART` task is required for the service to start before login and requires an elevated install.

**Confirmed installer defect:** before this fix, `service install --no-start` returned before calling the service manager. On Windows, that skipped the `schtasks /Create` operation that creates the ONSTART/ONLOGON registration. The Windows no-start path now creates the scheduled task without invoking its `/Run` action. The separately registered one-minute watchdog remains active and may recover a stopped service. If an earlier install used `--no-start`, this defect explains why the tray Run entry could exist while the supervisor task was missing; the exact prior install command is not recorded.

The operator config uses the default system scope, and this session is elevated. The repair path is Phoenix's existing installer with `--system --with-tray --no-start`: it registers the system `ONSTART` task without invoking that task's `/Run` action and refreshes the tray launcher to use the installed executable path. The one-minute watchdog remains registered. The tray itself stays in the per-user Run key for the interactive desktop. Verify the task trigger, action, executable and configuration path after installation. A real reboot/logon test remains required before claiming autostart is fully verified.

## Confirmed baseline facts

These are source facts, not measured click-to-window timings:

| Fact | Current behavior | Source |
|---|---|---|
| Tray refresh timer | Ticks every 1,000 ms. | `powershell/runtime/tray.ps1` |
| Readiness retry delay | After every completed health request, including an unready response, the next request is delayed 10 seconds. A newly ready server can therefore wait almost 10 seconds, plus a timer tick, before the tray notices. | `powershell/runtime/tray.ps1` |
| Click process path | Each call to `Open-PhoenixUi` starts another hidden `phoenix.exe tray --open` process. | `powershell/runtime/tray.ps1` |
| Rust open path | `tray::run` resolves the server port, while `open_ui` resolves the frontend URL and `ensure_frontend` may resolve the port again. | `crates/hosts/phoenix-cli/src/server/tray.rs` |
| Startup-open path | The tray host already opens its supplied URL once after `/api/ready` succeeds. | `powershell/runtime/tray.ps1` |
| Double-click path | Separate click and double-click handlers both call the same open function. Windows Forms documents click and double-click event ordering; verify the actual `NotifyIcon` sequence and make duplicate requests idempotent. | [Microsoft Windows Forms mouse event ordering](https://learn.microsoft.com/en-us/dotnet/desktop/winforms/input-mouse/events) |

The before measurement must capture real elapsed time using a safe isolated setup. Do not infer a real latency from the 10-second retry interval. Keep production endpoints and databases out of this test.

## Measurement plan

Record the following for each path: build revision, executable/profile, machine, trigger, backend readiness state, UI URL class (default local, configured local development URL, or configured external URL), sample count, elapsed milliseconds, and number of Phoenix child processes started.

1. **Ready-server open:** trigger each click/menu/CLI path while the isolated API and UI are ready. Measure trigger-to-browser launch and trigger-to-first-render where the UI harness can observe it.
2. **Starting-server open:** return 503 from the isolated readiness endpoint, then switch it to 200 at a known monotonic timestamp. Measure readiness-to-tray-detection and readiness-to-browser launch.
3. **Login startup:** measure tray host launch through the single requested UI open. Include a quiet watchdog restart as a negative control; it must open zero browser windows. Verify both the tray Run-key launcher and `com.phoenix.agent` service task.
4. **Duplicate-input check:** issue one single click, one double click, and one context-menu action. Count browser-open requests and `phoenix.exe tray --open` child launches.
5. Repeat comparable runs and report individual samples plus median and range. Use enough agent-approved samples to distinguish a real improvement from normal machine and browser variation. Keep static scheduling bounds labeled separately from elapsed-time measurements.

The shared Cargo target must be idle before compiling the Rust tray host. Use the repository Cargo slot, `CARGO_TARGET_DIR=C:\phx-t`, and `-j 1`. Use an isolated external SurrealDB service for any full tray/service run; never use the production store. Do not stop or reconfigure an already-running Phoenix service as part of this work.

## Implementation sequence

### 1. Establish the before result

- Capture current ready-server click, context-menu, `--open`, and startup-open timings with the isolated fixture.
- Capture the readiness-detection delay with a controlled 503-to-200 transition.
- Record the current process-launch count for a double click.
- If a full desktop timing cannot be run safely, record the limitation and keep the corresponding performance claim unverified.

### 2. Restore the service's login autostart registration

- Use Phoenix's existing service installer with `--with-tray --no-start` so it writes the service task and refreshes the tray Run-key launcher without restarting the active service.
- Prefer the per-user logon task for the tray session. Use the system `ONSTART` task only from an elevated session when boot-before-login operation is explicitly required.
- Verify `com.phoenix.agent` exists with the expected trigger, action, installed executable and configuration path. Verify the tray Run key still points to the generated launcher and the launcher targets the installed executable.
- Record registration exit status and installed-binary disk size. Do not report next-boot behavior as passed until a controlled restart/logon test has been completed.

### 3. Unify and coalesce open requests

- Route left-click, double-click, and context-menu actions through one request function that records the source and prevents duplicate opens from one gesture.
- Keep single-click opening behavior. A double click must produce one open request, not one request per event.
- Make repeated `--open` requests safe and preserve a later intentional click as a new open.
- Keep quiet watchdog restarts from opening the UI.

### 4. Avoid launching a second Phoenix process for the common ready case

- When the tray host already has a known, usable UI URL and the API is ready, open that URL directly from the tray host.
- Preserve the Rust `--open` fallback for cases that need its frontend preparation behavior, including a configured local development URL whose server needs to be started.
- Do not log URL credentials or other sensitive URL components.
- Verify that default, explicitly configured local, and external frontend URLs retain their current behavior.

### 5. Poll startup readiness promptly

- Use the existing one-second WinForms timer as the only retry cadence while Phoenix is starting or unready; return to the existing ten-second health interval after readiness.
- Keep HTTP off the WinForms message-loop thread and retain a finite request timeout.
- Ensure startup UI opening is requested once and happens once readiness succeeds.
- Test 503, timeout, connection refusal, recovery to 200, and a server that stays unavailable.

### 6. Remove duplicate configuration resolution from `phoenix tray --open`

- Pass the already resolved server port into frontend URL resolution and frontend preparation.
- Keep configuration resolution authoritative in Rust; do not duplicate port or endpoint settings in PowerShell.
- Retain the `ensure_frontend` behavior where it is required.

## Acceptance criteria

- All opening paths in the table still work.
- A single click opens once; a double click opens once; the context-menu action opens once.
- Login/manual startup opens once after readiness; quiet watchdog restart opens zero times.
- Startup readiness detection is bounded by the documented short poll interval plus one tray timer tick and request completion time.
- The common ready-server tray path avoids an unnecessary Phoenix CLI child process when no frontend preparation is required.
- Default, local development, and external UI URL behavior remains correct.
- Before-and-after elapsed times show an improvement beyond baseline variation for every performance claim. If the result is neutral or slower, do not call it a win.
- Relevant PowerShell parsing/contract checks and Rust tray tests pass; the packaged binary embeds the reviewed script.

## Changes deliberately outside this plan

- React/frontend rendering changes.
- Database, migration, model-provider, agent execution, and general server-startup changes.
- Changes to service ownership or F19 gateway adoption behavior.
- Removing or disabling any user-visible tray or Phoenix feature.

## Evidence record

| Revision | Path/profile | Workload | Before | After | Result |
|---|---|---|---:|---:|---|
| `58c2a7ce46c8059e9de58276d19294cd42b729c0` | Windows PowerShell; loopback fixture | 3 controlled 503-to-200 readiness transitions at 1,000 ms timer cadence | Median 11,402 ms; range 11,197–12,446 ms; command exit 0 | Pending | Before result recorded; real click-to-window pending |
