# Production readiness audit - 2026-12-06

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Scope: full workspace at `C:\Users\PREM KUMAR\Videos\phoenix` (HEAD `58528da3` plus
uncommitted work owned by other sessions). Docs-only audit: no `cargo` command was
run, no source or configuration was edited, nothing was restarted. Configuration is
reported as booleans, counts and `env:` reference names only - no secret value is
printed. Host facts were collected with read-only probes (`Get-ScheduledTask`,
`Get-Acl`, `Get-FileHash`, `Get-NetTCPConnection`, `Invoke-WebRequest` against
`/api/live`, `/api/ready`, `/api/health`, log tails, file listings).

Required inputs read first, so completed work is not re-reported as missing:
`docs/STATUS.md` (generated 2026-12-06T06:13:11Z at `ce13a1a7`), `PHOENIX_BOTTLENECKS.md`,
`docs/superpowers/plans/2026-12-06-full-project-optimization-plan.md` (`81859d41`),
`docs/superpowers/plans/2026-12-06-runtime-config-master-execution.md` (`ebe75970`),
and the prior gap register `docs/consolidation/audits/production-readiness-audit.md`
(2026-12-05, findings `PR-01`..`PR-18`).

Verdict inputs: `docs/STATUS.md:8,25` already says **not production-ready**
(`production_ready: false`, 839 endpoints, 168 workspace packages) and lists seven
unverified release gates (`docs/STATUS.md:43-51`). This audit does not overturn that;
it ranks why and what is closest to a blocker.

---

## Executive summary

The codebase has real production machinery - loopback-only binding enforced in code,
an auth middleware that wraps every `/api/*` surface, typed-`Secret` handling,
checksum-verified append-only migrations, a supervisor with backoff and health probes,
a generated package with a file manifest, and a CI workflow that runs check, clippy,
nextest, doc tests, frontend verify + Playwright, `cargo audit`, `cargo deny`, a
Windows package build and a container build. Nothing in this audit found a hardcoded
live credential or a disabled TLS verification.

The gap is between the repository and a running, recoverable install:

- The live install is **currently degraded**: three `phoenix` processes, one listener
  on `127.0.0.1:8181`, **no SurrealDB process and no listener on 8000**, and
  `/api/ready` and `/api/health` return 503 (5.2 s / 5.0 s) while `/api/live` returns
  200. The datastore is not supervised back up, and the supervisor's crash-loop branch
  still `continue`s forever instead of stopping with `SupervisorOutcome::CrashLoop`.
- The live configuration has **API authentication disabled** (`[auth] enabled = false`,
  no `api_token`), and with auth off every request resolves to
  `Principal::local_operator()`. Loopback-only binding is the single compensating
  control; any local process or user can drive the whole API, including
  `/api/admin/config`.
- The 7 h 41 m silent hang (recorded in
  `.superpowers/sdd/2026-12-05-model-config-consolidation/progress.md:103`) has a fix
  in source (`c4429abf`, 2026-12-06 09:08 IST), but the **running binary was built
  2026-12-05 19:24 IST** and predates it. The remaining live-select lazy-open refinement
  is uncommitted in the working tree. `/api/ready` can still await goal-engine status
  with no timeout.
- There is **no verified backup/restore**: the backup format exists with manifest and
  row-count attestation, but no manifest backup is on disk, no scheduled backup exists,
  and `--activate` refuses the configured remote endpoint.
