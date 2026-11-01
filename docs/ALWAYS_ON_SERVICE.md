# The always-on service

Phoenix is an agent. An agent that answers when it is asked is a program; an agent
that answers at three in the morning, the day after a provider had an outage, on a
machine that was rebooted while nobody was looking, is a service.

This document is the operator's guide to that service: what it is, how to turn it
on, what it does when things go wrong, and how to find out what it did.

---

## The shape of it

```
        the operating system
                 │
                 │  starts it at boot, restarts it if it fails
                 ▼
        ┌────────────────────┐
        │    the supervisor   │   phoenix service run
        │                    │
        │  starts it,        │   owns the process
        │  watches it,       │   restarts it with a growing delay
        │  probes it,        │   notices when it stops answering
        │  repairs it,       │   reconciles the state a crash leaves
        │  remembers it      │   writes a journal that survives a reboot
        └─────────┬──────────┘
                  │  starts it, stops it cleanly
                  ▼
        ┌────────────────────┐
        │  the Phoenix server │   phoenix serve
        │                    │
        │  the API, the agent│
        │  the tools, the    │
        │  automations       │
        └────────────────────┘
```

The supervisor is a **separate process** on purpose. A supervisor that lives inside
the thing it supervises cannot restart that thing: when the server dies, the
supervisor dies with it, and there is nothing left to bring it back.

The supervisor writes three things into the state directory:

| File | What it is |
| --- | --- |
| `service/supervisor.pid` | The process that is the supervisor. |
| `service/journal.json` | What happened, and when. It survives a reboot. |
| `service/supervisor.lock` | The lock that stops a second supervisor. |
| `service/stop.request` | The request that asks the supervisor to stop. |
| `logs/supervisor.log` | The supervisor's own log. |
| `logs/server.log` | The server's output, kept across restarts. |

The state directory is `%APPDATA%\phoenix` on Windows, `$XDG_STATE_HOME/phoenix` or
`~/.local/state/phoenix` elsewhere. `PHOENIX_HOME` overrides it.

---

## Turning it on

```bash
# Register the service so it starts by itself. This is the auto-start.
phoenix service install

# See what it is doing.
phoenix service status

# The logs.
phoenix service logs
```

`phoenix service install` writes the registration the operating system uses:

| Platform | What it writes | When it starts |
| --- | --- | --- |
| Linux (user) | `~/.config/systemd/user/phoenix.service` | at every login |
| Linux (system) | `/etc/systemd/system/phoenix.service` | at boot |
| macOS | `~/Library/LaunchAgents/com.phoenix.agent.plist` | at every login |
| Windows | a scheduled task, `com.phoenix.agent` | at every logon |
| Container | a `docker compose` service with `restart: unless-stopped` | with the container |

Use `--system` for a machine-wide registration. It needs an administrator to
install, and it is the only kind that comes back after a reboot nobody is around
for.

`phoenix service install --print-only` prints the registration instead of writing
it. Read it before it is installed: it names the program, the working directory
and the environment the service will run with.

### Where the service runs from

`install` copies the running program to `<state>/bin/phoenix` (`phoenix.exe` on
Windows) and registers that copy, not the build output it was started from. So
autostart keeps working across `cargo clean`, an in-place rebuild, and moving the
checkout; a rebuild no longer fails because the service holds the executable.

`install` again after building a new binary to replace it. A copy that is still
running cannot be replaced on Windows, so the new file is written beside it, the
registration is pointed at the new file, and the old one is removed when nothing
holds it any more. Run `cargo build --release` first for a deployment: a debug
build installs and runs the same way, but pays the debug runtime cost on every
request.

`PHOENIX_CONFIG` in the registration is absolute for the same reason: the service
starts from a working directory the operating system chooses, and a relative
configuration path would resolve the embedded datastore against that directory
instead of the one the operator ran `install` from.

To remove it:

```bash
phoenix service uninstall
```

---

## The database is not a separate service

