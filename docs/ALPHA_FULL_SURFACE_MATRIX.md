# Alpha backend surface: measured coverage

> Generated from code: Alpha's declared route table
> (`alpha/backend/routes.json`, every `[method, path]` the FastAPI app mounts)
> against every axum route registered in `phoenix/crates/phoenix-api/src`.
> Method-aware: `GET /x` and `POST /x` are different rows.

## Totals

- Alpha (method, path) pairs: **958**
- Phoenix registered paths: **1140** (1143 method bindings)
- Covered: **717** (**74.8%**)
- Missing: **241**
  - method gap on a path Phoenix already serves: **116**
  - path not served at all: **125**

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
| `/api/groups` | 21 | 19 |
| `/api/threads` | 19 | 16 |
| `/api/projects` | 17 | 15 |
| `/api/arena` | 9 | 1 |
| `/api/bots` | 8 | 7 |
| `/api/mods` | 8 | 0 |
| `/api/memory` | 7 | 7 |
| `/api/skills` | 7 | 6 |
| `/api/integrations` | 7 | 0 |
| `/api/harness` | 7 | 1 |
| `/api/mcp` | 6 | 3 |
| `/api/goals` | 6 | 1 |
| `/api/workflows` | 6 | 4 |
| `/api/channels` | 6 | 0 |
| `/api/agents` | 5 | 1 |
| `/api/apex` | 5 | 3 |
| `/api/capability-mesh` | 4 | 1 |
| `/api/swarms` | 4 | 2 |
| `/api/supervision` | 4 | 0 |
| `/api/companies` | 4 | 4 |
| `/api/enterprise` | 4 | 1 |
| `/api/assistants` | 4 | 0 |
| `/api/scheduled-tasks` | 3 | 3 |
| `/api/subagents` | 3 | 3 |
| `/api/jobs` | 3 | 1 |
| `/api/v1` | 3 | 1 |
| `/api/peer-network` | 2 | 2 |
| `/api/rsi` | 2 | 0 |
| `/api/deliberation` | 2 | 0 |
| `/api/commands` | 2 | 0 |
| `/api/missions` | 2 | 2 |
| `/api/policy` | 2 | 2 |
| `/api/completion` | 2 | 2 |
| `/api/checkpoints` | 2 | 1 |
| `/api/runs` | 2 | 0 |
| `/api/models` | 1 | 0 |
| `/api/security` | 1 | 1 |
| `/api/user-profile` | 1 | 1 |
| `/api/notifications` | 1 | 1 |
| `/api/plan-mode` | 1 | 1 |
| `/api/protocols` | 1 | 1 |
| `/api/compat` | 1 | 0 |
| `/api/council` | 1 | 1 |
| `/api/side-effects` | 1 | 0 |
| `/api/credentials` | 1 | 1 |
| `/health` | 1 | 0 |
| `/health/ready` | 1 | 0 |

## Backlog: method gaps (path already served)

Adding a method is not automatically correct: each one needs the handler the method
implies (PATCH semantics, DELETE authorization). Listed so the work is explicit.

