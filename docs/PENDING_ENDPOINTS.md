# Pending Alpha backend endpoints

Generated from `alpha/backend/routes.json` against `phoenix/crates/phoenix-api/src`.

| Metric | Count |
|---|---|
| Alpha (method, path) pairs | 958 |
| Covered | 870 (90.8%) |
| **Pending** | **88** |
| — method gap on a path Phoenix already serves | 7 |
| — path not served at all | 81 |
| — of those, `/api/gateway/*` double-mount aliases | 31 |

Legend: `[method]` = path exists, this HTTP method does not (the methods Phoenix
already serves are listed in parentheses). `[path]` = no route for the path.
`[alias]` = Alpha double-mount of a handler that also exists under `/api/*`.

## Pending by area

| Area | Pending | method gaps | unserved paths |
|---|---|---|---|
| `/api/gateway` | 31 | 0 | 31 |
| `/api/goals` | 6 | 1 | 5 |
| `/api/assistants` | 4 | 0 | 4 |
| `/api/groups` | 4 | 2 | 2 |
| `/api/supervision` | 4 | 0 | 4 |
| `/api/threads` | 4 | 1 | 3 |
| `/api/apex` | 3 | 1 | 2 |
| `/api/capability-mesh` | 3 | 0 | 3 |
| `/api/enterprise` | 3 | 0 | 3 |
| `/api/projects` | 3 | 1 | 2 |
| `/api/commands` | 2 | 0 | 2 |
| `/api/deliberation` | 2 | 0 | 2 |
| `/api/jobs` | 2 | 0 | 2 |
| `/api/rsi` | 2 | 0 | 2 |
| `/api/runs` | 2 | 0 | 2 |
| `/api/skills` | 2 | 1 | 1 |
| `/api/swarms` | 2 | 0 | 2 |
| `/api/v1` | 2 | 0 | 2 |
| `/api/bots` | 1 | 0 | 1 |
| `/api/checkpoints` | 1 | 0 | 1 |
| `/api/compat` | 1 | 0 | 1 |
| `/api/models` | 1 | 0 | 1 |
| `/api/side-effects` | 1 | 0 | 1 |
| `/health` | 1 | 0 | 1 |
| `/health/ready` | 1 | 0 | 1 |

## Full list

### `/api/gateway` — 31 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/gateway/api/commands` | [alias] | mirror of `/api/commands` |
| 2 | `POST /api/gateway/api/commands/auto-trigger` | [alias] | mirror of `/api/commands/auto-trigger` |
| 3 | `GET /api/gateway/api/commands/categories` | [alias] | mirror of `/api/commands/categories` |
| 4 | `POST /api/gateway/api/commands/execute` | [alias] | mirror of `/api/commands/execute` |
| 5 | `GET /api/gateway/api/commands/lifecycle-rules` | [alias] | mirror of `/api/commands/lifecycle-rules` |
| 6 | `POST /api/gateway/api/commands/phase-transition` | [alias] | mirror of `/api/commands/phase-transition` |
| 7 | `GET /api/gateway/api/commands/search` | [alias] | mirror of `/api/commands/search` |
| 8 | `GET /api/gateway/enterprise/council/releases` | [alias] | mirror of `/enterprise/council/releases` |
| 9 | `POST /api/gateway/enterprise/council/releases/{}/benchmark` | [alias] | mirror of `/enterprise/council/releases/{}/benchmark` |
| 10 | `POST /api/gateway/enterprise/council/releases/{}/promote` | [alias] | mirror of `/enterprise/council/releases/{}/promote` |
| 11 | `POST /api/gateway/enterprise/council/releases/{}/sign` | [alias] | mirror of `/enterprise/council/releases/{}/sign` |
| 12 | `POST /api/gateway/enterprise/council/stage` | [alias] | mirror of `/enterprise/council/stage` |
| 13 | `GET /api/gateway/enterprise/csuite` | [alias] | mirror of `/enterprise/csuite` |
| 14 | `POST /api/gateway/enterprise/departments` | [alias] | mirror of `/enterprise/departments` |
| 15 | `GET /api/gateway/enterprise/discovery` | [alias] | mirror of `/enterprise/discovery` |
| 16 | `POST /api/gateway/enterprise/heartbeat` | [alias] | mirror of `/enterprise/heartbeat` |
| 17 | `GET /api/gateway/enterprise/hierarchy` | [alias] | mirror of `/enterprise/hierarchy` |
| 18 | `POST /api/gateway/enterprise/missions/decompose` | [alias] | mirror of `/enterprise/missions/decompose` |
| 19 | `GET /api/gateway/enterprise/missions/pipeline` | [alias] | mirror of `/enterprise/missions/pipeline` |
| 20 | `GET /api/gateway/enterprise/rfcs` | [alias] | mirror of `/enterprise/rfcs` |
| 21 | `POST /api/gateway/enterprise/rfcs` | [alias] | mirror of `/enterprise/rfcs` |
| 22 | `GET /api/gateway/enterprise/rfcs/{}` | [alias] | mirror of `/enterprise/rfcs/{}` |
| 23 | `POST /api/gateway/enterprise/rfcs/{}/debate` | [alias] | mirror of `/enterprise/rfcs/{}/debate` |
| 24 | `POST /api/gateway/enterprise/rfcs/{}/gate` | [alias] | mirror of `/enterprise/rfcs/{}/gate` |
| 25 | `POST /api/gateway/enterprise/rfcs/{}/review` | [alias] | mirror of `/enterprise/rfcs/{}/review` |
| 26 | `POST /api/gateway/enterprise/sprints/{}/step` | [alias] | mirror of `/enterprise/sprints/{}/step` |
| 27 | `POST /api/gateway/enterprise/sprints/compile` | [alias] | mirror of `/enterprise/sprints/compile` |
| 28 | `GET /api/gateway/enterprise/telemetry` | [alias] | mirror of `/enterprise/telemetry` |
| 29 | `GET /api/gateway/enterprise/treasury` | [alias] | mirror of `/enterprise/treasury` |
| 30 | `POST /api/gateway/enterprise/treasury/allocate` | [alias] | mirror of `/enterprise/treasury/allocate` |
| 31 | `POST /api/gateway/enterprise/treasury/reset-breaker` | [alias] | mirror of `/enterprise/treasury/reset-breaker` |

