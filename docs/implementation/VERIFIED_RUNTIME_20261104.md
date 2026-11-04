# Verified runtime — 2026-11-04

**Scope: a bounded "does it actually run" verification, not release certification.**
`docs/PRODUCTION_READINESS.md` and `docs/ROOT_PROMPT_ACCEPTANCE.md` remain the
authority on release status. None of the 20 root-prompt acceptance criteria is
marked `VERIFIED` by this work, and no capability claim is widened here.

- Worktree: `wt/production-verify-20261104`, branch `feature/production-verify-20261104`, based on `main` @ `18567cb`.
- Binary under test: the existing `target/debug/phoenix.exe` (prebuilt from `main`, before the fix below).
- Runtime fixtures: three throwaway configs (ports 8182 / 8183 / 8184) and
  separate datastore directories under
  `%LOCALAPPDATA%\Temp\phoenix-verify-20261104`. The operator's `phoenix.toml`,
  `phoenix.db` and `phoenix.surrealdb/` were never used as fixtures.

---

## 1. The always-on service was restarting a healthy server

`phoenix doctor` on the operator installation reported
`overall: warn (8 ok, 2 warnings, 0 failed)`: config, workspace roots, SurrealDB
connection/schema, default model, loopback bind, scheduler, plugin registry and
provider credential all `ok`. The two warnings were that authentication is off and
that the service is registered but not running.

The service journal (`%APPDATA%\phoenix\service\journal.json`) recorded
`total_starts: 3` and a last exit of `exit code 1 after 156s`, reason
`the server stopped answering the health probe: error sending request for url
(http://127.0.0.1:8181/api/ready)`. The server log for the same run ends at
`startup checkpoint 8: entering supervise` with no error, panic or shutdown line —
the server had started successfully.

**Root cause.** This machine sets `HTTP_PROXY`, `HTTPS_PROXY`, `http_proxy` and
`https_proxy` to `http://127.0.0.1:60692`. A plain `curl` to a healthy local
Phoenix server returned **502** from that proxy; `curl --noproxy '*'` to the same
listener returned **200**. `crates/hosts/phoenix-supervisor/src/health.rs` built its
`reqwest` client with `Client::builder()` and no proxy bypass, so the supervisor
sent its loopback readiness check through the environment proxy. Phoenix binds
only to loopback (`crates/hosts/phoenix-cli/src/server/service.rs` builds
`http://{server.bind}:{server.port}`), so a proxy can never reach that listener.
Every probe reported `Unreachable` and the supervisor restarted a healthy server.

**Fix.** `HealthProbe::new` now calls `.no_proxy()` on the client builder. No
public API, config field or persisted shape changed.

**Regression guard.** `crates/hosts/phoenix-supervisor/tests/health_probe_no_proxy.rs`
runs in its own test binary (proxy settings are process-wide env state). It starts
a loopback stand-in server and a stand-in proxy that answers 502, sets both
spellings of `HTTP_PROXY`/`ALL_PROXY`, clears `NO_PROXY`, then asserts the probe
reports `Healthy` with status 200 and never contacts the proxy.

**Negative control.** With `.no_proxy()` temporarily removed, the same test
failed deterministically:

```text
assertion `left == right` failed: a loopback readiness check must succeed with a
proxy configured; route=/api/ready detail=the server answered 502
  left: Degraded
 right: Healthy
test result: FAILED. 0 passed; 1 failed
EXIT=101
```

Restoring `.no_proxy()` returned `test result: ok. 1 passed; 0 failed`. The
guard therefore detects the original defect instead of passing vacuously.

**Change-scope review.** Every `HealthProbe::new` caller in the workspace was
audited. `crates/hosts/phoenix-cli/src/server/service.rs` builds
`http://{server.bind}:{server.port}` both for the supervisor config (line 77)
and for the CLI status probe (line 426); `crates/hosts/phoenix-supervisor/src/supervisor.rs`
consumes that value; the remaining callers are `127.0.0.1` test stand-ins. No
caller probes a remote endpoint, so ignoring environment proxies cannot silently
change a non-local probe. `HealthProbe` is publicly re-exported from
`phoenix-supervisor`, so a future non-loopback caller must revisit this
invariant.

---

## 2. Live runtime evidence

Three isolated instances were started with `PHOENIX_CONFIG`, `PHOENIX_HOME`,
`PHOENIX_FRONTEND_DIR` and separate SurrealKV directories. All HTTP probes used
`curl --noproxy '*'`; all three processes were stopped afterwards and their
ports confirmed free (8182 / 8183 / 8184).