- There are **three binary homes** (`C:\ProgramData\phoenix`, `%APPDATA%\phoenix`,
  and the installer's `%LOCALAPPDATA%\phoenix\bin`), divergent rollback copies, an
  unsigned release, and a bootstrap installer that extracts the downloaded release
  with no checksum check.

---

## Severity summary

| Severity | Count | Meaning |
|---|---:|---|
| Blocker | 5 | Must be true before any production-ready claim; currently false |
| High | 7 | Causes outage, data loss, privilege escalation or unattended-operation failure if left |
| Medium | 10 | Weakens defense in depth, diagnosability or test confidence |
| Low | 5 | Hygiene, latent injection surface, log quality |
| **Total** | **27** | |

| ID | Sev | Finding | Area |
|---|---|---|---|
| PRA-01 | Blocker | API authentication is off in the live config; auth-off resolves every caller to `local_operator` | Security |
| PRA-02 | Blocker | Datastore is down and unsupervised; crash-loop branch never terminates the supervisor | Reliability / ops |
| PRA-03 | Blocker | No verified logical backup/restore; remote `--activate` refused; no scheduled backup | Durability |
| PRA-04 | Blocker | Split install identity (3 binary homes, divergent rollback copies) and unverified bootstrap update | Deployment |
| PRA-05 | Blocker | Silent-hang class not closed in the deployed binary; unbounded status await remains on the health path | Reliability |
| PRA-06 | High | `server.log` rotates only at child start - unbounded while one child runs | Ops |
| PRA-07 | High | Disk-space check reports OK when free space cannot be measured | Ops |
| PRA-08 | High | Service home under `C:\ProgramData\phoenix` is writable by `BUILTIN\Users` | Security |
| PRA-09 | High | Startup grace (30 s) is below measured startup (router build alone measured 47.9 s) | Reliability |
| PRA-10 | High | Health probe masks a dead `/api/ready` behind a healthy `/api/live` | Reliability |
| PRA-11 | High | Scheduled-task limits/restart are not encoded in the installer; live host was hardened out-of-band | Ops |
| PRA-12 | High | No deploy/upgrade/rollback E2E; CI builds the package but never installs or upgrades it | Testing |
| PRA-13 | Medium | 12,508 panic-pattern sites allowed by the checked-in baseline across 1,010 files | Reliability |
| PRA-14 | Medium | 219 handlers in host route crates take untyped `Json<Value>` bodies | Security |
| PRA-15 | Medium | Event-schema adoption is about 7 of 758 tracing sites; the schema inventory is stale | Observability |
| PRA-16 | Medium | No HTTP rate limiting and no explicit body-limit policy beyond the axum default | Security |
| PRA-17 | Medium | No inbound TLS; plain HTTP is loopback-only by enforcement | Security |
| PRA-18 | Medium | `/api/durable` is mounted outside the API auth middleware and carries no auth of its own (latent) | Security |
| PRA-19 | Medium | Integration-test directories exist in only 4 crates; 14 crates have empty `tests/` dirs | Testing |
| PRA-20 | Medium | Migrations 0102/0103 are registered but unverified on the external store | Durability |
| PRA-21 | Medium | Secret resolver still accepts literal values for secret fields | Security |
| PRA-22 | Medium | No diagnostic-bundle command; operators must hand-collect logs across homes | Observability |
| PRA-23 | Low | Frontend Playwright E2E runs in CI but not in the local `verify` script | Testing |
| PRA-24 | Low | DB WARN lines embed the full SQL statement in the error text | Observability |
| PRA-25 | Low | No CSP/HSTS response headers (loopback HTTP context) | Security |
| PRA-26 | Low | Tray opens the UI through `cmd /C start` with a config-derived URL | Security |
| PRA-27 | Low | Supervisor operator messages are fire-and-forget and can be lost silently | Reliability |

### Status refresh (2026-12-11)

Docs-only re-verification against HEAD `3df61bba` (no cargo). Blockers: PRA-01
code hardened in `1d13ce92` with operator configuration still pending; PRA-02
fixed in source (`51f7edcc`, `98d3001f`, `b9554402`) with deployment pending;
PRA-03 verified at file level (`3fb8698b`); PRA-04 still open; PRA-05 fixed in
source (`c4429abf`, `24ecfdd7`, `c689e3c2`, `9201fd66`, `f647cf91`) with
deployment pending. The installed binary is still the 2026-12-05 19:24 build.

- **MSRV:** the workspace `rust-version` floor is **1.87** since `4476e5fd`
  (raised from 1.82 for `std::io::pipe`); the pinned toolchain remains `1.99.1`.
- **Strictness scoreboard:** **85** unsafe operations / **109** literal
  occurrences in 9 crates (the reduction lane reported 86; the register's
  independent re-read counts 85), **102** `allow`/`expect` attributes (+9
  `cfg_attr`-wrapped), **157** `#![forbid(unsafe_code)]` roots in 155 crates -
  register `c19be267`/`030f42f0`.

---

## Definition of production-ready

A claim of production readiness requires all of the following on **one identifiable
build**, each backed by recorded command output or a live probe - not source reading:

1. **Identity and supply chain.** One installation home and one supervisor per
   machine; a reproducible package whose bytes are hashed; updates verified (checksum
   at minimum, signature preferred); a tested rollback to a known-good binary + assets
   + datastore.
2. **Availability.** The datastore is supervised, `/api/ready` returns 200, and the
   supervisor restarts are bounded: a crash loop ends in an explicit terminal outcome
   with an actionable log line, not an endless retry.
3. **Access control.** API authentication is enabled (or a documented, owner-signed
   single-user loopback exception exists); install homes are ACL-restricted; no secret
   is accepted as a literal; no admin surface is reachable anonymously.
4. **Bounded work.** No request-path or background await is unbounded without a
   timeout; every hang class has a regression test; the deployed binary contains the
   fix.
5. **Diagnosability.** A startup, DB, provider or plugin failure is attributable from
   logs alone (phase, error kind, correlation id), and a silent process is impossible
   to confuse with a healthy one.
6. **Durability.** A logical backup is taken, restored into an isolated namespace and
   verified by row counts/checksums; migrations are append-only and validated; log and
   disk bounds are enforced, not merely configured.
7. **Verified tests.** The full workspace gate set is green on this revision
   (`cargo check`, `clippy -D warnings`, nextest, doc tests, `cargo audit`,
   `cargo deny`), plus frontend typecheck/unit/E2E, packaging tests and a
   deploy/upgrade/rollback E2E.
8. **Live evidence.** The runtime verification matrix (`V-01..V-20` in the
   runtime-config master plan) passes on one build, including a browser prompt,
   durable run reload, restart-bound honesty, and the operator's real provider.

`docs/reviews/06-critical-review-2026-11-30.md:61-70` states a compatible narrower
bar (architecture gates green, one pricing authority, durable writes, runtime gate
evidence, at least one real-system test slice); this definition is the operational
expansion of it.

---

## 1. Security

### What is already sound

- **Auth middleware coverage.** `crates/hosts/phoenix-api/src/lib.rs:388-568` builds
  the API router and applies `.layer(auth_middleware)` at line 568 to everything merged
  before it (core, company, collaboration, cognitive, governance, integrations,
  execution, parity, models/quota/claims, admin config, memory, workforce, bot
  settings). The evolution router gets its own layer (`:762`); plugin namespaces get
  the layer per contribution (`:818-824`). A second guard protects unknown `/api/*`
  paths served by the static-shell fallback (`:774-795`, `reject_unauthenticated_api_fallback`
  at `:1285`), and there are dedicated regression tests (`:1139` `fe13_api_fallback_auth_tests`).
- **Deliberate public surface.** Only `/api/live` and `/api/ready` are auth-free probes
  (`:1551-1553`); the public auth routes are enumerated at `:1532-1548`
  (setup-status, initialize, register, login, providers, roles, logout, agent cards,
  peer pair/inbound/ws). Peer inbound and websocket handlers verify a shared peer
  bearer (`crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs:3544-3585`,
  `:3831-3856`), so the public listing is not an open door by itself.
- **Admin config role gate.** `/api/admin/config*` and provider-key routes call
  `require_config_admin` (owner/admin/operator) before any read or write
  (`crates/hosts/phoenix-api/src/routes/admin_config.rs:62-72,132,170,297,358`), with
  optimistic `expected_version` (409), validation (422), audit-in-the-same-unit and
  redacted reads.
- **Secrets.** `Secret` has no `Display`, redacted `Debug` and no `Serialize`
  (`crates/platform/security/phoenix-security/src/secret.rs`); provider keys and the
  API token are fed into a `Redactor` for memory paths
  (`crates/hosts/phoenix-api/src/lib.rs:250-277`). A repository-wide scan for
  `api_key|password|secret|token = "<16+ chars>"` and for `sk-`, `ghp_`, `AKIA`,
  `xox*-` prefixes found only test canaries and fixtures (for example
  `crates/kernel/phoenix-config/src/lib.rs:7199` is a test TOML block). No tracked
  `.env`, `operator.toml` or root `phoenix.toml` exists (`git ls-files`); `.gitignore`
  excludes them.
- **Cookies and CSRF.** Session cookies are `HttpOnly; SameSite=Lax` with `Secure`
  when configured (`crates/hosts/phoenix-api-core/src/core/auth.rs:167,463`), and
  cookie-authenticated mutations require a trusted browser Origin
  (`crates/hosts/phoenix-api/src/lib.rs:1352-1363`).
- **CORS.** Default origins are empty (`phoenix-config/src/lib.rs:4891`), and the
  `CorsLayer` only allows an explicit origin list - no wildcard, no credentials
  (`phoenix-api/src/lib.rs:239-249`).
- **TLS outbound.** `rustls` is initialized (`phoenix-cli/src/server/serve.rs:222-225`);
  no `danger_accept_invalid_certs`/insecure-verification path exists in `crates/`
  (repo-wide search), and custom-CA support is a deliberate feature
  (`phoenix-http-client/src/custom_ca.rs`).
- **Headers/panic.** `nosniff`, `DENY` framing, referrer policy and permissions policy
  are set (`phoenix-api/src/lib.rs:1722-1738`); panics are caught per request
  (`CatchPanicLayer`, `:833-835`).

### Findings

#### PRA-01 (Blocker) - API authentication is off in the live config

Evidence: `phoenix.toml:41-49` has `[auth] enabled = false` (line 42) and no
`server.api_token` (only the commented example at `:29-31`); `AuthConfig::default()`
is also `enabled: false` (`crates/kernel/phoenix-config/src/lib.rs:1506-1509`). When
auth is off and no token is set, `AuthService::resolve` returns
`Ok(Principal::local_operator())` for every request
(`crates/hosts/phoenix-api-kernel/src/auth.rs:224-226`), so the role checks in
PRA-01's admin surface pass for any local caller. The reference production profile
does enable auth (`deploy/phoenix.production.toml:39-45`), so this is a live-config
gap, not a code default in the packaged profile. Compensating control: binding is
refused unless every resolved address is loopback
(`crates/hosts/phoenix-cli/src/server/serve.rs:227-231`) and an empty token is
rejected (`:237-241`). That stops network exposure but not another local process or
user. Related: 2026-12-05 `PR-03`, runtime plan `RC-7-05` (open).

**Status (2026-12-11): code hardened, operator action pending.** `1d13ce92`
added constant-time bearer comparison (`phoenix_security::secret::constant_time_eq`,
`phoenix-api-kernel/src/auth.rs:295`), a unified 401 carrying `WWW-Authenticate`
(`phoenix-api/src/lib.rs:1538`), opened `/api/health` alongside `/api/live` and
`/api/ready`, and moved the example token into `[server]` (`phoenix.toml.example`).
The live config is still unauthenticated: `phoenix.toml:30` keeps `api_token`
commented, `[auth] enabled = false` is at `:42`, and `.env` defines no
`PHOENIX_API_TOKEN`. Remaining action is operator configuration:
`[server] api_token = "env:PHOENIX_API_TOKEN"` in `phoenix.toml` plus the value in
`.env`.

#### PRA-08 (High) - Service home is writable by `BUILTIN\Users`

Measured (read-only `Get-Acl`): `C:\ProgramData\phoenix` and its `bin`, `service` and
`logs` subdirectories inherit `BUILTIN\Users: Write` (Allow, inherited). The
`phoenix.exe` file itself only grants read/execute, but directory write lets any local
user create files beside a SYSTEM-run binary and launcher (DLL search-order
hijacking / planted launcher input). No install-home ACL hardening exists in source:
the only DACL code is the sandbox's own token/workspace restriction
(`crates/platform/security/phoenix-sandbox/src/windows.rs:690-895`); Unix homes get
0700/0600 only in `phoenix-runtime/src/roaming/identity.rs:125-145`. There is no
`icacls`/`Set-Acl` in the install scripts.

#### PRA-14 (Medium) - 219 untyped JSON handlers

Measured: 219 handlers across 33 files in `crates/hosts/*` take
`Json(body): Json<Value>` (or `_body`/`payload`), for example
`crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs` (34 sites,
4201 lines) and `crates/hosts/phoenix-api/src/routes/parity/tail.rs` (several of its
15 routes). Sampled handlers do validate manually (for example
`company_workforce.rs:164-165,380-406,801-803,1450-1452,1497-1499`), but there is no
shared policy: correctness depends on each handler remembering every check. Typed
`Json<T>` plus `deny_unknown_fields` is used widely elsewhere, so the fix is
convergence, not new infrastructure.

#### PRA-16 (Medium) - No rate limiting, no explicit body policy

A search for `DefaultBodyLimit`/`RequestBodyLimit`/`RateLimit`/`GovernorLayer` in
`crates/hosts` finds only the OCR/STT multipart routes
(`phoenix-api-parity-rest/src/office.rs:53,57`). Everything else relies on axum's
default extractor limit and has no per-principal or per-route throttling. Loopback-only
makes this a resource-exhaustion/agent-loop concern rather than internet abuse.

#### PRA-17 (Medium) - No inbound TLS

The listener is a plain `TcpListener` (`phoenix-cli/src/server/serve.rs:387`); there is
no TLS acceptor, and non-loopback binds are refused (`:227-231`). This is safe as
shipped, but it means any network deployment must add a reviewed TLS proxy - the
Docker profile says exactly that (`docs/implementation/PRODUCTION_PACKAGING.md:189-194`).

#### PRA-18 (Medium, latent) - `/api/durable` bypasses the API auth middleware

`phoenix-api/src/lib.rs:808-827` pushes the durable router into `self_authed_routes`
and merges it **after** the auth layer. The swarm surface genuinely self-authenticates
(`phoenix-swarm/src/api/routes.rs:117-193`, `identity/auth.rs:6-29`), but
`phoenix-durable-api` has no auth/token/principal code in its source
(`grep` over `crates/platform/durable/phoenix-durable-api/src` finds none; its router is
`routes.rs:16`). It is only mounted when the durable plugin is configured
(`phoenix-cli/src/server/serve.rs:937-942,1448-1450`), and the live `phoenix.toml` has
no durable plugin, so this is latent today - but enabling the plugin would expose an
unauthenticated `/api/durable` namespace.

#### PRA-21 (Medium) - Secret fields still accept literals

`classify_reference` passes any non-`env:`/`file:`/`${...}` string through as
`SecretReference::Literal` and `resolve` returns it
(`phoenix-security/src/secret.rs:47-70`), pinned by the test
`literal_values_pass_through` (`:282`). Config validation only rejects an *empty*
`api_token` (`phoenix-config/src/lib.rs:2320-2323`). The live values are references
(`phoenix.toml:79` store password, `:489` provider key), but nothing prevents a future
literal. Related: 2026-12-05 `PR-12`.

#### PRA-25 (Low) - No CSP/HSTS

`security_headers` sets nosniff/frame/referrer/permissions only
(`phoenix-api/src/lib.rs:1722-1738`). Acceptable for plain-HTTP loopback; must be revisited
behind any TLS proxy.

#### PRA-26 (Low) - Tray URL passed through `cmd /C start`

`tray.rs:474-479` runs `cmd /C start "" <url>` where the URL derives from configuration
(frontend/public URL). An operator-controlled URL containing `&`/quotes would be
interpreted by `cmd`. The tray's PowerShell spawning is correctly quoted
(`ps_quote`, `tray.rs:130-131`, used at `:150-163`), so this is the one unquoted path.

---

## 2. Reliability

### What is already sound

- The **supervisor** has no production panic sites (all `unwrap`/`expect` hits are in
  `#[cfg(test)]` modules; it is absent from `no_panics_baseline.toml`), uses backoff
  with jitter, bounded health probes, shutdown grace, terminal handling for schema
  exit 78, and progress-aware startup extension
  (`phoenix-supervisor/src/supervisor.rs:24-78,196-215`).
- Provider HTTP calls carry a configurable timeout and retry/rate-limit classification
  (`phoenix-models/src/adapters.rs:113,1741-1768`); the database open path retries 20
  times with logged attempts (`phoenix-surreal-engine/src/connection/mod.rs`); the
  runtime-config watcher has debounce, exponential backoff and a bounded shutdown join
  (`phoenix-config/src/runtime_config/watch.rs:346-460`,
  `phoenix-cli/src/server/runtime_config_boot.rs:196-208`).
- Background tasks are spawned supervised and restarted with a logged error
  (`phoenix-cli/src/server/serve.rs:2049`, live log line
  `ERROR ... a background worker stopped and is being restarted`).

### Findings

#### PRA-02 (Blocker) - Datastore down, unsupervised loop

Measured at audit time: three `phoenix` processes, one listener on `127.0.0.1:8181`
(pid 2432), **no SurrealDB process**, nothing listening on 8000, `/api/ready` 503 in
5.2 s, `/api/health` 503 in 5.0 s, `/api/live` 200. `com.phoenix.store` is `Ready`
(not running) and the `[service.store]` section is absent from the live config, so no
component restarts it - the same P0-1 condition recorded in
`docs/consolidation/bug-hunt-2026-12-05.md:182-262`. The supervisor's crash-loop
branches still engage the kill switch, back off and `continue`
(`supervisor.rs:608-621` and `:664-677`) even though `SupervisorOutcome::CrashLoop`
and exit code 70 exist (`:196-215`). Related: 2026-12-05 `PR-04`, bug-hunt P0-1/P0-3.

**Status (2026-12-11): fixed in source, deploy pending.** A loopback endpoint
without a `[service.store]` section now resolves a supervised managed store by
default (`51f7edcc`, `98d3001f`; `phoenix-cli/src/server/store.rs:71-72`), the
store task's restart-on-failure settings are live (measured:
`ExecutionTimeLimit=PT0S`, `RestartCount=3`, `RestartInterval=PT1M`), and the
foreign kill-switch adoption bug is fixed (`b9554402`). The installed binary is
the 2026-12-05 19:24 build, so the running service does not contain the fix.