### `/api/goals` — 6 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/goals/contracts` | [method] | serves GET |
| 2 | `GET /api/goals/contracts/{}` | [path] | Alpha: `/api/goals/contracts/{contract_id}` |
| 3 | `POST /api/goals/contracts/{}/attempts` | [path] | Alpha: `/api/goals/contracts/{contract_id}/attempts` |
| 4 | `POST /api/goals/contracts/{}/attempts/{}/transition` | [path] | Alpha: `/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition` |
| 5 | `POST /api/goals/contracts/{}/plans` | [path] | Alpha: `/api/goals/contracts/{contract_id}/plans` |
| 6 | `POST /api/goals/contracts/{}/plans/{}/approve` | [path] | Alpha: `/api/goals/contracts/{contract_id}/plans/{version}/approve` |

### `/api/assistants` — 4 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/assistants/{}` | [path] | Alpha: `/api/assistants/{assistant_id}` |
| 2 | `GET /api/assistants/{}/graph` | [path] | Alpha: `/api/assistants/{assistant_id}/graph` |
| 3 | `GET /api/assistants/{}/schemas` | [path] | Alpha: `/api/assistants/{assistant_id}/schemas` |
| 4 | `POST /api/assistants/search` | [path] | Alpha: `/api/assistants/search` |

### `/api/groups` — 4 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/groups/{}/merge` | [path] | Alpha: `/api/groups/{name}/merge` |
| 2 | `POST /api/groups/{}/runs` | [method] | serves GET |
| 3 | `GET /api/groups/{}/runs/{}` | [path] | Alpha: `/api/groups/{name}/runs/{run_id}` |
| 4 | `POST /api/groups/by-project/{}` | [method] | serves GET |

### `/api/supervision` — 4 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/supervision/adopt` | [path] | Alpha: `/api/supervision/adopt` |
| 2 | `POST /api/supervision/heartbeat` | [path] | Alpha: `/api/supervision/heartbeat` |
| 3 | `GET /api/supervision/observation` | [path] | Alpha: `/api/supervision/observation` |
| 4 | `POST /api/supervision/recover` | [path] | Alpha: `/api/supervision/recover` |

### `/api/threads` — 4 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/threads/{}/browser/navigate` | [path] | Alpha: `/api/threads/{thread_id}/browser/navigate` |
| 2 | `GET /api/threads/{}/runs/{}/artifacts/archive` | [method] | serves POST |
| 3 | `POST /api/threads/{}/runs/edit-regenerate/prepare` | [path] | Alpha: `/api/threads/{thread_id}/runs/edit-regenerate/prepare` |
| 4 | `POST /api/threads/{}/runs/regenerate/prepare` | [path] | Alpha: `/api/threads/{thread_id}/runs/regenerate/prepare` |

