# Production readiness checklist (frontend + runtime)

**Not fully production-ready.** The verified core browser slice and packaging
work are recorded in [the 2026-11-01 milestone](implementation/PRODUCTION_BROWSER_PACKAGING_MILESTONE.md).
Historical counts/checks are not certification of the final release candidate.

## Build & deploy
- [ ] `scripts/build-production.ps1 -Release` succeeds on a clean checkout
- [ ] `Dockerfile.production` builds and runs (`docker build -f Dockerfile.production .`)
- [ ] Single binary serves UI at `/` and API at `/api/*` (same origin, no CORS)
- [ ] `PHOENIX_FRONTEND_DIR` override works for custom asset locations
- [ ] Deployment configuration verified: same-origin browser session cookies; `PHOENIX_API_URL` / `PHOENIX_API_TOKEN` are Node/native settings, never `VITE_*` credentials

## Security
- [x] Security headers on every response (X-Content-Type-Options, X-Frame-Options, Referrer-Policy, Permissions-Policy)
- [ ] HSTS enabled when behind HTTPS (currently skipped for local HTTP)
- [ ] Content-Security-Policy tuned for the Vite bundle (script-src 'self')
- [ ] Auth: machine token or session cookie required in production
- [ ] Secrets never logged; redaction verified
- [ ] SurrealDB not reachable from browser (only via Rust)

## Frontend
- [x] Vite build succeeds with 0 type errors
- [x] ErrorBoundary wraps the app (no white-screen on component failure)
- [x] TanStack Query provider wired (incremental migration of surfaces)
- [x] Complete frontend unit discovery passes at the recorded snapshot: 3,078 tests, no failures/skips, including nested/extra suites
- [x] Re-run at the 2026-11-04 snapshot: 3,123 tests pass, 0 failures/skips/todo across all 186 `*.test.mjs`; `tsc --noEmit` exits 0
- [x] Isolated Playwright fixture exercises the Vite assets served by Axum: five core browser cases passed
- [ ] Bundle size review (index chunk ~1.3 MB; consider code-splitting)

## Backend (Rust)
- [x] Axum serves static dist/ with SPA fallback
- [x] Health/readiness probes verified (`/api/health`, `/api/ready`, `/api/live`) — see [the 2026-11-04 runtime verification](implementation/VERIFIED_RUNTIME_20261104.md)
- [ ] Graceful shutdown tested
- [ ] SurrealDB backup/restore documented
- [ ] Rate limiting / request size limits reviewed

## Tauri (desktop) — scaffold present, runtime/delivery unverified
- [ ] Install `@tauri-apps/cli` (npm, prebuilt)
- [x] `src-tauri/` scaffold exists (source only, not desktop acceptance)
- [ ] Embed Axum runtime (in-process or sidecar)
- [ ] Webview cookie/CORS verification
- [ ] Windows installer + code signing
- [ ] Auto-updater configured

## Type safety
- [ ] Add `utoipa` to `phoenix-api`, emit OpenAPI spec
- [ ] Generate TS types via `openapi-typescript`; replace hand-written `types/*.ts`
- [ ] Audit unsafe casts and manually maintained DTOs against the server contracts

## Observability
- [ ] Structured logging verified in production
- [ ] Error reporting wired (console + backend)
- [ ] Performance baseline recorded

## Remaining from migration
- [ ] Remove Next.js entirely (done: dependency removed, next-specific files deleted)
- [ ] Migrate surfaces to TanStack Query (incremental)
- [ ] Split `lib/` into transport/domain/view
- [ ] Retire compatibility transforms only after native contract parity; `lib/phoenix/proxy.ts` is now a shared browser/Node implementation and must not be deleted merely as obsolete server code

## 2026-11-04 runtime verification (bounded, not release certification)

Exact commands, outputs and disposable fixtures are recorded in
[VERIFIED_RUNTIME_20261104.md](implementation/VERIFIED_RUNTIME_20261104.md).
A compiling build is not a verified behaviour; the items below are the ones
actually exercised.

- [x] **Fixed:** on machines with `HTTP_PROXY` set, the always-on supervisor
  restarted a healthy server because `HealthProbe::new` sent loopback readiness
  checks through the environment proxy. The probe now bypasses proxies, and a
  regression test with a stand-in proxy proves it is never contacted.
- [x] Live isolated instance: `/api/health`, `/api/ready`, `/api/live`, `/` and
  nine further `/api/*` routes answer 200; unserved paths give a distinguishable
  404/405; an unimplemented graph capability answers 501.
- [x] Auth enforcement verified with `[auth] enabled = true`: unauthenticated
  `/api/*` → 401, service token → 200, wrong token → 401; readiness/liveness stay
  open so the supervisor can probe without a rotating secret.
- [x] Browser session sign-in verified end-to-end at the HTTP layer with
  `[auth] enabled = true`: owner initialize → cookie login → authenticated
  `/api/*` reads → CSRF-guarded logout → `401`. The stale "no login surface" note
  in `KNOWN_ISSUES.md` was corrected. A real-browser sign-in E2E remains open.
- [ ] Authentication is still **off by default** and was deliberately not switched
  on in the operator's config: enabling it changes the access contract for every
  existing unauthenticated caller and requires an owner account, a machine token
  for non-browser clients and a `secure_cookies` decision over plain HTTP. Keep
  the "Auth: machine token or session cookie required in production" box above
  open until that operator decision is made and a rendered browser sign-in is
  tested.
- [ ] Fresh-install cold start measured at ~87 s against a 30 s shipped default
  `service.startup_grace_seconds` (the operator config overrides it to 60 s), so a
  first boot on shipped defaults can be restarted once before the server answers.
- [ ] Graceful shutdown, supervised restart against the rebuilt binary, live
  provider acceptance, backup/restore on a populated datastore, the six governed
  browser scenarios and the 20 root-prompt release criteria remain open.
- [ ] Workspace-wide `cargo check` / `cargo test` / `cargo clippy` were **not
  completed**: other sessions held the shared `target/` build lock for the whole
  verification window. The changed crate's tests and formatting pass; see the
  verification doc for exact results and re-run commands.
- [ ] This fix is **not deployed**. The running install still uses the prebuilt
  `main` binary, and `phoenix doctor` still reports the always-on service as
  registered but not running (last exit `exit code 1 after 156s`).

## Autonomous execution — current follow-on gate

See [verified autonomous execution](implementation/VERIFIED_AUTONOMOUS_EXECUTION.md).
The earlier browser and packaging cases do not certify governed ticket work.

- [x] The worker has a fail-closed host evidence gate. If no trusted verifier is
  configured, it parks the ticket before calling the executor; unverified
  progress and positive feedback are not accepted. This is gate behavior, not a
  working evidence provider.
- [x] The server currently selects `RequiredTicketReportVerifier`, so autonomous
  Kanban execution is intentionally blocked until a durable, owner-scoped
  verification provider is implemented and configured.
- [ ] Bind board/card/attempt/run identities to authorized assignments and use
  the existing lease, budgets, approval, cancellation, and durable run journal.
- [ ] Add native acceptance collectors that verify actual artifacts or test
  receipts; model prose and a completed run cannot certify success.
- [ ] Run the six governed browser scenarios and apply the same evidence gate to
  other autonomous workers.