#### PRA-05 (Blocker) - The silent-hang class is not closed in the deployed binary

The 7 h 41 m silent hang is recorded in
`.superpowers/sdd/2026-12-05-model-config-consolidation/progress.md:103`: the server
was alive and shutdown-responsive with HTTP dead, coinciding with DB connection-reset
bursts that killed LIVE-SELECT watchers; supervisor health streaks kept resetting and
delayed force-restart. The root cause and fix are recorded at `progress.md:105`: per-table
forwarders died silently, the aggregator never closed, the restart parked on an
unbounded `.live().await`. The fix landed as `c4429abf` ("FIX", +424/-44 in
`phoenix-storage-live/src/live_hub.rs`, 2026-12-06 09:08 IST) - after the running
binary was built (2026-12-05 19:24 IST). The committed code now has a 10 s live-open
timeout and termination tests (`live_hub.rs:19,73-80,445,484,511,545,579-598`), but the
working tree still carries an uncommitted refinement making the live future lazy
(`git diff live_hub.rs`, +26/-13), and the deployed process has none of it.

Still unbounded in source: `health_signal_layer`
(`phoenix-cli/src/server/serve.rs:88-103`) awaits `engine.status()` with no timeout;
`GoalEngine::status` takes a mutex and calls `store.autopilot_list(200).await`
(`phoenix-goal-engine/src/goal_engine/mod.rs:188-215`). `/api/ready` itself is bounded
for DB health (`phoenix-api/src/lib.rs:1783-1790`,
`phoenix-api-kernel/src/lib.rs:284-290`), but the post-success augmentation can hang.
There is **no `TimeoutLayer` anywhere in `crates/hosts`** (repo search), so a hung
handler has no upper bound. The dispatched follow-ups (health-signal 1 s fail-closed,
collab stall watchdog, supervisor probe margin/streak window) are not landed.