### `/api/apex` — 3 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `DELETE /api/apex/sessions/{}` | [method] | serves GET |
| 2 | `GET /api/apex/sessions/{}/events` | [path] | Alpha: `/api/apex/sessions/{session_id}/events` |
| 3 | `POST /api/apex/sessions/{}/state` | [path] | Alpha: `/api/apex/sessions/{session_id}/state` |

### `/api/capability-mesh` — 3 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/capability-mesh/compose` | [path] | Alpha: `/api/capability-mesh/compose` |
| 2 | `POST /api/capability-mesh/route` | [path] | Alpha: `/api/capability-mesh/route` |
| 3 | `POST /api/capability-mesh/team` | [path] | Alpha: `/api/capability-mesh/team` |

### `/api/enterprise` — 3 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/enterprise/csuite` | [path] | Alpha: `/api/enterprise/csuite` |
| 2 | `POST /api/enterprise/departments` | [path] | Alpha: `/api/enterprise/departments` |
| 3 | `GET /api/enterprise/discovery` | [path] | Alpha: `/api/enterprise/discovery` |

### `/api/projects` — 3 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/projects/{}/avo/lineage` | [path] | Alpha: `/api/projects/{project_id}/avo/lineage` |
| 2 | `POST /api/projects/{}/perpetual/goals` | [method] | serves GET |
| 3 | `GET /api/projects/{}/rsi/status` | [path] | Alpha: `/api/projects/{project_id}/rsi/status` |

### `/api/commands` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/commands/lifecycle-rules` | [path] | Alpha: `/api/commands/lifecycle-rules` |
| 2 | `POST /api/commands/phase-transition` | [path] | Alpha: `/api/commands/phase-transition` |

### `/api/deliberation` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/deliberation/evaluate` | [path] | Alpha: `/api/deliberation/evaluate` |
| 2 | `POST /api/deliberation/run` | [path] | Alpha: `/api/deliberation/run` |

### `/api/jobs` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/jobs/{}` | [path] | Alpha: `/api/jobs/{job_id}` |
| 2 | `GET /api/jobs/{}/logs` | [path] | Alpha: `/api/jobs/{job_id}/logs` |

### `/api/rsi` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/rsi/predictive/calibration` | [path] | Alpha: `/api/rsi/predictive/calibration` |
| 2 | `GET /api/rsi/predictive/status` | [path] | Alpha: `/api/rsi/predictive/status` |

### `/api/runs` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/runs/stream` | [path] | Alpha: `/api/runs/stream` |
| 2 | `POST /api/runs/wait` | [path] | Alpha: `/api/runs/wait` |

### `/api/skills` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/skills/tiers/quarantine` | [method] | serves GET |
| 2 | `POST /api/skills/workshop/distill` | [path] | Alpha: `/api/skills/workshop/distill` |

### `/api/swarms` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/swarms/{}/run-async` | [path] | Alpha: `/api/swarms/{swarm_id}/run-async` |
| 2 | `GET /api/swarms/{}/tasks/{}` | [path] | Alpha: `/api/swarms/{swarm_id}/tasks/{task_id}` |

### `/api/v1` — 2 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/v1/auth/callback/{}` | [path] | Alpha: `/api/v1/auth/callback/{provider}` |
| 2 | `GET /api/v1/auth/oauth/{}` | [path] | Alpha: `/api/v1/auth/oauth/{provider}` |

### `/api/bots` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/bots/{}/claim` | [path] | Alpha: `/api/bots/{name}/claim` |

### `/api/checkpoints` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/checkpoints/{}/rollback` | [path] | Alpha: `/api/checkpoints/{checkpoint_id}/rollback` |

### `/api/compat` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `POST /api/compat/openai/chat/completions` | [path] | Alpha: `/api/compat/openai/chat/completions` |

### `/api/models` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/models/free/catalog` | [path] | Alpha: `/api/models/free/catalog` |

### `/api/side-effects` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /api/side-effects/{}` | [path] | Alpha: `/api/side-effects/{tool_call_id}` |

### `/health` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /health` | [path] | Alpha: `/health` |

### `/health/ready` — 1 pending

| # | Endpoint | Kind | Notes |
|---|---|---|---|
| 1 | `GET /health/ready` | [path] | Alpha: `/health/ready` |
