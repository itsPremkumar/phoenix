# Phoenix production-readiness gap audit

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-05. Scope: read-only code/config audit against production basics.
No code or config was edited, no cargo command was run, nothing was restarted,
and no secret values are printed (configuration is reported as booleans,
numbers, and `env:` reference *names* only). Backup-directory inspection was a
listing only (names/sizes/dates, never contents). Binary hashing and
`Get-ScheduledTask` queries are read-only. This report complements the live
bug-hunt subagent (code/config gaps, not log history) and
`docs/consolidation/DUPLICATION-REGISTER.md` sections A and I (register lines
34–49 and 226–231).

## Verdict summary

| # | Area | Verdict | One-line reason |
|---|---|---|---|
| 1 | Startup / supervision | **gap** | Progress-aware startup exists, but crash-loop handling never stops the supervisor, and the 72 h task limit (area 6) caps unattended life |
| 2 | Database safety | **gap** | External-only and drift handling are sound; there is no verified logical backup on disk and no working `--activate` restore for the current remote endpoint |
| 3 | Configuration safety | **gap** | Loopback binding is enforced in code, but auth is disabled with no `api_token`, and literal secrets are accepted by the resolver |
| 4 | Observability | **gap** | Supervisor log rotation works, but `server.log` only rotates at child start, no correlation id is issued, and there is no diagnostic-bundle command |
| 5 | Resource bounds | **gap** | Disk watermark + recovery pruning exist and are healthy today; production builds are pinned to `-j 1`, and the disk check fails open when unmeasurable |
| 6 | Deployment hygiene | **gap** | Both `phoenix.exe` copies hash identically, but the boot task stops the supervisor after PT72H with no restart, the watchdog task is disabled, and stale launchers/rollback binaries diverge |

Ready sub-parts (evidence in findings): health probing with backoff and
kill-switch engagement (`crates/hosts/phoenix-supervisor/src/supervisor.rs:487–551`),
shutdown grace plumbing (`supervisor.rs:426–449`, values in
`crates/kernel/phoenix-config/src/lib.rs:1066–1071`), fail-closed migration
drift (`crates/platform/storage/phoenix-surreal-engine/src/connection/mod.rs:654–660`),
loopback refusal (`crates/hosts/phoenix-cli/src/server/serve.rs:153–160`),
supervisor-log rotation (`crates/hosts/phoenix-supervisor/src/logs.rs:117–169`),
identical live binary hashes (measured, PR-15).

## Findings (ranked)

### P0

#### PR-01 — Boot task kills the supervisor after 72 hours; no restart path is armed

Evidence (measured): `Get-ScheduledTask com.phoenix.agent` →
`ExecutionTimeLimit = PT72H`, `RestartCount = 0`, `StartWhenAvailable = False`,
boot trigger with empty repetition interval, `DisallowStartIfOnBatteries = False`,
`StopIfGoingOnBatteries = False` (battery flags are correct). The companion
`com.phoenix.watchdog` task is `State = Disabled` with
`DisallowStartIfOnBatteries = True`, `StopIfGoingOnBatteries = True`,
`ExecutionTimeLimit = PT72H`, `RestartCount = 0`, despite a 1-minute trigger in
its definition. In code, registration renders bare `schtasks /Create` lines with
no execution-limit/restart settings at all:
`crates/hosts/phoenix-supervisor/src/service.rs:251–255` (ONSTART) and
`service.rs:334–345` (watchdog, `/SC MINUTE /MO 1`), so Task Scheduler defaults
(PT72H, no restart) apply. This directly breaks the stated goal in
`phoenix.toml:957–964` (“months-long unattended operation across reboots”).

Proposed fix location: `crates/hosts/phoenix-supervisor/src/service.rs`
(`render_task_scheduler_onstart`, `render_task_scheduler_watchdog_for`) —
register via `schtasks /XML` or `Register-ScheduledTask` with
`ExecutionTimeLimit = PT0S`, `RestartCount ≥ 3` + `RestartInterval`, 
`StartWhenAvailable = true`, battery flags false; then re-run install and enable
the watchdog task (`crates/hosts/phoenix-cli/src/server/service.rs:684–688`
already attempts watchdog registration on install).