There is nothing to start, mount or watch next to Phoenix. In the embedded mode the
datastore is a directory the server opens while it runs: `phoenix serve` opens it
before it binds the port, the supervisor restarts the server (and therefore reopens
the store) when it fails, and the store's exclusive lock is released when the
process exits. Autostarting the service is autostarting the database.

That is also the constraint: an embedded datastore has exactly one owner. Another
Phoenix command cannot open it while the server runs, and a second server on the
same path is refused with a message saying so. When more than one process must read
the same data — a CLI, a second deployment, a backup job — run a SurrealDB server and
configure `[database.surreal] endpoint` instead; see
[SURREALDB_LOCAL_SETUP.md](SURREALDB_LOCAL_SETUP.md).

The service checks the parts of this it can see: the recovery pass reports an
unopenable database in the journal, the health probe fails when `/api/ready` does,
and `phoenix doctor` opens the store itself (or reports that the running service
owner holds it) rather than assuming it is fine.

---

## What it does when things go wrong

### The server crashes

The supervisor notices within half a second, records the exit in the journal, and
starts the server again — after a delay that grows with every failure and is
jittered so two instances do not fail in lockstep.

The delay starts at `service.backoff_base_ms` (one second), multiplies by
`service.backoff_multiplier` (two) and is capped at `service.backoff_max_ms` (one
minute). Half of every delay is random, so the delay is never shorter than half
the ceiling and never longer than the whole of it.

### The server is alive but not answering

A server can be running and still be useless: the database is locked, a provider
is hanging, the event loop is stuck. The supervisor probes `GET /api/ready` every
`service.health_check_interval_seconds` (fifteen). When
`service.health_check_failure_threshold` probes (three) fail in a row, the server
is stopped and started again.

One failed probe is never enough. A probe that fails while the server is busy
would restart a healthy process.

### The server keeps failing

A supervisor that restarts a broken process forever hides the break from the
person who could fix it. So the restarts are bounded.

`service.max_restarts` (ten) is how many restarts are allowed inside
`service.restart_window_seconds` (five minutes). The failure that exceeds the
bound is a crash loop: the supervisor stops, writes what it saw into the journal,
and exits with code `70`. The operating system may start it again — the journal
remembers, so the loop is detected again immediately rather than starting over.

```
$ phoenix service status
state:     crash_looped
starts:    11
last exit: exit code 1 after 2s
crash loop: the server failed 11 times in 300s and was last seen failing with exit code 1;
            the supervisor stopped restarting it so the cause is visible
```

### The machine is out of disk

A database that cannot be written is a service that cannot answer. The supervisor
measures the free space on the disk the database lives on, and insists on
`service.min_free_disk_mb` (512). The measurement is reported in the recovery
pass and in `phoenix service status`.

### The supervisor itself is killed

A supervisor that is killed outright — a power cut, a `kill -9` — leaves the
server it started running. The next supervisor finds the pid file, sees a
supervisor that is no longer there and a server that is, and stops the orphan
before it takes the port. The check also confirms that the process is still
Phoenix and not something that has since been given the same process id.

### The machine is rebooted

The journal is written atomically and flushed to the disk, so the record of what
happened is still there after the reboot. That is what lets the supervisor notice
a crash loop that started before the reboot.

---

## The recovery pass

The supervisor repairs the state a failure leaves behind, on a timer
(`service.recovery_interval_seconds`, five minutes) and after every restart. Every
action is recorded, with what it did and whether it worked.

| Action | What it does |
| --- | --- |
| `reconcile_runs` | The runs that were in flight when the previous process stopped are marked as failed or cancelled. A run only progresses inside the process that created it. |
| `release_expired_leases` | The tasks whose worker lease expired are released, so they can be claimed again. A lease is a promise that a worker is still working; when the worker is gone the promise is void. |
| `prune_expired_memories` | The memory records whose retention window has passed are removed. |
| `checkpoint_database` | The write-ahead log is checkpointed, so it stops growing. |
| `rotate_logs` | The log files are rotated. |
| `check_disk_space` | The free space on the disk the database lives on is measured. |

