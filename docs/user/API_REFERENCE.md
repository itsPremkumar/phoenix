# API reference

Phoenix exposes a local HTTP API (Axum 0.8) with SSE and WebSocket endpoints.
There is **no OpenAPI specification** in the repository; this page documents
the conventions and the main families. Route names are verified against the
router source; the surface is large (1,346 unique host paths), so treat
`phoenix-api-*/src` as the authoritative list.

> **Config sources:** default host/port come from
> [`config/endpoints.json`](../../config/endpoints.json); the product version
> comes from [`config/versions.json`](../../config/versions.json). Examples below
> reflect those files.

## Base URL and auth

- Default: the `phoenix` endpoint from [`config/endpoints.json`](../../config/endpoints.json), with the `/api` prefix.
- Authentication: `Authorization: Bearer <token>` or an HttpOnly session
  cookie. Cookie-authenticated mutations require a valid Origin.
- Authorization: RBAC permissions plus per-resource ownership.
- Unauthenticated requests to unknown `/api/*` paths return 401.
- The web shell (`/`, `/assets/*`) is unauthenticated and contains no operator
  data.

## Error shapes

Two JSON shapes exist (intentional legacy split):

```json
{ "detail": "message" }
```

```json
{ "error": "message" }
```

Every response carries or echoes `x-request-id` for correlation.

## Health

```http
GET /api/health
```

Returns `{"status":"ok","version":"<phoenix version from config/versions.json>"}` when healthy (for example `0.1.0` when `config/versions.json` sets `phoenix` to `0.1.0`).

## Agent and thread endpoints (examples)

```http
POST /api/threads/{thread_id}/runs/stream   # SSE stream of agent events
POST /api/threads/{thread_id}/runs          # 202 + events_url
POST /api/threads/{thread_id}/runs/wait     # blocking turn
GET  /api/runs/{run_id}/events/stream       # replay persisted events
```

Tool approvals and run resume are exposed under the approvals/runs families
(`/api/approvals`, `/api/runs`).

## Route families (selected, with registration counts in the host layer)

| Prefix | Count | Prefix | Count |
|---|---|---|---|
| `/api/memory` | 83 | `/api/models` | 16 |
| `/api/groups` | 75 | `/api/scheduled-tasks` | 15 |
| `/api/bots` | 73 | `/api/v1` | 15 |
| `/api/threads` | 73 | `/api/mods` | 15 |
| `/api/projects` | 73 | `/api/ops` | 14 |
| `/api/workflows` | 46 | `/api/arena` | 13 |
| `/api/apex` | 43 | `/api/capability-mesh` | 13 |
| `/api/swarms` | 39 | `/api/multimodal` | 10 |
| `/api/skills` | 37 | `/api/recipes` | 10 |
| `/api/companies` | 34 | `/api/missions` | 9 |
| `/api/enterprise` | 30 | `/api/autonomy` | 9 |
| `/api/company` | 29 | `/api/approvals` | 8 |
| `/api/peer-network` | 28 | `/api/graph` | 8 |
| `/api/evolution` | 28 | `/api/mcp` | 7 |
| `/api/control` | 28 | `/api/automations` | 7 |
| `/api/completion` | 27 | `/api/cron` | 7 |
| `/api/goals` | 26 | `/api/sessions` | 7 |
| `/api/intelligence` | 24 | `/api/admin` | 5 |

Also: `/api/config/models` and `/api/config/models/reload`,
`/api/models/providers/quota-claims`, `/api/plugins/<plugin-id>/...`,
`/api/durable/*`, `/v1/*` (OpenAI Assistants-compatible subset),
`/.well-known/*`.

## Streaming and WebSockets

- SSE: run streams, live collaboration, memory search, browser responses,
  company workforce streams.
- WebSocket upgrades: browser stream
  (`/api/threads/{thread_id}/browser/stream`), voice
  (`/api/multimodal/voice`, `/api/multimodal/voice/session`), peer network
  (`/api/peer-network/ws`).

## Plugin-contributed routes

Plugins contribute routers only under `/api/plugins/<plugin-id>/…`; the host
validates ids and namespaces before mounting them.

## Middleware stack

Request correlation (`x-request-id`) → catch-panic → CORS → security headers →
state → auth → route handlers, with static SPA fallback and the
unauthenticated-API 401 guard.

## Versioning

`/v1/*` is the compatibility surface (OpenAI Assistants-style subset). Most
Phoenix-specific routes are unversioned under `/api` and may evolve; pin to the
release you run.

## Testing the API

The Playwright E2E harness and the Rust integration tests under
`crates/hosts/phoenix-api/tests` exercise the composed router against the
isolated runtime.

## Related documentation

- [`../architecture/DATA_FLOW.md`](../architecture/DATA_FLOW.md)
- [`CLI_REFERENCE.md`](CLI_REFERENCE.md)
- [`../development/TESTING.md`](../development/TESTING.md)
