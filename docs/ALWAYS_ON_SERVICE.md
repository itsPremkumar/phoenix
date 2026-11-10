# Always-on service

Phoenix is designed to be running before anyone asks it anything. This document
describes the layers that make that true, what each layer repairs, and the commands an
operator uses to inspect or change them.

## The layers

| Layer | What it is | What it repairs |
| --- | --- | --- |
| Server | `phoenix serve`, one process per installation | Nothing; it is the thing being kept alive |
| In-process workers | proactive engine, automation scheduler, durable scheduler, ticket and signal workers | Restarted by the server's supervised task loop |
| Supervisor | `phoenix service run` | Starts the server, restarts it with jittered backoff, probes health, runs recovery, rotates logs |
| Operating-system registration | systemd unit, launchd plist or Windows Task Scheduler logon task | Starts the supervisor at boot/logon; systemd and launchd restart it when it exits, Windows relies on the watchdog |
| Watchdog | `phoenix service ensure`, run every minute by Windows Task Scheduler | Starts a missing supervisor, replaces a hung one, restarts a registered-but-dead tray |
| Tray | `phoenix tray` | Shows status and controls; its login entry is registered separately |

The supervisor and the server are separate processes on purpose: a supervisor inside
the process it supervises cannot restart that process.

## Automatic startup

```powershell
phoenix service install --with-tray
```

This does four things:

1. copies the running program to `%APPDATA%\phoenix\bin\phoenix.exe` (or the platform
   equivalent), so the registration does not point at `target/debug`;
2. registers the supervisor to start at login (Windows `com.phoenix.agent`), at user
   login (systemd user unit) or at boot (systemd system unit / launchd);
3. on Windows, registers the `com.phoenix.watchdog` task, which runs
   `phoenix service ensure` every minute;
4. with `--with-tray`, registers the tray launcher under the current user's `Run` key.

Both Windows tasks run a generated launcher script
(`%APPDATA%\phoenix\service\com-phoenix-agent-<digest>.cmd`). The script sets
`PHOENIX_CONFIG`, enters the workspace and runs the installed program; the action the
task stores is that single path.

That shape is deliberate. Task Scheduler starts an action in a system directory with
no inherited environment, so without the launcher the service would resolve a second,
empty installation. Task Scheduler also parses the action string with its own rules
rather than a shell's, and the action it can be relied on to store and run is a single
path; the launcher carries the working directory and the environment instead. The
script is named after its contents, so an upgrade writes a new script instead of
replacing one that a running task is still reading.

`phoenix service install --print-only` renders exactly what would be registered,
including the watchdog task and its launcher, without changing the machine.

On systemd and launchd the service manager already restarts a supervisor that exits,
so no separate watchdog task is used. The one-shot `phoenix service ensure` command is
still available for manual use and for operators who run the supervisor by hand.

## Heartbeat and hung supervisors

The supervisor rewrites `service/supervisor.heartbeat` every five seconds from its
main loop. The timestamp is written as text so it can be asserted on without depending
on filesystem timestamp resolution.

A process can be alive and still be making no progress. The watchdog therefore treats
the heartbeat as the answer to "is the supervisor working", not the pid file:

- missing or unreadable heartbeat: **unknown**, no restart. A supervisor from an older
  build, or one that is starting, must not be killed on the strength of a missing file;
- heartbeat older than the configured threshold: **hung**. The watchdog writes the
  normal stop request, waits for the grace period, force-kills the supervisor if it
  still has not exited, and starts a new one. The pid file is kept so the new
  supervisor can find and stop an orphaned server.

The threshold is derived from the health settings:
`health_check_interval_seconds × (health_check_failure_threshold + 2) +
startup_grace_seconds`, clamped to 90–1800 seconds. With the shipped defaults that is
270 seconds. A deliberate restart wait refreshes the heartbeat, so backoff never looks
like a hang.

## Crash-loop cooldown