Verification command (proposed, read-only):
`powershell -c "Get-ScheduledTask com.phoenix.agent,com.phoenix.watchdog | %% {$_.Settings | Select TaskName,ExecutionTimeLimit,RestartCount,StartWhenAvailable}"`
expecting `PT0S` / non-zero restart count / watchdog `Enabled`.

#### PR-02 — No verified logical backup exists; restore cannot activate on the current endpoint

Evidence (measured listing only): `%APPDATA%\phoenix\backups` top level contains
three raw filesystem copies (`repo-nested-Users-20261205-190353`,
`repo-phoenix.surrealdb-20261205-190353`, `surreal-data-20261205-150338`) and
one `phoenix-before-storage-20261121-193632.surql` (1,086,592 bytes,
2026-11-21). A recursive search for the CLI backup format
(`phoenix.surreal.dump` / `phoenix.surreal.manifest`,
`crates/platform/storage/phoenix-storage-backup/src/backup/mod.rs:88–89`)
returns **zero files** — the raw SurrealKV directory copies are not restorable
by the CLI, which requires a manifest (`mod.rs:489–521`
`verify_backup_for_target`). The restore path itself is well built
(manifest + SHA-256 + row-count attestation, `mod.rs:257–336`, `489–615`;
CLI glue `crates/hosts/phoenix-cli/src/workspace/backup.rs:28–136`), manual
backup is exposed (`crates/hosts/phoenix-cli/src/main.rs:827`), and
`db migrate` demands a pre-backup (`crates/hosts/phoenix-cli/src/workspace/db.rs:96–114`),
but no periodic/scheduled backup exists anywhere in `crates/` (only those two
call sites invoke `write_backup`). Worse, `--activate` refuses remote targets
(`workspace/backup.rs:97–102`; `mod.rs:813–821`), and the live config uses a
remote endpoint (`phoenix.toml:77` `ws://127.0.0.1:8000`), so the documented
activate-restore workflow is dead for this installation; restore would need a
new-database-name + config-switch runbook that is not written down.

Proposed fix location: scheduled backup in
`crates/hosts/phoenix-supervisor/src/recovery.rs` (new `BackupDatabase`
recovery action next to `CheckpointDatabase`, `recovery.rs:17,289–318`) or a
supervisor-scheduled job calling `write_backup` into
`%APPDATA%\phoenix\backups\logical\<timestamp>` with retention; document the
remote-restore runbook beside `workspace/backup.rs:90–136`.

Verification command (proposed): take one manual backup to a fresh directory,
then confirm format and attestation:
`phoenix backup %APPDATA%\phoenix\backups\logical\probe-20261205` followed by
`Get-ChildItem -Recurse -Filter phoenix.surreal.* %APPDATA%\phoenix\backups\logical\probe-20261205`
expecting exactly snapshot + manifest; then a restore drill into a *new*
database name (never the active one).

### P1

#### PR-03 — Authentication is off and no machine token is configured

Evidence: `phoenix.toml:41–49` — `[auth] enabled = false`,
`allow_registration = false`, `secure_cookies = true` (the secure-cookie flag
is inert while auth is disabled; consumers at
`crates/hosts/phoenix-api-kernel/src/auth.rs:77–112,193–194`). `server.api_token`
is absent (only the commented example at `phoenix.toml:29–31`), so no
single-operator credential exists either. Mitigating control: loopback-only
binding is enforced in `serve.rs:153–160` (any non-loopback resolved address is
refused) and `config/endpoints.json` pins host `127.0.0.1`. Any *local*
process/user principal can still drive the full unauthenticated API of a
SYSTEM-scope service.

Proposed fix location: `phoenix.toml` `[auth]` (line 42: `enabled = true`, then
`phoenix auth init`) or `[server]` `api_token = "env:PHOENIX_API_TOKEN"`
(reference name only). No code change required; `serve.rs:161–168` already
rejects an empty token.

Verification command (proposed): unauthenticated request to a protected API
route returns 401, and the authenticated owner request succeeds;
`phoenix doctor --json` identity section reports auth enabled.