**Status (2026-12-11): fixed in source, deploy pending.** The hang-class fixes
are committed: watcher termination (`c4429abf`, compiled against the current
client API by `24ecfdd7`), the 10 s bounded live open, SSE terminal-event
guarantee and bounded chat stream (`c689e3c2`), bounded health-signal status and
collaboration termination (`9201fd66` - `engine.status()` now runs under a
timeout and fails closed), and the supervisor probe timeout margin plus
failure-window streak (`f647cf91`). The installed binary is the 2026-12-05 19:24
build and contains none of them.

#### PRA-09 (High) - Startup grace below measured startup

`phoenix.toml:1001` sets `startup_grace_seconds = 30` (code default 120). The current
server log records `startup checkpoint 7: router built elapsed_ms=47884` on
2026-12-06T03:15Z, and `PHOENIX_BOTTLENECKS.md:17` records 2+ minute real starts with
45-124 s in `with_state` alone. The supervisor's progress extension
(`supervisor.rs:24-78`) prevents a false restart today, but a boot quiet for >60 s
after second 30 is declared unhealthy. Related: 2026-12-05 `PR-05`.

#### PRA-10 (High) - Health probe masks dead readiness

`phoenix-supervisor/src/health.rs:77-84`: when `/api/ready` is `Unreachable` and
`/api/live` answers healthy, the probe returns the live result. A server with a dead
datastore but a live socket never accumulates unhealthy streaks, so the supervisor
never triggers the recovery path. Related: 2026-12-05 `PR-06`.

