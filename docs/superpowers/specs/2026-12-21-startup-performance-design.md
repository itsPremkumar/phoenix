# Phoenix startup performance - design

- Date: 2026-12-21
- Status: draft for approval
- Scope: datastore, backend and frontend startup on this Windows host

## Intent and why

The operator wants the fastest possible Phoenix startup. Startup currently
means waiting through a crash loop: the installed service runs, but the
external SurrealDB store is not running, so the server retries for ~57 s,
exits, and the supervisor backs off - minutes before the gateway is usable.
The same request also asks for the frontend and the database to be analysed
and optimized, and for the result to be tested, not just planned.

## Three clocks

| Clock | Definition |
|---|---|
| C1 cold recovery | Service down (or machine rebooted) to healthy gateway on `127.0.0.1:8181` |
| C2 warm restart | Gateway restart with the datastore already running to healthy |
| C3 UI load | Browser opens `127.0.0.1:8181` to usable first paint |

## Measured baseline (2026-12-21, live service logs)

Healthy run (datastore came up mid-run), from `C:\ProgramData\phoenix\logs\server.log`:

| Phase | Time |
|---|---|
| Process start to serving config loaded (before `serve` runs) | ~3.4 s |
| `serve` setup (bind listener, sidecar check, model-config prep) | ~2 ms |
| SurrealDB repositories + runtime-config boot | 42.2 s total, of which ~40 s was waiting for the datastore; ~2.9 s real work once it answered |
| Adapters wired, bundled skills, recovery queries, model router, graph engine, superagent, plugin declarations | ~0.4 s |
| Plugin tooling composed | ~1.0 s |
| Workers spawned and API router built | ~1.3 s |
| **Healthy total** | **~9 s (ex-datastore wait)** |

Failure path: 20 connect attempts = ~57.5 s, then exit code 1; the supervisor
backoff reaches 60 s (policy `always`, max 10 restarts / 300 s). The service
journal records 363 starts.

The ~3.4 s before `serve` is now confirmed: it is the model catalog load in
`Config::load` (`model_authority` -> `model_config::load`), which reads and
parses the 4.6 MB `models.toml` (176k lines), validates ~9k models and resolves
the catalog. A fresh `phoenix config models status` process measures ~3.6 s on
this machine; the snapshot is memoized only within one process.

Additional startup map findings (from the code trace):

- The supervisor process itself opens the full store (migrations included)
  before spawning `serve` when an external endpoint is configured - the store
  is opened twice per service start.
- Readiness is probed every `health_check_interval_seconds` (15 s), so the
  supervisor can report healthy up to 15 s after the server actually is.
- Plugin activation is serial per plugin; migration statements are serial
  WebSocket round trips; the API router is built in one synchronous call.
- The store task the code registers is `ONLOGON /RL LIMITED`, while the
  service itself is a boot-time SYSTEM task (`[service] scope = "system"`).

Environment facts that matter:

- The service runs as `NT AUTHORITY\SYSTEM` (`[service] scope = "system"`).
- The store task `com.phoenix.store` launcher points at
  `C:\phoenix\bin\surreal.exe` and data `C:\phoenix\phoenix.surrealdb`;
  `C:\phoenix` does not exist on this machine.
- The only existing store data is `%APPDATA%\phoenix\surreal-data` (191 MB,
  migrations current at 123), owned by the interactive user.
- The pinned SurrealDB 4.1.0 component exists only under the user profile:
  `C:\Users\PREM KUMAR\.surrealdb\components\db\4.1.0\surreal-db.exe`.
- The frontend serves `frontend/dist`: 3.95 MB of JS across 133 code-split
  chunks plus a 2.7 KB `index.html`. The entry chunk is 711 KB and
  `index.html` eagerly `modulepreload`s 23 more chunks (~1.7 MB parsed before
  first paint); transfer on loopback is fast, so parse/execute is the cost.

## Root causes