#### PR-04 — Crash-loop detection does not stop the supervisor (infinite retry at backoff ceiling)

Evidence: `phoenix.toml:984–985` sets `max_restarts = 10`,
`restart_window_seconds = 300`, and its own comment (`phoenix.toml:981–983`)
promises “the supervisor stops and says so”. The code instead, on both the
unhealthy path (`supervisor.rs:487–501`) and the exited path
(`supervisor.rs:536–550`), detects the crash loop, engages the fleet kill
switch, waits `backoff.delay(attempt+6)` (ceiling `backoff_max_ms = 60000`,
`phoenix.toml:990`), and `continue`s the outer loop forever. The
`SupervisorOutcome::CrashLoop` variant and exit code 70 already exist
(`supervisor.rs:76–104`) but are unreachable from these branches.

Proposed fix location: `crates/hosts/phoenix-supervisor/src/supervisor.rs`,
`WatchEvent::Exited` (536–550) and `WatchEvent::Unhealthy` (487–501) crash-loop
branches — after `engage_kill_switch`, return
`SupervisorOutcome::CrashLoop { .. }` instead of `continue` (or make bounded
retries an explicit config value and update the `phoenix.toml` comment).

Verification command (proposed, not run in this audit):
`cargo test -p phoenix-supervisor crash_loop` with a new test asserting the
outcome is `CrashLoop` after `max_restarts` exits in-window.

#### PR-05 — Configured startup grace (30 s) is far below measured startup (33–220 s)

Evidence: `phoenix.toml:1001` `startup_grace_seconds = 30` overrides the code
default of 120 (`crates/kernel/phoenix-config/src/lib.rs:906–907`, validation
bound 0–3600 at `lib.rs:1060–1065`). Measured from the live server log
(startup-phase totals only): the “model config watcher setup” phase alone took
220,214 ms, 44,737 ms, 32,816 ms, 39,077 ms, 42,712 ms and 46,774 ms across six
sampled boots — every sample exceeds the 30 s grace. The supervisor compensates
with progress extension (`supervisor.rs:25` 60 s window, `:29` 600 s hard cap,
`:37–51`, `:574–586`) and suppresses health probes while startup is in progress
(`supervisor.rs:344–345`), so today this does not false-restart — but a boot
whose log goes quiet for >60 s after second 30 is declared unhealthy long
before a slow-but-healthy boot finishes.

Proposed fix location: `phoenix.toml:1001` (raise to ≥120, matching the code
default) and/or the slow phase itself,
`crates/hosts/phoenix-cli/src/server/serve.rs:201–216` (model-config
discover/watcher setup).

Verification command (proposed): after a service restart, compare the last
“Phoenix startup phase completed” `total_ms` values in
`C:\ProgramData\phoenix\logs\server.log` against `startup_grace_seconds`;
expect total < grace, or progress-extension explicitly engaged.

#### PR-06 — Health probe masks a dead readiness check behind `/api/live`

Evidence: `crates/hosts/phoenix-supervisor/src/health.rs:76–88` — if
`/api/ready` is `Unreachable` but `/api/live` answers healthy, the probe
returns the live result as `Healthy`. A server with a dead datastore but a
live socket therefore never accumulates unhealthy streaks
(`supervisor.rs:394–407` is the only restart trigger) and the datastore
recovery/attach path is never exercised by the supervisor.

Proposed fix location: `crates/hosts/phoenix-supervisor/src/health.rs`
`probe()` — fall back to `/api/live` only on a 404 from `/api/ready`
(already done at `:78–80`), otherwise report `Degraded`/`Unreachable`.

Verification command (proposed): `cargo test -p phoenix-supervisor health`
with a stub server that 500s `/api/ready` and 200s `/api/live`, expecting
non-`Healthy`.

### P2

#### PR-07 — Terminal-vs-transient classification covers only schema drift