#### PRA-13 (Medium) - Panic budget is very large

`crates/kernel/phoenix-arch-tests/no_panics_baseline.toml` permits **12,508**
`unwrap`/`expect`/`panic!`/`unreachable!` sites across **1,010** files (summed from the
baseline). The gate is exact-match (`panics.rs:121-144`), so it prevents growth, but
the allowance is huge: `hosts/phoenix-api/src/lib.rs = 670`,
`plugins/agents/phoenix-agent/src/lib.rs = 820`,
`hosts/phoenix-cli/src/cli.rs = 89`. Inline `#[cfg(test)]` modules are counted (only
`tests/`/`_test.rs`/benches are exempt, `panics.rs:46-52`), so the number overstates
production risk - but production-path panics exist, e.g. router/startup
`phoenix-api/src/lib.rs:219,228-229,289,315`. These are fail-fast at startup, which is
defensible; the concern is the absence of a shrinking target.

#### PRA-27 (Low) - Operator messages can be lost

`emit_operator_message` spawns a best-effort task and discards the store result
(`supervisor.rs:875-888`). The comment says it must never take the watchdog down - a
reasonable trade - but a dead store means an operator message disappears with no log
line.

---

## 3. Observability

### What is already sound

- Startup has phase instrumentation with `startup_id`, `phase`, `phase_ms`,
  `total_ms` and outcome (`phoenix-cli/src/server/serve.rs:133-212`), landed by
  `893bb2f6`.
- Request correlation ids are issued, propagated to the `x-request-id` header, span and
  error envelope (`phoenix-api/src/lib.rs:1606-1719`, `REQUEST_ID_HEADER` at `:1607`,
  middleware at `:1619`, layer at `:836-839`; commit `a42b1c09`). This closes the
  substance of 2026-12-05 `PR-09`.
- Supervisor restart decisions and startup waiting emit named events
  (`phoenix.supervisor.restart.decision`, `phoenix.supervisor.startup.waiting`,
  `supervisor.rs:143-169,724`; commit `b533cc10`).
- Migration preflight/apply/failure emit `phoenix.db.migration.*`
  (`phoenix-surreal-engine/src/connection/mod.rs:332-362,756-796`).
- The frontend has a bounded redacted debug ring (`frontend/src/lib/debug-log.ts`,
  documented in the event schema as `phoenix.ui.*`).

### Findings

#### PRA-15 (Medium) - Event-schema adoption is minimal and its inventory is stale

Measured: 758 `tracing::{info,warn,error,debug,trace}!` sites in `crates/` excluding
vendor - WARN 343, INFO 212, ERROR 118, DEBUG 85. Only about **7** message sites use
the `phoenix.<subsystem>.<event>` names (4 `db.migration.*`, 3 `supervisor.*`); the
`startup` events carry the right fields but not the documented names. The schema's
inventory (`docs/observability/event-schema.md:94-98`) still says "no site currently
uses" the naming, which is now false in both directions, and its 748-site count
predates the current 758. WARN remains the dominant level (343), exactly the baseline
the level matrix warns against (`docs/observability/level-matrix.md:33-36,200-208`).

#### PRA-22 (Medium) - No diagnostic bundle

`phoenix doctor` still only prints a checks report (`ops/doctor.rs:101-121`, flag
`--json` in `cli.rs`); there is no `support bundle` command. An operator debugging the
current outage must collect `server.log` (6.7 MB), `supervisor.log` (21.5 MB), task
state, journal and two homes by hand. Related: 2026-12-05 `PR-10`.