---

## The configuration

```toml
[service]
enabled = true
autostart = true
scope = "user"              # or "system"
restart_policy = "always"   # or "on_failure", or "never"
max_restarts = 10
restart_window_seconds = 300
backoff_base_ms = 1000
backoff_max_ms = 60000
backoff_multiplier = 2.0
backoff_jitter = 0.5
health_check_interval_seconds = 15
health_check_timeout_seconds = 5
health_check_failure_threshold = 3
startup_grace_seconds = 30
shutdown_grace_seconds = 30
min_free_disk_mb = 512
log_dir = ""                # empty means the state directory's logs
log_max_bytes = 67108864
log_max_files = 10
recovery_interval_seconds = 300
vacuum_interval_seconds = 3600
```

Every bound is checked when the configuration is loaded. A service that would
restart a broken process a thousand times an hour is refused at load time, not
discovered at three in the morning.

---

## The HTTP surface

| Route | What it answers | Credential |
| --- | --- | --- |
| `GET /api/live` | The process is running. | none |
| `GET /api/ready` | The process can do its job. `503` when it cannot. | none |
| `GET /api/vitals` | The free disk, the memory, the processor load. | required |
| `GET /api/health` | The database answers. | required |

The liveness and readiness routes answer without a credential on purpose. The
thing that keeps the service alive — the supervisor, a load balancer, a container
runtime — frequently has no secret to give, and a probe that needs one is a probe
that stops working the day the secret is rotated. Neither route says anything
about the work Phoenix does.

`phoenix service health` runs the same probe from the terminal, and exits `0`
when the server is healthy and `1` when it is not. That is what the container
health check uses.

---

## The command surface

| Command | What it does |
| --- | --- |
| `phoenix service run` | Run the supervisor in the foreground. This is what the operating system runs. |
| `phoenix service install` | Register the service so it starts by itself. |
| `phoenix service uninstall` | Remove the registration. |
| `phoenix service start` | Start the service. |
| `phoenix service stop` | Stop the service, and the server it owns, cleanly. |
| `phoenix service restart` | Stop it and start it again. |
| `phoenix service status` | Report what the service is doing. `--json` for the machine-readable form. |
| `phoenix service logs` | Print the logs. `--lines N` for how many. |
| `phoenix service health` | Probe the server and report whether it is healthy. |

`phoenix doctor` reports the service too, so the state of the service is in the same
place as the state of everything else.

`scripts/smoke-service.ps1` starts the real supervisor against the real server, kills
the server, and checks that the supervisor brings it back and that the journal
records the failure. It is the end-to-end check for this subsystem.

`phoenix service stop` works by writing a request the supervisor reads, rather
than by sending a signal. A service manager on Windows has no way to send one,
and neither does an operator on a machine without `kill`. The supervisor looks
for the request on every tick, so it is honoured within a fraction of a second,
and the server is given its grace period to finish the work it has in flight.

---

## Running it in a container

The `Dockerfile` and `docker-compose.yml` in the repository root run the
supervisor as the entry point:

```bash
docker compose up -d
docker compose logs -f phoenix
```

The supervisor is the entry point rather than the server because the supervisor
is what makes the service *always on*. The container runtime's `restart:
unless-stopped` is the backstop for the case where the supervisor itself is
killed; everything else — the server crashing, the server hanging, the disk
filling up, the state left behind by a crash — is the supervisor's job.

The health check is `phoenix service health`, which asks the running server
whether it is ready.

---

## What this does not do

* **It does not make the agent's answers better.** It makes the service that
  answers available. The quality of a turn is the agent's business.
* **It does not hide a broken configuration.** A service that cannot read its
  configuration says so and stops. Restarting it forever would turn a clear
  error into a mystery.
* **It does not replace the backup.** `phoenix backup` still exists, and a
  database that is being written to continuously is still a database that should
  be copied.
* **It does not watch the provider.** A provider that is down is reported by the
  agent itself, in the run. The supervisor watches Phoenix, not the world.