Evidence: `supervisor.rs:53–57` defines terminal purely as
`EXIT_SCHEMA_INCOMPATIBLE`; `should_restart_for` (`supervisor.rs:561–570`)
restarts everything else under the live `restart_policy = "always"`
(`phoenix.toml:980`). The exit code is produced only by string-matching
“schema migration drift detected” in
`crates/hosts/phoenix-cli/src/main.rs:52–88`. Deterministic configuration
failures — non-loopback bind refusal (`serve.rs:155–160`), non-Surreal engine
(`serve.rs:169–171`), graph misconfiguration (`serve.rs:319–328`), empty
`api_token` (`serve.rs:161–168`) — are restarted until the crash-loop bound
instead of failing once, loudly.

Proposed fix location: `crates/hosts/phoenix-cli/src/main.rs` (`cli_main`
match arm at `:81–88`) — introduce a general terminal exit code for
configuration errors (extend `is_terminal_exit` in `supervisor.rs:55–57` to a
terminal set) rather than more string matching.

Verification command (proposed): with `bind = "0.0.0.0"` in a scratch config,
`phoenix serve` under the supervisor exits exactly once with no restart entry
in `journal.json`.

#### PR-08 — Kill-switch release without a health probe is dead code in the loop

Evidence: the no-probe release path (`supervisor.rs:374–393`) sits inside
`if let Some(probe)` (`supervisor.rs:346`), so `self.probe.is_none()` can never
be true there; when no probe is configured the whole health block is skipped
and `maybe_release_kill_switch` is never called from the loop (only the unit
test calls it directly, `supervisor.rs:1063–1066`, under the comment that this
path exists precisely so a fresh process can release an inherited switch).

Proposed fix location: `crates/hosts/phoenix-supervisor/src/supervisor.rs:344–412`
— hoist the `probe.is_none()` TTL/release check outside the `if let Some(probe)`
block.

Verification command (proposed): `cargo test -p phoenix-supervisor` extended
with a loop-level (not direct-call) test with `probe = None` and an expired
engagement, expecting release.

#### PR-09 — Correlation ids are promised in error responses but never issued

Evidence: the storage-error envelope tells the client “internal error; see
server logs for the correlation id”
(`crates/hosts/phoenix-api-kernel/src/lib.rs:2169–2179`), and its own test
asserts the body is exactly `{"detail": …}` with no id field. A search for
`TraceLayer|SetRequestId|PropagateRequestId` across `crates/hosts` returns zero
matches — there is no request-id middleware, so ad-hoc per-route `request_id`
fields (e.g. `crates/hosts/phoenix-api/src/routes/parity/tail.rs:153,422`) are
the only correlation available, and they do not join up with the error envelope.

Proposed fix location: `crates/hosts/phoenix-api/src/lib.rs` router assembly —
add tower-http `SetRequestIdLayer` + `PropagateRequestIdLayer` (+ `TraceLayer`
with the id in the span), and include the id in the kernel error envelope at
`phoenix-api-kernel/src/lib.rs:2172`.

Verification command (proposed): `curl -si http://127.0.0.1:8181/api/<storage-error-route>`
response carries `x-request-id`, and the same id appears in `server.log`.

#### PR-10 — No diagnostic bundle command

Evidence: `phoenix doctor` exists but only prints a checks report
(`crates/hosts/phoenix-cli/src/cli.rs:1834–1837` — sole flag `--json`;
`crates/hosts/phoenix-cli/src/ops/doctor.rs:83–121` — 11 checks, no artifact
collection). Searches for `bundle` under
`crates/hosts/phoenix-cli/src` find only plugin/skill bundles. An operator
hunting a production fault must hand-collect doctor output, service
status/journal, and multiple log files across two service homes
(`C:\ProgramData\phoenix\logs`: `supervisor.log` 20,910,323 B, `server.log`
6,643,582 B; `%APPDATA%\phoenix\logs`: `supervisor.log` 10,201,975 B — measured).

Proposed fix location: new `support bundle` subcommand in
`crates/hosts/phoenix-cli/src/cli.rs` (next to `DoctorArgs`) with implementation
in `crates/hosts/phoenix-cli/src/ops/` beside `doctor.rs`, collecting
doctor JSON, service status/health, journal summary, redacted config
booleans/numbers, and bounded log tails into one directory/zip.