#### PRA-24 (Low) - SQL statements embedded in WARN error text

The live `server.log` WARN lines from `phoenix_storage_live::live_hub` include the full
statement in the error display (for example `SELECT * FROM kv WHERE key = $key LIMIT 1`).
No parameters are shown, but the event schema forbids the full statement for DB
failures (`event-schema.md:241-242`). It makes logs noisy and leaks schema details.

### The 7 h 41 m hang: what changed since

Recorded root cause (progress ledger `:103,105`) and the current state:

| Concern | Then (incident) | Now in source | In the deployed binary? |
|---|---|---|---|
| Forwarder death | silent; aggregator never closed | `LiveTermination` watch + `error!` identity logging + termination selects (`c4429abf`, `live_hub.rs`) | **No** - binary is 2026-12-05 19:24 IST |
| Unbounded live open | parked forever on `.live().await` | 10 s `LIVE_SELECT_OPEN_TIMEOUT` (`live_hub.rs:19,73-80`); lazy-open refinement uncommitted | No |
| Restart observability | no restart-decision lines | `phoenix.supervisor.restart.decision` (`b533cc10`) | No |
| Startup attribution | phase lines only | `startup_id` + outcome (`893bb2f6`) | No |
| Correlation | ad-hoc per-route ids | request-id middleware and envelope (`a42b1c09`) | No |
| Steady-state liveness | no heartbeat; a hang looks like idleness | **still none** in the server; supervisor probe remains the only detector, with the streak-reset weakness noted below | No |

The supervisor streak resets (8x `streak=1`) that delayed force-restart are not fixed
in source either; the probe-margin/streak follow-up is dispatched, not landed. So the
honest answer is: the hang's *cause* has a source fix, the *detection* weakness does
not, and the running install has neither.

---

## 4. Durability and operations

### What is already sound

- **Migration safety.** Append-only enforcement with checksums and drift detection
  (`phoenix-surreal-engine/src/connection/mod.rs:679-711,828-838`), validate-only mode
  via `PHOENIX_SCHEMA_MIGRATE_ON_START=validate` (`:48-56,728-743`), staged-migration
  checks (`:828`), and terminal schema exit 78 honored by the supervisor. 33 migration
  files are present, ending at `0103_runtime_config.surql`.
- **Backup machinery.** `phoenix-storage-backup` writes a snapshot + manifest with
  SHA-256 and per-table row counts, verifies before restore, and refuses incompatible
  targets (`backup/mod.rs:14-89,219-336`; CLI glue
  `phoenix-cli/src/workspace/backup.rs:28-136`). `db migrate` refuses without a
  pre-backup.
- **Bounds are configured and validated.** Log caps 64 MiB x 10, recovery 300 s,
  vacuum 3600 s, disk floor 512 MiB (`phoenix.toml:1003-1013`); a service that would
  retry forever is refused at load (per the config comments at `:950-956`).

### Findings

#### PRA-03 (Blocker) - No verified backup/restore path

The live `%APPDATA%\phoenix\backups` contains only raw copies and one old `.surql`
export (1,086,592 B, 2026-11-21); a recursive search finds **no**
`phoenix.surreal.*` snapshot/manifest. There is no scheduled backup - `grep backup`
over `phoenix-supervisor/src` returns nothing. `restore --activate` refuses a remote
endpoint (`workspace/backup.rs:94-109`), and the live config is remote
(`phoenix.toml:77`). No restore has been rehearsed, no runbook exists yet (runtime plan
`RC-7-04` is open), and the datastore is currently down, so a backup cannot even be
taken now. Related: 2026-12-05 `PR-02`.

**Status (2026-12-11): verified (file-level method).** The restore drill was
proved end-to-end on the isolated SurrealDB test store (stop the store, copy the
data directory with SHA-256 comparison, start a server on the copy, query the
marker, and assert the marker is absent from a fresh store) in `3fb8698b`
(`powershell/tests/Test-RestoreDrill.ps1`, recorded exit 0), and is documented in
`production-readiness-audit.md` § Restore drill. Limits are unchanged: this
proves the stopped-store file-copy method for a local SurrealKV directory, not
`surreal export`, the CLI logical `phoenix backup` format, or a production
procedure; scheduled backups and the remote-restore runbook remain open.

#### PRA-06 (High) - `server.log` is unbounded between child restarts

The child's stdout/stderr is a plain `File` opened once at spawn
(`supervisor.rs:369-374`, `logs.rs:86-97`); rotation happens only in `open()` at child
start. `RotatingWriter` exists and is used for `supervisor.log`
(`logs.rs:117-169`), not for the child log. Current sizes are under the cap
(`server.log` 6,747,203 B; `supervisor.log` 21,551,180 B; no `.1` generations in
`C:\ProgramData\phoenix\logs`), so this is a latent bound, not a current breach.
Related: 2026-12-05 `PR-11`.

#### PRA-07 (High) - Disk check fails open

`check_disk_space` returns `RecoveryOutcome::ok` when `disk_space()` is `None`
("the free disk space could not be measured", `recovery.rs:399-401`). Current free
space is 92.8 GiB, so this is about behavior under failure, not pressure. Related:
2026-12-05 `PR-17`.

#### PRA-11 (High) - Scheduled-task settings are not encoded in the installer

The live tasks are currently hardened (measured: `com.phoenix.agent` Running,
`ExecutionTimeLimit=PT0S`, `RestartCount=3`, `StartWhenAvailable=True`; watchdog
`RestartCount=0`, `StartWhenAvailable=False`; all battery flags false). But the code
still renders bare `schtasks /Create` lines with no XML settings
(`phoenix-supervisor/src/service.rs:251-255` ONSTART, `:334-345` watchdog), so a
reinstall/repair reverts to Task Scheduler defaults (PT72H, no restart). The hardening
was done out-of-band (progress ledger `:120` records the XML backups under
`C:\ProgramData\phoenix\service\task-backup-20261206`). Related: 2026-12-05 `PR-01`,
`DUP-43` (still open in `DUPLICATION-REGISTER.md:266`).

