# ADR-007: The browser frontend is React + TypeScript against the Rust API

- Status: **superseded** (2026-10-30) — the React application this ADR scoped in `apps/web`
  has been retired. The Next.js application in `apps/frontend` is now the only browser
  frontend, and the runtime serves no HTML: `GET /` redirects to it. The reasoning below is
  kept as the record of why a real React frontend was adopted at all; the "Decision" section's
  `apps/web-ui/` path and "the Rust binary serves the built assets" are no longer true.
- Date: 2026-10-19
- Scope: `apps/web` (historical)

## Context

Alpha's frontend is a Next.js / React / TypeScript application. Phoenix currently serves a
single 43 KB static `index.html` with hand-written JavaScript that drives the API.

The port plan's scope is the **backend**. However, a backend that can only be exercised by
`curl` is not a finished product, and Alpha's UI is the reference for the flows Phoenix has to
support.

## Decision

The browser frontend is rebuilt as a React + TypeScript application against the stable Phoenix
API.

- The application lives in `apps/web-ui/` and is built by Vite.
- The Rust binary serves the built assets.
- Alpha's component logic is reused where it ports cleanly; the data layer is rewritten
  against Phoenix's API and event stream.
- The Rust backend remains the authority. The frontend never computes state the backend
  owns.

## Consequences

- The static `index.html` becomes a fallback diagnostic view, not the product.
- The frontend work is scoped to the API surface Phoenix has actually implemented, not to
  Alpha's full UI. A screen is built when the API behind it is stable.
- The backend can be developed and tested without the frontend, and the frontend can be
  developed against a stable contract. Neither blocks the other.
- Because the backend must come first, the frontend phase is late in the port plan. That is
  a deliberate trade: a UI over a moving API is rework.