Verification command (proposed): `phoenix support bundle --out <dir>` produces
a self-contained directory whose contents pass `phoenix doctor --json`
redaction expectations (no secret values present).

#### PR-11 — `server.log` rotates only at child start; a long-running child is unbounded

Evidence: the child’s stdout/stderr come from `RotatingLog::open()`
(`supervisor.rs:254–278`), which rotates exactly once before spawn
(`crates/hosts/phoenix-supervisor/src/logs.rs:86–97`); the recovery pass
explicitly defers rotation of the active log (`recovery.rs:320–342`,
“rotation is deferred to the next start”). Caps are configured
(`phoenix.toml:1008–1009`: 67,108,864 bytes × 10 files) and the supervisor’s
own log does rotate in place via `RotatingWriter` (`logs.rs:117–169`,
`crates/hosts/phoenix-cli/src/server/service.rs:1502–1559`). Measured today
both files are under cap (`server.log` 6,643,582 B, `supervisor.log`
20,910,323 B in `C:\ProgramData\phoenix\logs`, no rotated generations present),
so this is a latent bound, not a current breach: one months-long child can grow
`server.log` without limit until it next restarts.

Proposed fix location: `crates/hosts/phoenix-supervisor/src/supervisor.rs:254–268`
— hand the child a `RotatingWriter`-backed handle (the `logs.rs:120–169`
pattern already used for `supervisor.log`) instead of a one-shot `File`.

Verification command (proposed): integration test or manual run writing more
than `log_max_bytes` through a supervised child, expecting `server.log.1` to
appear mid-run with writes continuing on the fresh `server.log`.

#### PR-12 — Secret resolver accepts literals; `env:`/`file:`-only is not enforced

Evidence: `classify_reference`/`resolve_reference` pass literals through
(`crates/platform/security/phoenix-security/src/secret.rs:47–84`), pinned by
test `literal_values_pass_through` (`secret.rs:281–285`); config
deserialization resolves any raw string the same way
(`crates/kernel/phoenix-config/src/lib.rs:37–45,52–67`); validation rejects
only an *empty* `api_token` (`lib.rs:2296–2301`). The live values are correctly
referenced (`phoenix.toml:79` SurrealDB password = `env:` reference,
`phoenix.toml:489` provider key = `env:` reference, names only), and
`require_env_keys` guards only the `[llm]` layer (`phoenix.toml:17–21`), but
nothing stops a future literal secret being committed to `phoenix.toml` —
which is also read by tooling and must never hold live operator config
(`AGENTS.md`).

Proposed fix location: `crates/platform/security/phoenix-security/src/secret.rs`
`Secret::resolve` (or the config serde helpers in
`crates/kernel/phoenix-config/src/lib.rs:35–50`) — reject `Literal` for
`server.api_token` and `database.surreal.password` (allow `env:`, `file:`,
`phoenix-auth:`), or add a failing `phoenix doctor` credentials check
(`doctor.rs` `check_credentials` at `:111`).

Verification command (proposed): `cargo test -p phoenix-config` case with
`api_token = "literal"` in TOML expecting a validation error; and a scan that
no live `phoenix.toml` secret field is a literal.

### P3

#### PR-13 — Canonical production build is pinned to `-j 1`; memory-adaptive jobs exist but are opt-in only

Evidence: `scripts/production-build.test.mjs:15` asserts the production command
is `cargo … --release --locked -p phoenix-cli --bin phoenix -j 1`;
`scripts/verify-production.mjs:236` forces `CARGO_BUILD_JOBS: "1"`. The
adaptive helper `scripts/build-fast.ps1:25–33` (1 job per ~2 GB RAM, capped at
8 and by cores) explicitly documents itself as opt-in while “existing scripts
keep their conservative `--offline -j 1` behavior” (`build-fast.ps1:1–2`). The
stale one-time `PhoenixReleaseBuild` task (last run 2026-11-19, result
3221225786) suggests this path is also how the current binary was built.
Safe but slow; on a low-RAM host `-j 1` is the right bound, on this host it is
pure latency.

