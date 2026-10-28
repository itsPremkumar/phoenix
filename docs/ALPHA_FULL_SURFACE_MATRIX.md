# Alpha backend surface: measured coverage

> Generated from code: Alpha's declared route table
> (`alpha/backend/routes.json`, every `[method, path]` the FastAPI app mounts)
> against every axum route registered in `phoenix/crates/phoenix-api/src`.
> Method-aware: `GET /x` and `POST /x` are different rows.

## Totals

- Alpha (method, path) pairs: **958**
- Phoenix registered paths: **1180** (1389 method bindings)
- Covered: **870** (**90.8%**)
- Missing: **88**
  - method gap on a path Phoenix already serves: **7**
  - path not served at all: **81**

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
| `/api/goals` | 6 | 1 |
| `/api/threads` | 4 | 1 |
| `/api/groups` | 4 | 2 |
| `/api/supervision` | 4 | 0 |
| `/api/assistants` | 4 | 0 |
| `/api/projects` | 3 | 1 |
| `/api/capability-mesh` | 3 | 0 |
| `/api/apex` | 3 | 1 |
| `/api/enterprise` | 3 | 0 |
| `/api/skills` | 2 | 1 |
| `/api/rsi` | 2 | 0 |
| `/api/swarms` | 2 | 0 |
| `/api/deliberation` | 2 | 0 |
| `/api/jobs` | 2 | 0 |
| `/api/commands` | 2 | 0 |
| `/api/v1` | 2 | 0 |
| `/api/runs` | 2 | 0 |
| `/api/models` | 1 | 0 |
| `/api/bots` | 1 | 0 |
| `/api/compat` | 1 | 0 |
| `/api/side-effects` | 1 | 0 |
| `/api/checkpoints` | 1 | 0 |
| `/health` | 1 | 0 |
| `/health/ready` | 1 | 0 |

## Backlog: method gaps (path already served)

Adding a method is not automatically correct: each one needs the handler the method
implies (PATCH semantics, DELETE authorization). Listed so the work is explicit.

| Pair | Phoenix already serves |
|---|---|
| `DELETE /api/apex/sessions/{}` | GET |
| `GET /api/threads/{}/runs/{}/artifacts/archive` | POST |
| `POST /api/goals/contracts` | GET |
| `POST /api/groups/{}/runs` | GET |
| `POST /api/groups/by-project/{}` | GET |
| `POST /api/projects/{}/perpetual/goals` | GET |
| `POST /api/skills/tiers/quarantine` | GET |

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

### `/api/goals` (5)

- `GET /api/goals/contracts/{}` → Alpha `/api/goals/contracts/{contract_id}`
- `POST /api/goals/contracts/{}/plans` → Alpha `/api/goals/contracts/{contract_id}/plans`
- `POST /api/goals/contracts/{}/plans/{}/approve` → Alpha `/api/goals/contracts/{contract_id}/plans/{version}/approve`
- `POST /api/goals/contracts/{}/attempts` → Alpha `/api/goals/contracts/{contract_id}/attempts`
- `POST /api/goals/contracts/{}/attempts/{}/transition` → Alpha `/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition`

### `/api/supervision` (4)

- `POST /api/supervision/heartbeat` → Alpha `/api/supervision/heartbeat`
- `GET /api/supervision/observation` → Alpha `/api/supervision/observation`
- `POST /api/supervision/recover` → Alpha `/api/supervision/recover`
- `POST /api/supervision/adopt` → Alpha `/api/supervision/adopt`

### `/api/assistants` (4)

- `POST /api/assistants/search` → Alpha `/api/assistants/search`
- `GET /api/assistants/{}` → Alpha `/api/assistants/{assistant_id}`
- `GET /api/assistants/{}/graph` → Alpha `/api/assistants/{assistant_id}/graph`
- `GET /api/assistants/{}/schemas` → Alpha `/api/assistants/{assistant_id}/schemas`

### `/api/threads` (3)

- `POST /api/threads/{}/browser/navigate` → Alpha `/api/threads/{thread_id}/browser/navigate`
- `POST /api/threads/{}/runs/regenerate/prepare` → Alpha `/api/threads/{thread_id}/runs/regenerate/prepare`
- `POST /api/threads/{}/runs/edit-regenerate/prepare` → Alpha `/api/threads/{thread_id}/runs/edit-regenerate/prepare`

