# Windows tray icon and automatic start

Phoenix now shows a notification-area icon while the agent runs, and it starts by itself
when you sign in. Both are operator-facing behaviour borrowed from Alpha and implemented
on Phoenix's own service supervisor.

## The two commands

```powershell
phoenix tray                 # show the icon (starts the agent if it is down)
phoenix tray --status        # registration, icon state, server health
phoenix tray --install       # start the tray automatically at sign-in
phoenix tray --uninstall     # remove that registration
phoenix tray --open          # open http://127.0.0.1:<port> in the browser
phoenix tray --quiet         # start without the banner (used by the startup entry)
```

`phoenix service ...` remains the way to control the agent itself: `install`, `start`,
`stop`, `restart`, `status`, `logs`, `health`.

## What the icon does

| Menu item | Behaviour |
|---|---|
| **Open Phoenix** (bold, default on double-click) | opens `http://127.0.0.1:<port>` |
| **Status: ...** | live health, refreshed every 10 s (`running (0.1.0)` / `stopped`) |
| **Start server** | starts the supervisor; disabled while the agent is healthy |
| **Stop server** | graceful stop through the supervisor's pid file |
| **Restart server** | stop, wait, start |
| **Run at login** (checkable) | writes/removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PhoenixTray` |
| **Open logs folder** | opens `.phoenix\logs` |
| **Quit tray** | removes the icon; the agent keeps running |

The icon itself is drawn at runtime (dark disc, orange flame when healthy, grey when not),
so it needs no asset file and reads correctly at 16 px in the overflow area.

## Automatic start: two entries, two jobs

| Entry | Mechanism | Starts |
|---|---|---|
| Agent | Task Scheduler task `com.phoenix.agent` (ONLOGON, current user, `LeastPrivilege`) | `phoenix service run` |
| Icon | `HKCU\...\Run\PhoenixTray` = `"<exe>" tray` | `phoenix tray --quiet` |

The tray also refuses to start twice: it holds the named mutex `Local\PhoenixTrayHost`, so
a second copy exits immediately.

The task is created with an explicit `WorkingDirectory` and `ExecutionTimeLimit=PT0S`.
Both matter: Task Scheduler otherwise runs an action in `C:\Windows\System32` (Phoenix
resolves `.phoenix` relative to the working directory, so it would not find its state) and
would terminate a long-lived action after three days.

## Failure modes this design handles

* **Stale supervisor lock.** A forced kill leaves
  `%APPDATA%\phoenix\service\supervisor.lock` naming a dead pid. The lock is now
  reclaimed when the recorded process is gone; before this change Phoenix could never
  start again until the file was deleted by hand.
* **Tray started twice.** Named mutex; the second instance exits 0.
* **A slow first response.** The health probe allows 10 s (the server's first answer after
  a cold start can take several seconds), so a healthy agent is never reported as down.
* **Agent down at login.** `phoenix tray` starts the supervisor before the icon appears,
  so the icon never shows a wrong state.

## Verification performed

```
phoenix tray --status
startup:  registered
icon:     running
server:   healthy (200)
ui:       http://127.0.0.1:8181
```

* `schtasks /Query /TN com.phoenix.agent` → `Status: Ready`, `Last Result: 267009`
  (0x41301 = "task is currently running") after `schtasks /Run`.
* `GET /api/health` → `{"status":"ok","version":"0.1.0"}` with the agent started by the
  task, i.e. without any shell of this session.
* Registry: `PhoenixTray = "C:\...\phoenix.exe" tray`.
* Tray host process alive, `tray.pid` matching it.

Not verified from here: that the icon is visually present in the notification area (that
needs a human looking at the screen), and the behaviour after a real sign-out/sign-in.

## Implementation map

| File | Role |
|---|---|
| `crates/hosts/phoenix-cli/src/tray.rs` | `phoenix tray`: autostart registration (`reg.exe`), stale-safe health probe, agent start, script deployment, detached host launch |
| `crates/hosts/phoenix-cli/assets/tray.ps1` | the notification-area host (WinForms `NotifyIcon`, menu, live health, icon drawing) |
| `crates/hosts/phoenix-cli/src/cli.rs` | `Tray(TrayArgs)` command surface |
| `crates/hosts/phoenix-cli/src/main.rs` | dispatch |
| `crates/hosts/phoenix-supervisor/src/state.rs` | stale-lock reclamation |
| `crates/hosts/phoenix-cli/src/service.rs` | service registration; pins the working directory for the Task Scheduler action |

## Why the host is PowerShell

The tray needs a Windows message loop and `Shell_NotifyIcon`. Phoenix's binary must stay a
console/server program that runs with no window station (services, CI, SSH), and a tray
crash must not take the agent down. The Rust side therefore owns everything that decides
behaviour (registration, health, agent lifecycle) and the host is a thin, embedded,
replaceable UI process - rewritten from the binary on every launch, so it can never drift.