Proposed fix location: `scripts/build-fast.ps1:25–33` formula wired into the
production packaging path (`scripts/package-production.mjs` / release workflow)
instead of the hard-coded `-j 1`.

Verification command (proposed): production build log line shows
`cargo … -j N` with `N = clamp(floor(RAM_GB/2), 1, min(cores, 8))` and the
build completes within the release time budget.

#### PR-14 — `tokio-console` is correctly wired but debug-only (not in the production binary)

Evidence: feature declared at `crates/hosts/phoenix-cli/Cargo.toml:22`,
`ConsoleLayer` spawned in `crates/hosts/phoenix-cli/src/main.rs:915–945`
(binding is console-subscriber’s default loopback listener), documented at
`docs/observability/level-matrix.md:116–134`. It is absent from `default`
features (`Cargo.toml:26`), so the installed binary almost certainly lacks it —
appropriate for production, but it means async-deadlock diagnosis requires a
rebuild, which the runbook should state. No code defect.

Proposed fix location (documentation only):
`docs/RUST_DEVELOPER_TOOLING.md:110–117` — state plainly that production
binaries are built without the feature and give the rebuild command.

Verification command (proposed): `cargo run -p phoenix-cli --features tokio-console -- service run`
then `tokio-console http://127.0.0.1:6669` connects (dev machine only).

#### PR-15 — Deployment hygiene: identical live binaries, divergent rollback copies, stale launchers, failing auxiliary tasks

Evidence (measured): SHA-256 of both live binaries is identical —
`4D4D13EA350BE068DF49AB1FC3286462E9FF643E13BCED13799CB8AF7FC21092`
(`C:\ProgramData\phoenix\bin\phoenix.exe` and
`%APPDATA%\phoenix\bin\phoenix.exe`, both 147,246,080 bytes, 2026-12-05
19:24:35), matching DUPLICATION-REGISTER DUP-37 (`DUPLICATION-REGISTER.md:189`).
However the rollback copies diverge: `phoenix.previous.exe` hashes to
`75B04D372B540C5961380FF0CD45B3AED54CB9ABBF0AFEC953AB8750BE8DC957` (ProgramData,
148,898,304 B) vs `C068BD140311FE2716477DD3CB7E37E558FA762CC569AAA938F1864C37148098`
(APPDATA, 148,727,296 B). `C:\ProgramData\phoenix\service` still holds five
stale `com-phoenix-agent-*.cmd` and five `com-phoenix-watchdog-*.cmd` launchers
(dated 2026-12-04) although pruning exists (`service.rs:754–787`
`prune_stale_launchers`, keep-list of active spec + watchdog spec) — it only
runs on install/remove paths. Auxiliary tasks: `com.phoenix.store` is `Ready`
with last result 3221225786 (0xC0000135) at 2026-12-05 20:33, and the one-time
`PhoenixReleaseBuild` task remains registered with the same failing result
from 2026-11-19.

Proposed fix location: installer/prune path in
`crates/hosts/phoenix-cli/src/server/service.rs:754–787` (run prune on
`service repair`/status-heal as well as install; unify the rollback copy so
both homes receive the same previous binary); delete the one-time
`PhoenixReleaseBuild` task on the host.

Verification command (proposed): `Get-ChildItem C:\ProgramData\phoenix\service\com-phoenix-*.cmd`
returns exactly the two active launchers; `Get-FileHash` on both
`phoenix.previous.exe` copies match; `schtasks /Query /TN PhoenixReleaseBuild`
reports not found.

#### PR-16 — External-only enforcement: manifests clean, dead `Local`/`Memory` code paths remain

Evidence: workspace dependency is `surrealdb = { version = "=4.0.1",
default-features = false, features = ["protocol-ws", "rustls"] }`
(`Cargo.toml:400–402`), and a search of every `crates/**/Cargo.toml` finds no
`kv-mem`, `kv-surrealkv`, or `embedded-db` feature (the `AGENTS.md` legacy
embedded feature no longer exists in-tree). The sidecar only engages when no
endpoint is configured (`crates/hosts/phoenix-cli/src/server/surreal_sidecar.rs:104–108`)
and spawns the external `surrealdb` executable. Remaining smell: config still
admits a filesystem path (`crates/platform/storage/phoenix-surreal-engine/src/config.rs:296–298`
→ `SurrealEndpoint::Local`, `:125–132`, `Default = Memory` at `:140–142`
documented as test-only), and the connector still describes an “embedded
SurrealKV engine” at `connection/mod.rs:1628–1644,1531–1545`. With the kv
features absent such a config fails at connect time — fail-closed in practice,
confusing in message, and at odds with the external-only rule’s intent.