#### PRA-20 (Medium) - Migrations 0102/0103 unverified on the real store

Both files are registered and append-only (`0102_bot_settings.surql`,
`0103_runtime_config.surql`), but the runtime plan's task `RC-7-01` has no recorded green
run; the store is currently down, so no verification was possible in this audit.

#### Ops state summary (measured)

- Three `phoenix` processes; one listener (8181, pid 2432); no store listener.
- `phoenix.toml` [service] `enabled = true`, `scope = "system"`,
  `restart_policy = "always"`, `max_restarts = 10/300 s`, backoff 1 s→60 s,
  health 15 s / 5 s timeout / 3 failures, startup grace 30 s, shutdown grace 30 s.
- Log caps 64 MiB x 10; current logs under cap; no rotated server generations.
- Disk 92.8 GiB free.

---

## 5. Testing

### What is already sound

- 9,010 `#[test]`/`#[tokio::test]` attribute sites across `crates/` (measured).
- CI (`\.github\workflows\production-verification.yml`) runs: model-config check,
  endpoint drift, `cargo deny`, plugin reachability, parity drift, delete gate, gate
  self-test, production inventory + 10 script suites, `cargo check --workspace`,
  `cargo clippy --workspace --all-targets`, `cargo nextest run --profile ci --workspace`,
  `cargo test --workspace --doc`, `cargo doc`, frontend `bun run verify`, Playwright
  E2E, `cargo audit`, a Windows release package build and a Docker image build.
- Frontend: 216 unit test files with 0 `test.skip`/`describe.skip`, typecheck gate,
  and two Playwright specs (`five-systems.spec.mjs`, `runtime.spec.mjs`) with a global
  setup and 90 s per-test timeout (`frontend/playwright.config.mjs`).
- `crates/hosts/phoenix-api/tests` has four real integration suites: core auth, group
  isolation, skills RBAC, workspace RBAC.

### Findings

#### PRA-19 (Medium) - Integration-test spread is thin

Measured: 167 crates under `crates/`; only **4** have a non-empty `tests/` directory
(`phoenix-api` 4 files, `phoenix-config` 1, `phoenix-agent-terminal-ui` 1,
`phoenix-models` 8). **14** crates have an empty `tests/` directory, including
`phoenix-supervisor`, `phoenix-storage-surrealdb` (a facade) and `phoenix-memory`. Most
coverage therefore lives in inline unit tests plus the 102-file root
`tests/integration` tree, which is not packaged per crate. Critical runtime crates with
no integration directory: `phoenix-cli`, `phoenix-surreal-engine`, `phoenix-security`,
`phoenix-agent`, `phoenix-api-kernel` (they have inline unit tests: 184, 19, 269, 304,
and 37 test-attribute sites respectively in this count).

#### PRA-12 (High) - No deploy/upgrade/rollback E2E

CI builds a checksummed package (`production-verification.yml:236-238`) and a Docker
image (`:256`), but never installs it, starts the service from it, upgrades an
existing install, exercises rollback, or restores a backup into it. The frontend E2E
covers the API/UI, not deployment. Given the multi-home and stale-binary evidence
above, this is the test that would have caught the current state.

#### PRA-23 (Low) - Frontend E2E is not in the local `verify` script

`frontend/package.json:25-26`: `verify` runs typecheck + unit suites; `test:e2e` is
only in `verify:release`. CI does run E2E, so this affects local iteration only.

---

## 6. Deployment

### What is already sound

- **Package layout is explicit and reader-aligned.**
  `scripts/package-production.mjs:142-216` builds an exclusive, never-overwritten
  directory with the binary, verified frontend dist + receipt, `phoenix.toml.example`,
  `config/models.toml`, `config/providers.toml`, `config/operator/models.example.toml`,
  generated catalog/pricing caches, the voice catalog, launcher and README; every byte
  is hashed into `build-manifest.json`, which records `production_ready: false`.
  `package-production.mjs` also refuses symlinks, mutable install data and source
  changes during packaging. The layout is documented at
  `docs/implementation/PRODUCTION_PACKAGING.md:11-59` and matches the Rust reader paths
  (`:32-41`).
- The launcher is installation-local (`package-production.mjs:101-139`): it sets
  `PHOENIX_CONFIG`, `PHOENIX_FRONTEND_DIR`, `PHOENIX_HOME`, changes to the package root
  and runs `phoenix serve`; it never adopts a global process.
- `service install` stages a versioned copy and swaps the canonical binary
  (`phoenix-cli/src/server/service.rs:319-390`), and `e6366ea7` keeps one supervisor
  per machine across service scopes.

### Findings

#### PRA-04 (Blocker) - Split install identity and unverified update channel

Measured homes and hashes:

| Path | Binary | SHA-256 (prefix) |
|---|---|---|
| `C:\ProgramData\phoenix\bin\phoenix.exe` | 147,246,080 B, 2026-12-05 19:24 | `4D4D13EA350BE068...` |
| `%APPDATA%\phoenix\bin\phoenix.exe` | 147,246,080 B, 2026-12-05 19:24 | `4D4D13EA350BE068...` |
| `%APPDATA%\phoenix\bin\phoenix.previous.exe` | 148,727,296 B, 2026-12-02 | `C068BD140311FE27...` |
| `C:\ProgramData\phoenix\bin\phoenix.previous.exe` | 148,898,304 B, 2026-12-04 | `75B04D372B540C59...` |
| `%LOCALAPPDATA%\phoenix\bin\phoenix.exe` (installer target) | absent now | - |

