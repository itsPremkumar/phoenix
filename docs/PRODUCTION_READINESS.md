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
- [x] Isolated Playwright fixture exercises the Vite assets served by Axum: five core browser cases passed
- [ ] Bundle size review (index chunk ~1.3 MB; consider code-splitting)

## Backend (Rust)
- [x] Axum serves static dist/ with SPA fallback
- [ ] Health/readiness probes verified (`/api/health`, `/api/ready`)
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

## Autonomous execution — current follow-on gate

See [verified autonomous execution](implementation/VERIFIED_AUTONOMOUS_EXECUTION.md).
The original five browser cases above do not certify these paths.

- [x] Gate unit semantics at this worktree snapshot: 13 `phoenix-bot` tests passed, including evidence-write failure and preservation of unknown progress; native executor/provider acceptance is not implied

- [ ] Verify the new production Kanban report gate: no executor/model call without a configured trusted verifier; no positive feedback or fabricated progress from an unverified draft
- [ ] Bind real, owner-scoped ticket/board/attempt/run identities before execution, with the existing task lease, budgets, approval and cancellation machinery
- [ ] Configure native acceptance collectors and validate actual artifacts/test receipts, rather than treating a `completed` run or model summary as proof
- [ ] Rerun the six subsequent governed browser scenarios against the frozen candidate: approved writes, refused writes, selected-model continuation, provider cancellation, crash/no-replay recovery, and live role revocation
- [ ] Apply the same evidence discipline to the other autonomous/assignment/capability workers; the Kanban gate is not certification of all workers