| Pair | Phoenix already serves |
|---|---|
| `DELETE /api/apex/sessions/{}` | GET |
| `DELETE /api/bots/{}/model-config` | GET |
| `DELETE /api/credentials/clear` | POST |
| `DELETE /api/groups/{}` | GET |
| `DELETE /api/groups/{}/messages/{}` | PATCH |
| `DELETE /api/groups/{}/messages/{}/pin` | POST |
| `DELETE /api/groups/{}/project-link` | GET |
| `DELETE /api/memory/cognitive/working` | GET |
| `DELETE /api/memory/facts/{}` | PATCH |
| `DELETE /api/projects/{}` | GET |
| `DELETE /api/scheduled-tasks/{}` | GET |
| `DELETE /api/skills/custom/{}` | GET |
| `DELETE /api/subagents/{}` | GET |
| `DELETE /api/threads/{}` | GET |
| `DELETE /api/threads/{}/goal` | GET |
| `DELETE /api/threads/{}/runs/{}/feedback` | GET |
| `DELETE /api/workflows/triggers/{}` | GET |
| `GET /api/threads/{}/runs/{}/artifacts/archive` | POST |
| `PATCH /api/bots/{}` | GET |
| `PATCH /api/companies/{}/loop` | GET |
| `PATCH /api/groups/{}/goals/{}` | PUT |
| `PATCH /api/groups/{}/lifecycle` | PUT |
| `PATCH /api/groups/{}/policy` | GET |
| `PATCH /api/groups/{}/profile` | GET |
| `PATCH /api/mcp/config` | GET |
| `PATCH /api/notifications/preferences` | GET |
| `PATCH /api/projects/{}` | GET |
| `PATCH /api/projects/{}/collaboration` | GET |
| `PATCH /api/scheduled-tasks/{}` | GET |
| `PATCH /api/threads/{}` | GET |
| `PATCH /api/threads/{}/agent-messages/{}/status` | PUT |
| `POST /api/agents` | GET |
| `POST /api/apex/goals` | GET |
| `POST /api/apex/sessions` | GET |
| `POST /api/arena/runs` | GET |
| `POST /api/bots` | GET |
| `POST /api/bots/{}/routines` | GET |
| `POST /api/bots/kill-switch` | GET |
| `POST /api/capability-mesh/records` | GET |
| `POST /api/checkpoints` | GET |
| `POST /api/companies` | GET |
| `POST /api/companies/{}/employees` | GET |
| `POST /api/companies/{}/work` | GET |
| `POST /api/completion/scopes` | GET |
| `POST /api/completion/scopes/{}/tasks` | GET |
| `POST /api/council/cases` | GET |
| `POST /api/enterprise/rfcs` | GET |
| `POST /api/goals/contracts` | GET |
| `POST /api/groups` | GET |
| `POST /api/groups/{}/claims` | GET |
| `POST /api/groups/{}/goals` | GET |
| `POST /api/groups/{}/links` | GET |
| `POST /api/groups/{}/members` | GET |
| `POST /api/groups/{}/messages` | GET |
| `POST /api/groups/{}/project-link` | GET |
| `POST /api/groups/{}/rules` | GET |
| `POST /api/groups/{}/runs` | GET |
| `POST /api/groups/{}/typing` | GET |
| `POST /api/groups/by-project/{}` | GET |
| `POST /api/harness/runs` | GET |
| `POST /api/jobs` | GET |
| `POST /api/mcp/config/servers` | GET |
| `POST /api/memory/cognitive/episodic` | GET |
| `POST /api/memory/cognitive/procedural` | GET |
| `POST /api/memory/cognitive/semantic` | GET |
| `POST /api/memory/cognitive/working` | GET |
| `POST /api/memory/facts` | GET |
| `POST /api/missions` | GET |
| `POST /api/missions/{}/acceptance` | GET |
| `POST /api/peer-network/conversations` | GET |
| `POST /api/peer-network/conversations/{}/messages` | GET |
| `POST /api/plan-mode/mode` | GET |
| `POST /api/policy/approvals` | GET |
| `POST /api/policy/policies` | GET |
| `POST /api/projects` | GET |
| `POST /api/projects/{}/agents` | GET |
| `POST /api/projects/{}/checkpoints` | GET |
| `POST /api/projects/{}/conflicts` | GET |
| `POST /api/projects/{}/decisions` | GET |
| `POST /api/projects/{}/epistemics/claims` | GET |
| `POST /api/projects/{}/goals` | GET |
| `POST /api/projects/{}/handoffs` | GET |
| `POST /api/projects/{}/lock-requests` | GET |
| `POST /api/projects/{}/locks` | GET |
| `POST /api/projects/{}/perpetual/goals` | GET |
| `POST /api/protocols/a2a/cards` | GET |
| `POST /api/scheduled-tasks` | GET |
| `POST /api/security/audit` | GET |
| `POST /api/skills/proposals` | GET |
| `POST /api/skills/tiers/quarantine` | GET |
| `POST /api/skills/workshop/evolution` | GET |
| `POST /api/subagents` | GET |
| `POST /api/swarms` | GET |
| `POST /api/swarms/{}/messages` | GET |
| `POST /api/threads` | GET |
| `POST /api/threads/{}/history` | GET |
| `POST /api/threads/{}/runs` | GET |
| `POST /api/threads/{}/runs/{}/feedback` | GET |
| `POST /api/threads/{}/runs/{}/stream` | GET |
| `POST /api/threads/{}/state` | GET |
| `POST /api/threads/{}/suggestions` | GET |
| `POST /api/v1/auth/pats` | GET |
| `POST /api/workflows` | GET |
| `POST /api/workflows/{}/plans` | GET |
| `POST /api/workflows/triggers` | GET |
| `PUT /api/bots/{}/capabilities` | GET |
| `PUT /api/bots/{}/model-config` | GET |
| `PUT /api/mcp/config` | GET |
| `PUT /api/projects/{}/constitution` | GET |
| `PUT /api/skills/{}` | GET |
| `PUT /api/skills/custom/{}` | GET |
| `PUT /api/subagents/{}` | GET |
| `PUT /api/threads/{}/artifacts/{}` | GET |
| `PUT /api/threads/{}/goal` | GET |
| `PUT /api/threads/{}/runs/{}/feedback` | GET |
| `PUT /api/user-profile` | GET |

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

### `/api/arena` (8)

