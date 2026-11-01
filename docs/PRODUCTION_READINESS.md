# Production readiness checklist (frontend + runtime)

## Build & deploy
- [ ] `scripts/build-production.ps1 -Release` succeeds on a clean checkout
- [ ] `Dockerfile.production` builds and runs (`docker build -f Dockerfile.production .`)
- [ ] Single binary serves UI at `/` and API at `/api/*` (same origin, no CORS)
- [ ] `PHOENIX_FRONTEND_DIR` override works for custom asset locations
- [ ] `PHOENIX_API_URL` / `PHOENIX_API_TOKEN` set in production environment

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
- [ ] All 196 `*.test.mjs` suites pass under `node --test`
- [ ] Playwright e2e updated for Vite dev server (currently targets Next)
- [ ] Bundle size review (index chunk ~1.3 MB; consider code-splitting)

## Backend (Rust)
- [x] Axum serves static dist/ with SPA fallback
- [ ] Health/readiness probes verified (`/api/health`, `/api/ready`)
- [ ] Graceful shutdown tested
- [ ] SurrealDB backup/restore documented
- [ ] Rate limiting / request size limits reviewed

## Tauri (desktop) — NOT started
- [ ] Install `@tauri-apps/cli` (npm, prebuilt)
- [ ] `tauri init` + `src-tauri/` scaffold
- [ ] Embed Axum runtime (in-process or sidecar)
- [ ] Webview cookie/CORS verification
- [ ] Windows installer + code signing
- [ ] Auto-updater configured

## Type safety
- [ ] Add `utoipa` to `phoenix-api`, emit OpenAPI spec
- [ ] Generate TS types via `openapi-typescript`; replace hand-written `types/*.ts`
- [ ] Remove remaining `any` annotations in ChatView (4 sites)

## Observability
- [ ] Structured logging verified in production
- [ ] Error reporting wired (console + backend)
- [ ] Performance baseline recorded

## Remaining from migration
- [ ] Remove Next.js entirely (done: dependency removed, next-specific files deleted)
- [ ] Migrate surfaces to TanStack Query (incremental)
- [ ] Split `lib/` into transport/domain/view
- [ ] Remove `lib/phoenix/proxy.ts` server-only code once fully client-side (relay still reused)