### Auth disabled (127.0.0.1:8182), the operator's current posture

| Path | HTTP | Note |
|---|---:|---|
| `/api/health` | 200 | `{"status":"ok","version":"0.1.0"}` |
| `/api/ready` | 200 | `{"status":"ready","version":"0.1.0"}` |
| `/api/live` | 200 | |
| `/` | 200 | Vite `index.html` served by Axum |
| `/api/models`, `/api/plugins`, `/api/threads`, `/api/runs`, `/api/usage`, `/api/approvals`, `/api/automations`, `/api/jobs`, `/api/agents` | 200 | non-error JSON |
| `/api/memory/search` | 405 | method not served; a distinguishable answer, not a silent 404 |
| `/api/kanban/boards`, `/api/config`, `/api/docs`, unknown route | 404 | not registered paths |
| `/api/graph/stats` | 501 | capability explicitly not implemented |

### Auth enabled (127.0.0.1:8183), production posture

`[auth] enabled = true`, `api_token = "env:PHOENIX_API_TOKEN"`.

| Path | No credential | Service token | Wrong token |
|---|---:|---:|---:|
| `/` | 200 | — | — |
| `/api/ready`, `/api/live` | 200 | 200 | — |
| `/api/health` | 401 | 200 | — |
| `/api/threads`, `/api/models`, `/api/agents` | 401 | 200 | 401 |

The readiness and liveness routes stay unauthenticated by design so the
supervisor can probe without a rotating secret; `/api/health` is authenticated.

### Browser session sign-in (127.0.0.1:8184), auth enabled

`KNOWN_ISSUES.md` previously claimed the static browser workspace had no login
surface. That is stale: `apps/frontend/src/components/BrowserSessionGate.tsx`
and `apps/frontend/src/lib/auth-session.ts` drive owner setup, login, session
checks and logout, and `is_public_auth_route` in `crates/hosts/phoenix-api/src/lib.rs`
keeps the `/api/v1/auth/*` bootstrap routes reachable before an account exists.
A third isolated instance (`[auth] enabled = true`, `secure_cookies = false`
for plain HTTP, fresh datastore, port 8184) exercised the exact HTTP contract
that the React gate uses:

| Step | Request | Result |
|---|---|---|
| Bootstrap status | `GET /api/v1/auth/setup-status` | 200 `{"auth_enabled":true,"needs_setup":true,…}` |
| No session yet | `GET /api/v1/auth/me` | 401 |
| Create first owner | `POST /api/v1/auth/initialize` | 200 `{"created":true,…}` |
| Sign in | `POST /api/v1/auth/login/local` | 200 + `Set-Cookie`, body `kind:"session"` |
| Authenticated reads | `/api/health`, `/api/threads`, `/api/models`, `/api/v1/auth/me` with cookie | 200 each |
| Unauthenticated reads | `/api/health`, `/api/threads` | 401 each |
| Public probes / UI | `/api/ready`, `/api/live`, `/` | 200 each |
| CSRF guard | `POST /api/v1/auth/logout` with no `Origin`, or `Origin: http://attacker.example` | 403 `cookie-authenticated mutations require a trusted browser Origin`; session stays valid |
| Correct logout | same POST with `Origin: http://127.0.0.1:8184` | 200 `{"revoked":true}` |
| Session after logout | `GET /api/v1/auth/me` | 401 |

The 403 is intentional origin protection, not a defect (the same assertion is
made by `browser_cookie_login_origin_guards_revocation_and_stale_cookie_reauthentication`
in `crates/hosts/phoenix-api/src/routes/core/auth.rs`). This verifies the HTTP contract
the React gate consumes; it does **not** verify a rendered browser sign-in, so
the six governed browser scenarios remain open.

**Cold start measured:** on a fresh SurrealKV datastore, ~87 s from process start
to `startup checkpoint 8` (schema initialization across the plugin set). On the
operator's warm datastore the logged startup was ~19 s. `service.startup_grace_seconds`
defaults to 30 s in `phoenix.toml.example` (the operator's config overrides it to
60 s), so a **fresh installation using the shipped defaults can be restarted once
before it finishes its first boot**. This is configuration, not a code defect, and
is left open below.

---

## 3. Verification gates