The two live binaries match, but the rollback copies are three different builds, and
`powershell/entrypoints/install.ps1:76-77` installs to `%LOCALAPPDATA%\phoenix\bin`
with config in `%APPDATA%\phoenix` while the service runs from `C:\ProgramData\phoenix`.
The same installer downloads the latest release zip and `Expand-Archive -Force`s it
without any checksum or signature check (`install.ps1:99-107`); `release.yml` publishes
no `SHA256SUMS` (only the winget installer hash is computed,
`release.yml:126-149`), and no code-signing step exists in the workflows or scripts
(repo search). `deploy/winget/itsPremkumar.Phoenix.yaml:15` ships
`InstallerSha256: REPLACE_WITH_RELEASE_SHA256`. The runtime update core *can* verify a
`SHA256SUMS` manifest (`phoenix-runtime/src/update_core/mod.rs:306-364`), but no such
file is produced. Related: 2026-12-05 `PR-15`, `PHOENIX_BOTTLENECKS.md:19` (installed
binary skew).

**Status (2026-12-11): open.** Re-checked the installer and release path:
`powershell/entrypoints/install.ps1:111` still `Expand-Archive -Force`s the
downloaded release with no checksum or signature verification, `release.yml`
still computes only the winget installer hash and publishes no `SHA256SUMS`
(repo-wide search finds only the runtime verifier in
`phoenix-runtime/src/update_core/mod.rs`), and the winget manifest still carries
`InstallerSha256: REPLACE_WITH_RELEASE_SHA256`. Nothing addresses the split
binary homes or the unsigned release.

#### Packaging verdict

The packaging path itself is correct (reader-path staging, manifest, no overwrite), and
`scripts/package-production.test.mjs` asserts the staged paths against Rust-derived
literals (CI runs it). What is missing is the **install/update/rollback** half and a
single home, not the package format.

---

## Blockers

1. **PRA-01** - API authentication disabled in the live config; auth-off grants every caller `local_operator` (loopback is the only control). *2026-12-11: code hardened (`1d13ce92`); operator configuration pending.*
2. **PRA-02** - Datastore down and unsupervised; `/api/ready` 503; crash-loop branch retries forever instead of terminating. *2026-12-11: fixed in source (`51f7edcc`, `98d3001f`, `b9554402`); deploy pending.*
3. **PRA-03** - No verified logical backup/restore; remote `--activate` refused; no scheduled backup or runbook. *2026-12-11: file-level restore drill verified (`3fb8698b`); scheduled backup and runbook open.*
4. **PRA-04** - Three binary homes with divergent rollback copies; unsigned release; bootstrap installer verifies no checksum. *2026-12-11: still open.*
5. **PRA-05** - Silent-hang fix not in the deployed binary; `/api/ready` can still await unbounded goal-engine status; no request timeout layer. *2026-12-11: fixed in source (`c4429abf`, `24ecfdd7`, `c689e3c2`, `9201fd66`, `f647cf91`); deploy pending.*

---

## Recommended order (shortest path to the definition)

1. **Restore availability (PRA-02).** Start/supervise the SurrealDB service, confirm `/api/ready` 200, and make a crash loop return `SupervisorOutcome::CrashLoop` (`supervisor.rs:608-621,664-677`) so the next outage is terminal and loud. Deploy a binary built from current source while doing it.
2. **Close the hang (PRA-05, PRA-10).** Commit the lazy-open refinement; add a request timeout layer and a bounded `engine.status()` (1 s fail-closed); stop `/api/ready` masking behind `/api/live`; land the supervisor streak-window fix. Add regression tests for each.
3. **Enable auth (PRA-01).** Set `[auth] enabled = true` (or `server.api_token = "env:..."`) in the live config, run `phoenix auth init`, verify 401/200 behavior. Operator-owned file - propose the patch, do not edit it from tooling.
4. **Harden the host (PRA-08, PRA-11).** ACL-restrict `C:\ProgramData\phoenix` (+ subdirs) to SYSTEM/Administrators/owner; encode `ExecutionTimeLimit=PT0S`, restart-on-failure, start-when-available in `service.rs` so reinstall cannot regress.
5. **Prove durability (PRA-03, PRA-20).** Back up, restore into an isolated namespace, compare counts/checksums, write the runbook, schedule backups with retention. Verify 0102/0103 in the same pass.
6. **Consolidate delivery (PRA-04).** Pick one install home, migrate, delete stale homes/rollback copies, add checksum/signature verification to downloads, publish `SHA256SUMS`, regenerate the winget manifest.
7. **Bound the logs/disk (PRA-06, PRA-07).** Rotate the child log in place; fail closed when disk space cannot be measured.
8. **Add deployment E2E (PRA-12)** covering install → start → ready → upgrade → rollback → restore, then run the full gate set and the `V-01..V-20` matrix on one build.
9. **Burn down mediums/lows** (PRA-13..PRA-27), starting with untyped JSON handlers and event-schema adoption, which are convergence work rather than incidents.

---

## Method, limits and stale state

- Nothing was built or tested in this audit; every test/build claim above cites a
  committed gate, a CI step or the generated status, not a run by this audit.
  `docs/STATUS.md` is generated at `ce13a1a7` and is stale relative to HEAD
  `58528da3` plus the working tree.
- Source evidence is from HEAD; three tracked files are modified in the working tree
  by other work (`phoenix-cli/Cargo.toml`, `phoenix-storage-live/src/live_hub.rs`,
  `phoenix-surreal-engine/src/connection/mod.rs`) plus staged build/packaging changes.
  They were read, never edited, and are not part of this commit.
- Runtime-config program items (`RC-7-01`, `RC-7-03`, `RC-7-04`, `RC-7-05`, `RC-7-06`)
  are tracked as open in the master execution plan; this audit confirms they are still
  open and does not re-report the completed groundwork (`261f1d14`, `708dd1c3`,
  `3343ae9e`, `73f58008`, `ca1606b2`, `69808a14`, `914aad88`, `01d53dd6`, `70be6944`).
- No lock file was present and none was removed. Host facts (task settings, ACLs,
  hashes, listener state, HTTP probes) are point-in-time and should be re-measured
  after any fix.