### `/api/capability-mesh` (3)

- `POST /api/capability-mesh/route` → Alpha `/api/capability-mesh/route`
- `POST /api/capability-mesh/team` → Alpha `/api/capability-mesh/team`
- `POST /api/capability-mesh/compose` → Alpha `/api/capability-mesh/compose`

### `/api/enterprise` (3)

- `GET /api/enterprise/csuite` → Alpha `/api/enterprise/csuite`
- `POST /api/enterprise/departments` → Alpha `/api/enterprise/departments`
- `GET /api/enterprise/discovery` → Alpha `/api/enterprise/discovery`

### `/api/projects` (2)

- `GET /api/projects/{}/avo/lineage` → Alpha `/api/projects/{project_id}/avo/lineage`
- `GET /api/projects/{}/rsi/status` → Alpha `/api/projects/{project_id}/rsi/status`

### `/api/groups` (2)

- `POST /api/groups/{}/merge` → Alpha `/api/groups/{name}/merge`
- `GET /api/groups/{}/runs/{}` → Alpha `/api/groups/{name}/runs/{run_id}`

### `/api/rsi` (2)

- `GET /api/rsi/predictive/status` → Alpha `/api/rsi/predictive/status`
- `GET /api/rsi/predictive/calibration` → Alpha `/api/rsi/predictive/calibration`

### `/api/swarms` (2)

- `GET /api/swarms/{}/tasks/{}` → Alpha `/api/swarms/{swarm_id}/tasks/{task_id}`
- `POST /api/swarms/{}/run-async` → Alpha `/api/swarms/{swarm_id}/run-async`

### `/api/deliberation` (2)

- `POST /api/deliberation/evaluate` → Alpha `/api/deliberation/evaluate`
- `POST /api/deliberation/run` → Alpha `/api/deliberation/run`

### `/api/jobs` (2)

- `GET /api/jobs/{}` → Alpha `/api/jobs/{job_id}`
- `GET /api/jobs/{}/logs` → Alpha `/api/jobs/{job_id}/logs`

### `/api/apex` (2)

- `GET /api/apex/sessions/{}/events` → Alpha `/api/apex/sessions/{session_id}/events`
- `POST /api/apex/sessions/{}/state` → Alpha `/api/apex/sessions/{session_id}/state`

### `/api/commands` (2)

- `POST /api/commands/phase-transition` → Alpha `/api/commands/phase-transition`
- `GET /api/commands/lifecycle-rules` → Alpha `/api/commands/lifecycle-rules`

### `/api/v1` (2)

- `GET /api/v1/auth/oauth/{}` → Alpha `/api/v1/auth/oauth/{provider}`
- `GET /api/v1/auth/callback/{}` → Alpha `/api/v1/auth/callback/{provider}`

### `/api/runs` (2)

- `POST /api/runs/stream` → Alpha `/api/runs/stream`
- `POST /api/runs/wait` → Alpha `/api/runs/wait`

### `/api/models` (1)

- `GET /api/models/free/catalog` → Alpha `/api/models/free/catalog`

### `/api/bots` (1)

- `POST /api/bots/{}/claim` → Alpha `/api/bots/{name}/claim`

### `/api/compat` (1)

- `POST /api/compat/openai/chat/completions` → Alpha `/api/compat/openai/chat/completions`

### `/api/side-effects` (1)

- `GET /api/side-effects/{}` → Alpha `/api/side-effects/{tool_call_id}`

### `/api/checkpoints` (1)

- `POST /api/checkpoints/{}/rollback` → Alpha `/api/checkpoints/{checkpoint_id}/rollback`

### `/api/skills` (1)

- `POST /api/skills/workshop/distill` → Alpha `/api/skills/workshop/distill`

### `/health` (1)

- `GET /health` → Alpha `/health`

### `/health/ready` (1)

- `GET /health/ready` → Alpha `/health/ready`

## Regenerating

```powershell
node tools/diff-full-surface.mjs '<alpha>\backend\routes.json' '<phoenix>\crates\phoenix-api\src' full-surface-diff.json
node tools/generate-full-surface-doc.mjs full-surface-diff.json docs/ALPHA_FULL_SURFACE_MATRIX.md
```
