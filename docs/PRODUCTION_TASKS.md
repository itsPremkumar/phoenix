# Phoenix production-readiness tasks

## Completed
- [x] Migrate frontend from Next.js to Vite + React
- [x] Remove Next.js entirely (dependency, config, files)
- [x] Client-side contract relay (phoenixFetch)
- [x] Axum serves Vite dist/ with SPA fallback
- [x] Security headers middleware
- [x] TanStack Query foundation (QueryClientProvider)
- [x] ErrorBoundary with reset-on-view-change
- [x] Production build script (scripts/build-production.ps1)
- [x] Dockerfile.production (multi-stage)
- [x] .gitignore (comprehensive)
- [x] All 2976 tests passing
- [x] Full workspace compiles (100+ crates, exit 0)
- [x] Tauri 2 scaffold (src-tauri/)
- [x] Production readiness checklist (docs/PRODUCTION_READINESS.md)

## In progress
- [ ] Migrate surfaces to TanStack Query (pattern: memory.ts first)
- [ ] Split lib/ into transport/domain/view boundaries
- [ ] Remove lib/phoenix/proxy.ts server-only code (fully client-side)

## Blocked (needs network)
- [ ] Tauri desktop build (needs MSVC toolchain / Visual Studio Build Tools)
- [ ] OpenAPI type generation (needs utoipa crate + annotations)

## Pending (needs infrastructure)
- [ ] E2E harness (Playwright → tauri-driver for desktop)
- [ ] HSTS + CSP headers (needs HTTPS termination)
- [ ] TanStack Query adoption across all 153 lib files

## Verification
- cargo build --workspace: PASS
- vite build: PASS
- tsc --noEmit: PASS (0 errors)
- node --test: 2976 pass, 0 fail