1. **Datastore is not supervised** (dominant). `StoreServer::from_config`
   resolves the SurrealDB program through `find_surreal_executable`, which
   looks under `%USERPROFILE%`; under SYSTEM that path does not exist, and
   `%APPDATA%` resolves to the SYSTEM profile, so no existing data directory
   is found either. `[service.store]` is unset, so both fallbacks fail and
   the store is left unsupervised (`store.rs` warning observed live).
2. **Slow, crashing recovery path.** The server burns ~57.5 s of retries on a
   dead datastore, exits 1, and the supervisor backs off up to 60 s.
3. **Startup work ~9 s**: ~3.4 s before `serve` (not yet attributed), ~2.9 s
   repository/runtime-config boot, ~2.3 s plugin tooling and router build.
4. **UI load unmeasured** - no baseline exists for C3.

## Goals

- G1: The datastore auto-starts after a reboot/logon; no manual step.
- G2: C1 recovers in <= 30 s when the store is dead; C2 <= 10 s when it is warm.
- G3: No startup phase above 1 s without a documented, measured reason.
- G4: C3 gets a recorded baseline and a measured improvement.
- G5: No behavior regression; no new lint suppressions or unsafe; all strict gates pass.

## Non-goals

- Agent turn latency or model inference speed.
- Replacing SurrealDB, or any embedded/in-memory datastore (forbidden by AGENTS.md).
- Rewriting the plugin host architecture or removing startup features.

## Anti-goals

- Hiding a broken datastore behind restart loops.
- Skipping migrations or checks to appear fast.
- Weakening or deleting tests, gates or assertions.

## Approaches considered

- **A - Recovery-first**: fix store supervision and retry/backoff. Low risk, biggest user-visible win.
- **B - Backend surgery**: instrument and optimize the startup work itself. Medium risk; needs a rebuild and isolated-store tests.
- **C - Full stack**: A + B + frontend first-paint and datastore tuning.

The operator chose **C, staged A -> B -> C**. Restarting the supervised service and
using the isolated test store are authorized; existing SurrealDB data is kept.

## Design

### Stage 0 - measurement harness (no product changes)

- New script `scripts/perf/startup-bench.ps1`: starts the isolated test store
  (existing `powershell/tests/TestStore.ps1` path, port 18000, data under
  `%TEMP%\phoenix-test-store`), launches a bench Phoenix instance on a spare
  port pointed at it via environment overrides, parses the existing startup
  phase log lines into JSON, reports per-phase median over N runs, and tears
  everything down. It never touches the live service or store.
- Frontend baseline: load `dist` through the bench gateway in the in-app
  browser (or existing Playwright harness) and record navigation timing,
  FCP/LCP, and the chunk waterfall.
- Record the baselines in the design's evidence section before changing code.

### Stage 1 - datastore recovery (DB)

1. Make the store resolvable under the service account by explicit
   configuration. Proposed `phoenix.toml` patch (operator applies; tooling
   must not edit it):

   ```toml
   [service.store]
   enabled = true
   program = 'C:\Users\PREM KUMAR\.surrealdb\components\db\4.1.0\surreal-db.exe'
   path = 'C:\Users\PREM KUMAR\AppData\Roaming\phoenix\surreal-data'
   bind = '127.0.0.1:8000'
   username = 'root'
   password = 'file:C:\Users\PREM KUMAR\AppData\Roaming\phoenix\store.pass'
   startup_seconds = 30
   check_interval_seconds = 2
   ```

   The file-based password reference avoids depending on the logon task's
   environment. Verify the scheduled task principal, ACLs on the data dir,
   and that `schtasks /Run /TN com.phoenix.store` brings the store up.
2. Recovery timing (code): shorten the server's connect-retry budget for a
   dead datastore and cap the supervisor backoff so a store outage becomes
   seconds, not minutes, without weakening the crash-loop breaker.
