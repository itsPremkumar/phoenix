# Alpha backend surface: measured coverage

> Generated from code: Alpha's declared route table
> (`alpha/backend/routes.json`, every `[method, path]` the FastAPI app mounts)
> against every axum route registered in `phoenix/crates/hosts/phoenix-api/src`.
> Method-aware: `GET /x` and `POST /x` are different rows.

## Totals

- Alpha (method, path) pairs: **958**
- Phoenix registered paths: **1231** (1447 method bindings)
- Covered: **927** (**96.8%**)
- Missing: **31**
  - method gap on a path Phoenix already serves: **0**
  - path not served at all: **31**

## What coverage means here

`present` means Phoenix binds the same HTTP method on the same normalized path.
It is a routing fact, not a behavioural one: a covered route may still return a
different JSON shape than Alpha's Pydantic model. Behavioural verification is
tracked in `ALPHA_PARITY_VERIFICATION.md`.

`/api/gateway/*` entries are Alpha's double-mounts of the same handlers that are
also mounted under `/api/*` (for example `/api/gateway/api/commands` mirrors
`/api/commands`). They are aliases of existing capability, not extra capability, and
are listed as such rather than implemented twice.

## Missing by area

| Area | Missing | of which method gaps |
|---|---|---|
| `/api/gateway` | 31 | 0 |

## Backlog: method gaps (path already served)

Adding a method is not automatically correct: each one needs the handler the method
implies (PATCH semantics, DELETE authorization). Listed so the work is explicit.

| Pair | Phoenix already serves |
|---|---|

## Backlog: paths not served

### `/api/gateway` (31)

- `GET /api/gateway/enterprise/hierarchy` → Alpha `/api/gateway/enterprise/hierarchy`
- `GET /api/gateway/enterprise/csuite` → Alpha `/api/gateway/enterprise/csuite`
- `POST /api/gateway/enterprise/departments` → Alpha `/api/gateway/enterprise/departments`
- `GET /api/gateway/enterprise/rfcs` → Alpha `/api/gateway/enterprise/rfcs`
- `POST /api/gateway/enterprise/rfcs` → Alpha `/api/gateway/enterprise/rfcs`
- `GET /api/gateway/enterprise/rfcs/{}` → Alpha `/api/gateway/enterprise/rfcs/{rfc_id}`
- `POST /api/gateway/enterprise/rfcs/{}/review` → Alpha `/api/gateway/enterprise/rfcs/{rfc_id}/review`
- `POST /api/gateway/enterprise/rfcs/{}/debate` → Alpha `/api/gateway/enterprise/rfcs/{rfc_id}/debate`
- `POST /api/gateway/enterprise/rfcs/{}/gate` → Alpha `/api/gateway/enterprise/rfcs/{rfc_id}/gate`
- `GET /api/gateway/enterprise/missions/pipeline` → Alpha `/api/gateway/enterprise/missions/pipeline`
- `POST /api/gateway/enterprise/missions/decompose` → Alpha `/api/gateway/enterprise/missions/decompose`
- `POST /api/gateway/enterprise/sprints/compile` → Alpha `/api/gateway/enterprise/sprints/compile`
- `POST /api/gateway/enterprise/sprints/{}/step` → Alpha `/api/gateway/enterprise/sprints/{sprint_id}/step`
- `GET /api/gateway/enterprise/treasury` → Alpha `/api/gateway/enterprise/treasury`
- `POST /api/gateway/enterprise/treasury/allocate` → Alpha `/api/gateway/enterprise/treasury/allocate`
- `POST /api/gateway/enterprise/treasury/reset-breaker` → Alpha `/api/gateway/enterprise/treasury/reset-breaker`
- `GET /api/gateway/enterprise/council/releases` → Alpha `/api/gateway/enterprise/council/releases`
- `POST /api/gateway/enterprise/council/stage` → Alpha `/api/gateway/enterprise/council/stage`
- `POST /api/gateway/enterprise/council/releases/{}/benchmark` → Alpha `/api/gateway/enterprise/council/releases/{release_id}/benchmark`
- `POST /api/gateway/enterprise/council/releases/{}/sign` → Alpha `/api/gateway/enterprise/council/releases/{release_id}/sign`
- `POST /api/gateway/enterprise/council/releases/{}/promote` → Alpha `/api/gateway/enterprise/council/releases/{release_id}/promote`
- `GET /api/gateway/enterprise/discovery` → Alpha `/api/gateway/enterprise/discovery`
- `POST /api/gateway/enterprise/heartbeat` → Alpha `/api/gateway/enterprise/heartbeat`
- `GET /api/gateway/enterprise/telemetry` → Alpha `/api/gateway/enterprise/telemetry`
- `GET /api/gateway/api/commands` → Alpha `/api/gateway/api/commands`
- `GET /api/gateway/api/commands/categories` → Alpha `/api/gateway/api/commands/categories`
- `GET /api/gateway/api/commands/search` → Alpha `/api/gateway/api/commands/search`
- `POST /api/gateway/api/commands/execute` → Alpha `/api/gateway/api/commands/execute`
- `POST /api/gateway/api/commands/auto-trigger` → Alpha `/api/gateway/api/commands/auto-trigger`
- `POST /api/gateway/api/commands/phase-transition` → Alpha `/api/gateway/api/commands/phase-transition`
- `GET /api/gateway/api/commands/lifecycle-rules` → Alpha `/api/gateway/api/commands/lifecycle-rules`

## Regenerating

```powershell
node tools/diff-full-surface.mjs '<alpha>\backend\routes.json' '<phoenix>\crates\hosts\phoenix-api\src' full-surface-diff.json
node tools/generate-full-surface-doc.mjs full-surface-diff.json docs/ALPHA_FULL_SURFACE_MATRIX.md
```