- `POST /api/arena/estimate` → Alpha `/api/arena/estimate`
- `GET /api/arena/runs/{}` → Alpha `/api/arena/runs/{run_id}`
- `POST /api/arena/runs/{}/resume` → Alpha `/api/arena/runs/{run_id}/resume`
- `GET /api/arena/runs/{}/pairings` → Alpha `/api/arena/runs/{run_id}/pairings`
- `GET /api/arena/runs/{}/winner` → Alpha `/api/arena/runs/{run_id}/winner`
- `POST /api/arena/runs/{}/card` → Alpha `/api/arena/runs/{run_id}/card`
- `POST /api/arena/runs/{}/stop` → Alpha `/api/arena/runs/{run_id}/stop`
- `DELETE /api/arena/runs/{}` → Alpha `/api/arena/runs/{run_id}`

### `/api/mods` (8)

- `GET /api/mods/chain` → Alpha `/api/mods/chain`
- `GET /api/mods/ui-cards` → Alpha `/api/mods/ui-cards`
- `GET /api/mods/audit/export` → Alpha `/api/mods/audit/export`
- `POST /api/mods/holds/{}/approve` → Alpha `/api/mods/holds/{hold_id}/approve`
- `POST /api/mods/holds/{}/reject` → Alpha `/api/mods/holds/{hold_id}/reject`
- `GET /api/mods/state` → Alpha `/api/mods/state`
- `POST /api/mods/commands/{}` → Alpha `/api/mods/commands/{command_name}`
- `GET /api/mods/{}` → Alpha `/api/mods/{mod_name}`

### `/api/integrations` (7)

- `GET /api/integrations/lark/status` → Alpha `/api/integrations/lark/status`
- `POST /api/integrations/lark/install` → Alpha `/api/integrations/lark/install`
- `POST /api/integrations/lark/config/start` → Alpha `/api/integrations/lark/config/start`
- `POST /api/integrations/lark/config/complete` → Alpha `/api/integrations/lark/config/complete`
- `POST /api/integrations/lark/config/credentials` → Alpha `/api/integrations/lark/config/credentials`
- `POST /api/integrations/lark/auth/start` → Alpha `/api/integrations/lark/auth/start`
- `POST /api/integrations/lark/auth/complete` → Alpha `/api/integrations/lark/auth/complete`

### `/api/harness` (6)

- `GET /api/harness/runs/{}/events` → Alpha `/api/harness/runs/{run_id}/events`
- `GET /api/harness/bundles/{}` → Alpha `/api/harness/bundles/{bundle_id}`
- `GET /api/harness/bundles/{}/diff` → Alpha `/api/harness/bundles/{bundle_id}/diff`
- `GET /api/harness/experiences` → Alpha `/api/harness/experiences`
- `POST /api/harness/experiences/maintain` → Alpha `/api/harness/experiences/maintain`
- `GET /api/harness/budgets` → Alpha `/api/harness/budgets`

### `/api/channels` (6)

- `GET /api/channels/providers` → Alpha `/api/channels/providers`
- `DELETE /api/channels/connections/{}` → Alpha `/api/channels/connections/{connection_id}`
- `DELETE /api/channels/{}/runtime-config` → Alpha `/api/channels/{provider}/runtime-config`
- `POST /api/channels/{}/connect` → Alpha `/api/channels/{provider}/connect`
- `POST /api/channels/{}/runtime-config` → Alpha `/api/channels/{provider}/runtime-config`
- `POST /api/channels/{}/restart` → Alpha `/api/channels/{name}/restart`

### `/api/goals` (5)

- `GET /api/goals/contracts/{}` → Alpha `/api/goals/contracts/{contract_id}`
- `POST /api/goals/contracts/{}/plans` → Alpha `/api/goals/contracts/{contract_id}/plans`
- `POST /api/goals/contracts/{}/plans/{}/approve` → Alpha `/api/goals/contracts/{contract_id}/plans/{version}/approve`
- `POST /api/goals/contracts/{}/attempts` → Alpha `/api/goals/contracts/{contract_id}/attempts`
- `POST /api/goals/contracts/{}/attempts/{}/transition` → Alpha `/api/goals/contracts/{contract_id}/attempts/{attempt_id}/transition`

### `/api/agents` (4)

- `GET /api/agents/check` → Alpha `/api/agents/check`
- `GET /api/agents/{}` → Alpha `/api/agents/{name}`
- `PUT /api/agents/{}` → Alpha `/api/agents/{name}`
- `DELETE /api/agents/{}` → Alpha `/api/agents/{name}`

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

### `/api/mcp` (3)

- `POST /api/mcp/cache/reset` → Alpha `/api/mcp/cache/reset`
- `PUT /api/mcp/config/server` → Alpha `/api/mcp/config/server`
- `DELETE /api/mcp/config/servers/{}` → Alpha `/api/mcp/config/servers/{server_name:path}`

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

### `/api/workflows` (2)

- `POST /api/workflows/{}/runs` → Alpha `/api/workflows/{workflow_id}/runs`
- `POST /api/workflows/runs/{}/replan` → Alpha `/api/workflows/runs/{run_id}/replan`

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