Proposed fix location: `SurrealConfig::from_settings`
(`config.rs:271–331`) — reject the `path`-only branch for production builds
(sidecar path already converts it), keeping `Local`/`Memory` available only
under `cfg(test)`; update `connection/mod.rs:1621–1656` messages accordingly.

Verification command (proposed): `cargo test -p phoenix-surreal-engine config`
expecting `from_settings` with only `path` set to error naming the external
endpoint requirement.

#### PR-17 — Disk-space check fails open when free space cannot be measured

Evidence: recovery checks `min_free_disk_mb = 512` (`phoenix.toml:1005`,
wired at `supervisor.rs:175`) every `recovery_interval_seconds = 300`
(`phoenix.toml:1012–1013`), prunes oldest rotated logs when below watermark
(`recovery.rs:344–404`), and escalates failures (`supervisor.rs:776–789`).
But when measurement returns `None`, `check_disk_space` reports **ok**
(“the free disk space could not be measured”, `recovery.rs:399–402`).
Measured current headroom is healthy: drive C free = 111,925,215,232 bytes.

Proposed fix location: `crates/hosts/phoenix-supervisor/src/recovery.rs:372–404`
— return `RecoveryOutcome::failed` (degraded) when `disk_space` is `None`.

Verification command (proposed): `cargo test -p phoenix-supervisor recovery`
case with an unmeasurable watched path expecting a failed outcome.

#### PR-18 — Scheduler has no enable switch; workers spawn unconditionally

Evidence: `[scheduler]` (`phoenix.toml:344–354`) defines
`max_parallel_jobs = 2`, `tick_seconds = 30`, catch-up and inactivity bounds —
but no `enabled` field, and `serve.rs:1119–1189` spawns the scheduled-jobs and
cron workers unconditionally. (`[automations] enabled = true`,
`phoenix.toml:941–944`, is the only gated scheduler surface.) There is no
config-only way to stand these workers down without editing code.

Proposed fix location: `crates/kernel/phoenix-config/src/lib.rs` scheduler
config (add `enabled`, default true) consulted at
`crates/hosts/phoenix-cli/src/server/serve.rs:1119–1158` and `:1163–1189`.

Verification command (proposed): with `scheduler.enabled = false`, startup log
shows no “scheduled-jobs worker spawned” checkpoint and `/api/cron/jobs`
execution is inert.

## Area notes (ready sub-parts, for the record)

- **Startup/supervision details:** backoff 1 s → 60 s ×2.0 jitter 0.5
  (`phoenix.toml:989–992`); health probe 15 s interval / 5 s timeout / 3-failure
  threshold (`phoenix.toml:996–998`, probe routes `/api/ready` → `/api/health`
  → `/api/live` at `health.rs:76–88`); shutdown grace 30 s applied on both stop
  and unhealthy paths (`supervisor.rs:426–464`), validated 1–600 s
  (`phoenix-config/src/lib.rs:1066–1071`); crash-loop cooldown derived from
  config, not hard-coded (`supervisor.rs:873–879`, test at `:998–1006`).
- **Database:** endpoint URL rules reject inline credentials/query/fragment
  and require `wss` + credentials off-loopback (`config.rs:300–325`); drift is
  fail-closed for both base and staged migrations (`connection/mod.rs:649–660`,
  `:748–754`); validate-only migration mode is available
  (`connection/mod.rs:671–678`). DUPLICATION-REGISTER §E (lines 79–108) already
  tracks the staged-migration and split-brain-table programme referenced by
  PR-16’s context.