3. Ordering: the supervisor should ensure the store is healthy before it
   starts the server, and surface a distinct "waiting for datastore" state
   instead of restart-looping the server.

### Stage 2 - backend startup optimization

- Attribute the ~3.4 s before `serve`: add sub-phase timing (dotenv, tracing
  init, config load) to `main.rs`, measure, fix the top offender.
- Optimize repository/runtime-config boot (~2.9 s): inspect
  `SurrealEngine::open` connect, migration preflight, and repository
  construction for serial round trips; parallelize independent queries and
  remove redundant ones.
- Optimize plugin tooling (~1.0 s) and worker/router build (~1.3 s):
  profile, then parallelize independent composition or defer work that is
  not needed to answer requests.
- Each change keeps behavior, lands with a unit test, and is measured in the
  bench harness before/after.

### Stage 3 - frontend

- Baseline C3, then optimize the entry path: preload the entry chunk,
  defer non-critical widgets, verify compression and cache headers from the
  gateway, and trim eager imports.
- Verify with the existing frontend checks (`bun run verify`) and the
  Playwright e2e suite.

### Stage 4 - verification and evidence

- Strict gates per AGENTS.md with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`:
  `cargo check --workspace --all-targets --locked`, Clippy `-D warnings`,
  rustdoc `-D warnings`, the CLI no-default-features check, and the tests
  touched by each change. DB-backed tests run through
  `powershell/tests/Run-IsolatedDbTests.ps1` only.
- End-to-end: 5 service restarts, median C2 recorded; simulated store death
  for C1; a logon-task run to prove G1.
- Evidence is written to `PHOENIX_LIVE_TEST_RESULTS.md` and the handoff.

## Acceptance criteria

- G1 demonstrated by stopping the manual store and letting the task start it.
- C1 <= 30 s and C2 <= 10 s, medians over 5 runs, recorded.
- Each optimized phase shows before/after numbers in the bench output.
- C3 baseline and after numbers recorded.
- All strict gates exit 0.

## Risks

- Rebuilds are 13-30 min and serialized; each measurement round is costly.
- Other lanes have uncommitted work in this checkout; only reviewed scope is touched.
- Restarting the live service is production action: it is authorized here, but
  each restart is recorded and the store is never stopped mid-run.
- SYSTEM-account path/ACL semantics on Windows.
- `[service.store]` is operator configuration: this design proposes the patch,
  it does not apply it.

## Calls made in review

- **Unattended boot is the target.** The project's documented default is a
  boot-time SYSTEM service for months-long unattended operation, so C1 means
  recovery with nobody logged in. That makes the ONLOGON store task a defect:
  when the service is system scope, the store task must also run at boot under
  a principal that can read the data directory. If a logon-only install is the
  operator's real intent, that is a one-line config change and a simpler test.
- **The supervised store becomes the only store.** After the task is proven,
  the manually started store is retired and the task owns port 8000, so the
  two can never contend for the port or the SurrealKV lock.
- **Measurement base is a clean worktree at HEAD.** Other lanes' uncommitted
  work stays untouched in the shared checkout; before/after numbers must be
  attributable.
- **Time budget follows "as much as possible":** land A fully verified, then
  B, then C, reporting after each stage.
- **Deployment is authorized:** the rebuilt binary may replace
  `C:\ProgramData\phoenix\bin\phoenix.exe` after the strict gates pass, with
  the current binary backed up first.
- **The operator applies the config patch:** the exact `[service.store]`
  block is delivered in the handoff; `phoenix.toml` stays operator-owned.

## Left to the builder

- Exact retry/backoff constants and whether the supervisor gains an explicit
  datastore-wait state.
- Bench port selection and N.
- Which frontend chunks are eager today and which can be deferred.
- How to shave the model catalog cost (disk snapshot cache vs. overlapping the
  load with repository boot vs. parser/validation work) once profiled.
- Whether `frontend/dist` is rebuilt from the current frontend sources before
  measuring C3.
