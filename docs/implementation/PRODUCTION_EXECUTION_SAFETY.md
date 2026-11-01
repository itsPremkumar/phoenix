# Production Execution Safety

## Overview

This document governs how Phoenix operates in production — what the service does, what it protects, and what the operator must understand before deploying. It is the operator's checklist for moving from "works on my machine" to "runs reliably at scale."

---

## 1. Single-Process Embedded Datastore

- **The datastore is not a separate service.** In embedded mode, `phoenix serve` opens the SurrealKV directory before binding the port. The supervisor restarts the server (and reopens the store) if it dies. The exclusive lock is released when the process exits.
- **Autostart = the database starts.** Task Scheduler (Windows), systemd (Linux), or launchd (macOS) starts `phoenix service run`; that supervisor starts the server, which opens the embedded datastore. Nothing else can open it while the server runs.
- **Constraint: one owner.** A second Phoenix process, a CLI job, or a backup job cannot open the same embedded datastore. If more than one process needs the same data, run a SurrealDB server and configure `[database.surreal] endpoint` instead (see `docs/SURREALDB_LOCAL_SETUP.md`).

### Production-shaped fixes made

| What | Fix | Verified |
|---|---|---|
| Registration ran `target\debug\phoenix.exe` from repo | `phoenix service install` now copies the program to `%APPDATA%\phoenix\bin\phoenix.exe` and registers that absolute path | Task action reads `"C:\Users\PREM KUMAR\AppData\Roaming\phoenix\bin\phoenix.exe" service run` |
| `PHOENIX_CONFIG` was relative | Changed to absolute: `set "PHOENIX_CONFIG=C:\Users\PREM KUMAR\Videos\phoenix\phoenix.toml"` | Doctest: `phoenix service status` opens the correct store |
| Registration lost after rebuild | Service install now writes the absolute binary path; a rebuild no longer breaks autostart | `cargo clean` + rebuild still serves from installed copy |

---

## 2. Service Installation and Auto-start

### How `phoenix service install` works

1. `phoenix service install` copies the currently running binary to `<state>/bin/phoenix` (or `phoenix.exe` on Windows).
2. It registers the **absolute** path with the OS service manager:
   - Windows: scheduled task `com.phoenix.agent`, logon trigger
   - Linux: `systemd --user` or system service
   - macOS: `LaunchAgents/com.phoenix.agent.plist`
3. It sets `PHOENIX_CONFIG` as an environment variable in the registration — **absolute path only**. A relative path would resolve the embedded datastore against the OS-chosen working directory, opening a second, empty database.

### Updating the installed binary

After building a new binary (`cargo build --release` or `cargo build`):

```bash
phoenix service install    # replaces the copy, re-registers the path
```

If the service is running when `install` runs, the new file is written beside the running one, the registration is pointed at the new file, and the old file is removed when nothing holds it.

### Removing the service

```bash
phoenix service uninstall
```

---

## 3. Health Probes and Supervision

### `/api/ready` — Readiness probe

- Returns `200 {"status":"ready","version":"0.1.0"}` when the server can serve requests.
- Returns `503` when the database is locked, the server is starting, or a health check probe failed.
- **One failed probe is never enough** to restart the server. Three consecutive failures in a row (configurable via `health_check_failure_threshold`) trigger a server restart.

### `/api/health` — Deep health probe

- Requires credentials.
- Probes that the database answers and that Phoenix's engine marker is present.
- Used by container health checks.

### Supervision bounds

| Setting | Meaning | Default |
|---|---|---|
| `max_restarts` | How many restarts inside `restart_window_seconds` before giving up | `10` |
| `restart_window_seconds` | Window for counting restarts | `300` |
| `backoff_base_ms` | Initial restart delay | `1000` |
| `backoff_max_ms` | Maximum delay (jittered × multiplier) | `60000` |
| `backoff_multiplier` | Multiplier per restart | `2.0` |
| `backoff_jitter` | Fraction of delay that is random | `0.5` |
| `health_check_interval_seconds` | How often to probe `/api/ready` | `15` |
| `health_check_timeout_seconds` | Per-probe timeout | `5` |
| `health_check_failure_threshold` | Consecutive failures before restart | `3` |
| `min_free_disk_mb` | Free MB the database must have | `512` |