- **Observability:** log caps 64 MiB × 10 files (`phoenix.toml:1008–1009`)
  enforced for `supervisor.log` by `RotatingWriter` and at child start for
  `server.log`; startup phases are timed (`serve.rs:136–146` macro, emitted
  throughout `run()`), which made PR-05 measurable. DUPLICATION-REGISTER §I
  (lines 226–231) tracks the related repeated-warning items.
- **Resource bounds:** recovery interval 300 s, vacuum 3600 s
  (`phoenix.toml:1012–1013`); scheduler parallelism bounded at 2 and
  inactivity timeout 600 s (`phoenix.toml:346–354`).

## Method and limits of this audit

Read: `supervisor.rs`, `health.rs`, `logs.rs`, `recovery.rs` (supervisor
crate); `phoenix.toml` service/auth/database values (secret fields reported as
reference names only); `serve.rs`, `surreal_sidecar.rs`, `service.rs`,
`main.rs`, `cli.rs`, `doctor.rs` (CLI crate); `secret.rs` (security crate);
`config.rs` and `connection/mod.rs` (Surreal engine); `backup/mod.rs`
(backup crate); `Cargo.toml` workspace pins; build scripts. Measured:
`%APPDATA%\phoenix\backups` listing (names/sizes/dates only),
`C:\ProgramData\phoenix\logs` and `%APPDATA%\phoenix\logs` file sizes, SHA-256
of both `phoenix.exe` and both `phoenix.previous.exe` copies, scheduled-task
settings for `com.phoenix.agent` / `com.phoenix.watchdog` /
`com.phoenix.store` / `PhoenixReleaseBuild`, and drive-C free space. No cargo
commands were run, so every “verification command” above is a proposal for the
fixing change, per the audit brief. Findings PR-01, PR-02 and PR-15 depend on
live-host state and should be re-measured after any fix.

## Restore drill (verified 2026-12-10)

The file-level backup/restore fallback named in PR-02 and in
`PHOENIX_BOTTLENECKS.md` was proved end-to-end on the isolated SurrealDB test
store (SurrealDB 4.0.1, SurrealKV storage, never the production store or port
8000). `surreal export` remains unusable over the WebSocket transport with
SurrealKV on this build; this drill verifies the documented alternative: stop
the store, copy its data directory, start a server on the copy.

Repeatable script: `powershell/tests/Test-RestoreDrill.ps1`.

Exact command of the recorded run (defaults are 18000/18001/18002; this run
used 18100-18102 because another test store already held port 18000):

```
powershell.exe -NoProfile -ExecutionPolicy Bypass -File powershell\tests\Test-RestoreDrill.ps1 -Port 18100 -RestorePort 18101 -NegativePort 18102
```

The drill works in `%TEMP%\phoenix-restore-drill\<port>` and:

1. starts a test store it owns and writes `restore_probe` records, two of them
   carrying a unique generated marker;
2. stops exactly that store (never one found by name or port);
3. copies the stopped store's data directory to `backup`, then to `restored`,
   comparing every file's SHA-256 against its source;
4. starts a server on `restored` and queries the marker;
5. restarts the original `primary` directory and queries the marker again;
6. starts a fresh empty store, asserts `INFO FOR DB` has no tables, writes a
   decoy record with a different marker, and asserts the drill marker is absent
   (the decoy is needed because SurrealDB 4 errors when a query names a
   nonexistent table);
7. stops every store it started and deletes the drill directory in a finally
   block.

Recorded outcome (exit code 0; marker
`phoenix-restore-drill-56fe29d77e09440c9cd3f95d60988dc7`):

- backup copy: 5 files match byte-for-byte (SHA-256);
- restore copy: 5 files match byte-for-byte (SHA-256);
- restored store: marker found in 2 records;
- original store after restart: marker found in 2 records;
- fresh empty store: no tables; after the decoy write: marker absent
  (0 records).

Limits: this proves the stopped-store file-copy method for a local SurrealKV
data directory. It does not make `surreal export` work, does not replace the
CLI logical backup format (`phoenix backup`), and is not a production
procedure by itself: stopping the production store still requires an approved
operational plan. The drill refuses to run on port 8000 or the configured
production port.