| Gate | Command | Result |
|---|---|---|
| Frontend typecheck | `./node_modules/.bin/tsc --noEmit` in `apps/frontend` | exit 0, 0 errors |
| Frontend unit discovery | `node --test --test-concurrency=1 <all 186 *.test.mjs>` | **3,123 pass, 0 fail, 0 skipped, 0 todo** (~297 s) |
| Supervisor crate tests | `cargo test -p phoenix-supervisor --locked -j 1 -- --test-threads=1` | **exit 0** — 10 unit tests pass, 1 integration test (the proxy regression) passes, 0 doc tests, 0 failures |
| Proxy regression negative control | same test with `.no_proxy()` temporarily removed | exit 101 — `Degraded` / `the server answered 502`; restoring `.no_proxy()` → pass |
| Rust formatting, touched files | `rustfmt --edition 2021 --check crates/hosts/phoenix-supervisor/src/health.rs crates/hosts/phoenix-supervisor/tests/health_probe_no_proxy.rs` | **exit 0** |
| Workspace formatting | `cargo fmt --all -- --check` | exit 1 — **already red on clean `main`**, see below |
| Workspace Cargo gates | `cargo check --workspace --all-targets --locked -j 1`, `cargo test --workspace --locked -j 1 --no-fail-fast`, `cargo clippy --workspace --all-targets --locked -j 1` | **not completed** — blocked by the shared build-directory lock, see below |

*A compile is not reported as a verified behaviour. Only the gates with an exit
code above are claimed; the last row has no result and is not marked passing.*

**Shared build-cache contention (external blocker).** All Cargo commands in this
repository use the shared `target/` directory. During this session three other
Cargo builds (two `phoenix-verification` builds and `cargo test -p phoenix-bot --lib`)
launched by a different session held `.cargo-build-lock`. The workspace check sat
at `Blocking waiting for file lock on build directory` for 36 minutes and was
stopped without producing a result; the machine had 0.28–0.6 GB free physical RAM
of 5.86 GB. One stalled competing build was stopped with the operator's approval,
but further builds were deliberately left untouched. The workspace-wide check,
test and clippy rows therefore have **no result** and must be re-run on an idle
machine. The crate this change touches is fully green above.

**Workspace-wide formatter baseline is already red.** `cargo fmt --all -- --check`
was run on clean `main` and in this worktree: both exit 1. On `main` rustfmt
reports 63,597 lines of pre-existing diffs, plus parse errors including
`let chains are only allowed in Rust 2024 or later` and four missing module
files (`phoenix-diagnostics/src/tests.rs`, `phoenix-file-search/src/lib_tests.rs`,
`phoenix-file-watcher/src/file_watcher_tests.rs`,
`phoenix-tcp-tunnel/src/diagnostics_tests.rs`). None of that is introduced by
this change. The two Rust files touched here pass
`rustfmt --edition 2021 --check` individually (exit 0).

---

## 4. Still open (not closed by this work)

1. **Authentication is off by default.** Enforcement *and* the browser session
   sign-in flow are now verified (§2), and the stale "no login surface" note in
   `KNOWN_ISSUES.md` was corrected. It was still deliberately **not** switched on
   in the operator's `phoenix.toml`: enabling it changes the access contract for
   every existing unauthenticated caller, requires creating an owner account and
   a `PHOENIX_API_TOKEN` for non-browser clients, and needs a decision on
   `secure_cookies` over plain HTTP. That is an operator decision, not something
   this verification should silently make on a live install.
2. **Fresh-install startup grace** (measurement above): raise
   `service.startup_grace_seconds` for first boot, or make the supervisor wait for
   its first healthy probe rather than a fixed grace.
3. **Graceful shutdown** was not exercised end-to-end; `scripts/smoke-service.ps1`
   covers it but was not run against this candidate.
4. **Supervised restart with a proxy configured** was not re-run end-to-end. The
   unit-level proxy bypass is verified; the full `service run` → kill → restart
   path still needs the rebuilt binary.
5. `/api/graph/stats` answers 501; several parity surfaces remain state-only (see
   `docs/CAPABILITY_LEDGER.md` §7). No background worker drains queued
   `multimodal_request` / `background_job` records.
6. The 20 root-prompt release criteria, the six governed browser scenarios, live
   provider acceptance, backup/restore against a populated datastore, and the
   autonomous-execution evidence gate (`docs/implementation/VERIFIED_AUTONOMOUS_EXECUTION.md`
   in the production-readiness worktree) all remain open.
7. **The fix is not deployed to the operator installation.** All changes live in
   `wt/production-verify-20261104`; the install still runs the prebuilt binary
   from `main`. `phoenix doctor` at the end of this session still reports
   `overall: warn (8 ok, 2 warnings, 0 failed)` — the same auth-off warning and
   "the service is registered but not running" with last exit `exit code 1 after
   156s`. Applying the fix means building `phoenix-cli` from this worktree,
   replacing the binary and running `phoenix service start`.