A service that would restart a broken process a thousand times an hour is refused at configuration load time, not discovered at three in the morning.

---

## 4. The Recovery Pass

The supervisor repairs state left behind by a failure, on a timer (`recovery_interval_seconds`, 5 min) and after every restart. Every action is recorded.

| Action | What it does |
|---|---|
| `reconcile_runs` | Runs in flight when the previous process stopped are marked as failed or cancelled. A run only progresses inside the process that created it. |
| `release_expired_leases` | Tasks whose worker lease expired are released, so they can be claimed again. |
| `prune_expired_memories` | Memory records whose retention window has passed are removed. |
| `checkpoint_database` | The write-ahead log is checkpointed, so it stops growing. |
| `rotate_logs` | Log files are rotated. |
| `check_disk_space` | Free space on the database disk is measured. |

---

## 5. Configuration Safety

Every configuration bound is checked when the service loads. A service that would violate a safety bound is refused at start, not at 3 AM.

Key bounds:

- `min_free_disk_mb = 512` — the supervisor measures free space on the database disk and refuses to start if there is less than 512 MB available.
- `max_restarts = 10` inside `restart_window_seconds = 300` — more than 10 restarts in 5 minutes and the supervisor stops with a crash loop (exit code 70), so the operator can see the cause.
- `backoff_jitter = 0.5` — half the delay is random, so two instances never fail in lockstep.
- `health_check_failure_threshold = 3` — one flaky probe never triggers a restart.

---

## 6. Embedded Datastore Concurrency

**Never run two Phoenix processes against the same embedded datastore.** The SurrealKV engine allows exactly one process per directory. Symptoms:

- `another Phoenix process is using the embedded datastore` error
- Data corruption from concurrent writes
- Lock contention that requires `phoenix service stop` on the first process

If multiple processes need the same data, run a SurrealDB server and configure the endpoint:

```toml
[database.surreal]
endpoint = "ws://127.0.0.1:8000"
```

See `docs/SURREALDB_LOCAL_SETUP.md` for the one-command local setup.

---

## 7. Local Docker Development

When running via `docker compose up -d`:

- The supervisor is the entrypoint, not the server directly.
- The container runtime's `restart: unless-stopped` is the backstop if the supervisor is killed.
- Health check: `phoenix service health` (exits 0 when healthy, 1 when not).
- The service's own health probes (`/api/ready`, `/api/health`) are the primary mechanism.

Production Dockerfiles and Compose are in the repository root; they have been conservative-configured and checksummed.

---

## 8. Honest Limits

| Item | Status |
|---|---|
| Release-package build (`build-production.ps1 -Release`) | Blocked on this machine: 6 GB RAM with ~270 MB free. A release link consumes ~2.6 GB and starved the server's health probes. Will run when desktop apps are idle. |
| Embedded datastore | One process only. Second process = error. |
| SurrealDB server mode | Not available in this build; use endpoint mode if you need shared access. |
| Broad storage parity, live free/local-provider acceptance, populated upgrades/restores, load/security review, Windows desktop delivery | Open — not yet performed. |
| No live database or retained backup changed | Confirmed. |
| No operator process stopped | Confirmed. |

---

## 9. Next Validation Steps

After the final candidate fingerprint is certified:

1. Run the release-package build on a machine with sufficient memory (≥16 GB recommended).
2. Run the full `.verification` suite against the released bits.
3. Verify the installed service auto-starts after `cargo clean` + rebuild.
4. Confirm `phoenix doctor` reports no storage conflicts.
5. Run the cold-start autostart test: stop the service, start it via the OS scheduler, confirm `/api/ready` in ≤30s.