A supervisor that detects a crash loop stops restarting and leaves a marker in
`service/journal.json`. The watchdog stands down from supervisor restarts while that
marker is younger than the cooldown (the restart window, at least 10 minutes, at most
1 hour), so it does not hide the failure behind a restart every minute. It still
repairs the tray, because a dead icon only makes the failure harder to see. After the
cooldown one new supervisor is allowed. A healthy health probe clears the marker,
because the condition it described has been repaired.

## Process identity

A pid is not an identity. When a process exits, the operating system may hand the
number to something else, and a recorded pid that now names a different program is
not the process the file claims it is.

Phoenix therefore asks the operating system about a recorded pid before it trusts it,
and it distinguishes four answers:

| Answer | What it means | What Phoenix does |
| --- | --- | --- |
| gone | nothing is running under the number | the record is stale and may be replaced |
| another program | the number now belongs to something else | the record is stale; the other program is left alone |
| Phoenix | the number still names Phoenix | the record is acted on |
| unreadable | something is running, and it cannot be identified | treated as alive, and never signalled |

The last row is the one that matters most. A process Phoenix cannot identify may be
Phoenix's own, seen from a context that is not allowed to look at it, so it is never
killed and never counted as absent. Failing safe in that direction costs a
duplicated log line; failing the other way costs a stranger's process.

On Windows the answer comes from the kernel rather than from the process table: the
table enumeration can come back with a partial list, and a pid that is missing from
it is not a pid that has gone.

## Sanctioned stops

`phoenix service stop` writes `service/stop.request` and stops the operating-system
registration. The supervisor stops the server and deliberately leaves the marker in
place. The watchdog stands down and the tray does not start the agent while the marker
exists; a new supervisor clears it at startup. This is the difference between "the
service failed" and "the operator stopped it".

## Tray restart rules

The watchdog restarts the tray only when all of these are true:

- the tray login registration exists;
- `tray/tray.stop` is absent (the operator did not quit the icon);
- the recorded tray process is not alive.

A later logon, or an explicit `phoenix tray`, clears the quit marker. The watchdog never
does, so quitting the icon stays a decision rather than a race.

## What the watchdog pass does

`phoenix service ensure` is one short pass, not a loop: Task Scheduler owns the
repetition, so there is no long-lived watchdog process that could itself freeze. In
order, the pass:

1. stands down if a stop request is on file;
2. stands down from supervisor restarts while a crash-loop marker is younger than the
   cooldown, and otherwise tries exactly one new supervisor;
3. reads the pid file, and:
   - if the supervisor is alive but its heartbeat is stale, asks it to stop, waits for
     the grace period, kills it if it is still there, and starts a replacement;
   - if no supervisor is running, starts one — unless a live lock holder says one is
     on its way up, or an unmanaged server is answering that this pass cannot repair;
4. restarts the tray if it was registered, was not quit, and is not running;
5. writes what it did to the supervisor's log.

The pass writes to the same log the supervisor writes to, so the file is opened in a
mode that lets Phoenix's own processes share it.

## Operator commands

```text
phoenix service install [--system] [--no-start] [--print-only] [--with-tray]
phoenix service uninstall [--system] [--with-tray]
phoenix service start | stop | restart
phoenix service status [--json]
phoenix service health
phoenix service logs [--lines N]
phoenix service ensure
phoenix tray | tray --status | tray --install | tray --uninstall | tray --open
```

`phoenix service status` reports the state, supervisor and server pids, uptime, the
heartbeat age, whether the watchdog task is registered, health, the last exit and any
crash loop. It exits non-zero when the state needs attention.

## What this does not do

The service mode keeps Phoenix running and restarts Phoenix-owned components. It does
not edit the binary, configuration or security policy, does not disable approvals, and
does not retry a repeating failure forever: a crash loop is surfaced to the operator.
Database migration and recovery remain owned by `phoenix-storage-surrealdb` and the
server's startup reconciliation.
