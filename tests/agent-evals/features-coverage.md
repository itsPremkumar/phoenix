# HTTP surface feature coverage

This map groups every distinct route family in `qa/endpoint-manifest.json` (1,578 endpoints, 143 families at 2026-12-10) into 25 checked-in feature areas, plus harness-derived cases for unmapped families (see Gaps). Each area has exactly one deterministic replay case under `tests/agent-evals/cases/features/`.

Coverage is at **route-family granularity**: `harness/features.test.mjs` derives the expected families from the manifest; families with no checked-in case get a derived `FEAT-9xx` replay case in temp storage instead of failing (`derivedFeatureCase`, `features.test.mjs:86-149`) — checked-in coverage therefore lags the manifest silently. Endpoint counts in the summary table were regenerated 2026-12-10 from `qa/endpoint-manifest.json` using the gate's own `familyOf` grouping.

**Scope limit, stated plainly:** these are pure-logic replay cases over a supplied `--input` outcome. They grade a healthy response and four failure-mode counters; they do not start Phoenix, call a live HTTP server, exercise all 1,578 endpoint variants, or make any model/network/database call. No embedded database is used. A case PASSing means the declared grader contract replays correctly, not that a deployed server was probed.

## Summary

| Area | Route families | Endpoints | Case ID | Primary route file |
| --- | --- | ---: | --- | --- |
| threads and runs (threads-runs) | api/threads, api/runs, v1/threads, api/console, api/cursors | 132 | FEAT-001-threads-runs | crates/hosts/phoenix-api-core/src/core/threads.rs |
| bots (bots) | api/bots, api/agents, api/assistants, api/experts, api/souls, api/subagents, api/capability-mesh | 134 | FEAT-002-bots | crates/hosts/phoenix-api-company-workforce/src/workforce.rs |
| projects and goals (projects) | api/projects, api/goals, api/decisions, api/live-sources, api/plan-mode, api/tasks | 135 | FEAT-003-projects | crates/hosts/phoenix-api-execution/src/execution/projects.rs |
| kanban board and lanes (kanban-board) | api/lanes, api/workflow | 2 | FEAT-004-kanban-board | crates/hosts/phoenix-api-core/src/core/unification.rs |
| messages and rooms (messages-rooms) | api/groups, api/channels, api/war-rooms, api/phoenix-link, api/missions | 141 | FEAT-005-messages-rooms | crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs |
| memory (memory) | api/memory, api/letta, api/epistemic, api/experience, api/learning, api/feedback | 137 | FEAT-006-memory | crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs |
| brain files (brain-files) | api/brain | 8 | FEAT-007-brain-files | crates/hosts/phoenix-api-cognitive/src/cognitive/brain.rs |
| users, auth and permissions (users-auth-permissions) | api/v1, api/user-profile, api/credentials, api/policy, api/estop, api/estops | 34 | FEAT-008-users-auth-permissions | crates/hosts/phoenix-api-core/src/core/auth.rs |
| skills and proposals (skills) | api/skills, api/recipes, api/evolution, api/adaptive | 86 | FEAT-009-skills | crates/hosts/phoenix-api-evolution/src/evolution/skills.rs |
| workflows and orchestration (workflows) | api/workflows, api/control, api/lifecycle, api/harness, api/commands | 119 | FEAT-010-workflows | crates/hosts/phoenix-api-execution/src/execution/workflows.rs |
| schedules and cron (schedules-cron) | api/cron, api/scheduled-tasks, api/scheduled-jobs, api/automations, api/jobs, api/contracts | 49 | FEAT-011-schedules-cron | crates/hosts/phoenix-api-integrations/src/cron.rs |
| swarms and fleet supervision (swarm-fleet) | api/swarms, api/teams, api/supervision, api/council | 55 | FEAT-012-swarm-fleet | crates/hosts/phoenix-api-company-workforce/src/workforce.rs |
| company and workforce (company-workforce) | api/company, api/companies, api/enterprise, api/apex, api/autopilot, api/workers, api/arena | 176 | FEAT-013-company-workforce | crates/hosts/phoenix-api-company-core/src/company/company.rs |
| tools and permissions (tools-permissions) | api/tools, api/toolsets, api/computer, api/protocols | 14 | FEAT-014-tools-permissions | crates/hosts/phoenix-api-integrations/src/tool_permissions.rs |
| providers and models (providers-models) | api/models, api/providers, api/compat, api/multimodal, api/delegation, api/routing, api/completion, voice/ | 62 | FEAT-015-providers-models | crates/hosts/phoenix-api-core/src/core/models.rs |
| vitals and system health (vitals-system) | api/system, api/vitals, api/health, api/ready, api/ops, api/diagnostics, api/failures, api/live, api/usage, api/intelligence, api/quality, api/invariants, api/self, api/world, api/benchmarks, health/, health/ready, undefined/ | 69 | FEAT-016-vitals-system | crates/hosts/phoenix-api/src/lib.rs |
| backup, restore and evidence (backup-restore) | api/artifacts, api/captures, api/side-effects, api/audit, api/evidence, api/action-ledger, api/repair | 20 | FEAT-017-backup-restore | crates/hosts/phoenix-api-governance/src/governance/evidence.rs |
| peer network (peer-network) | api/peer-network, api/peers, api/webhooks, api/gateway, .well-known/agent.json, .well-known/agent-card.json | 50 | FEAT-018-peer-network | crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs |
| integrations and MCP (integrations-mcp) | api/integrations, api/mcp | 16 | FEAT-019-integrations-mcp | crates/hosts/phoenix-api-parity-ext/src/mcp_ext.rs |
| sessions (sessions) | api/sessions | 7 | FEAT-020-sessions | crates/hosts/phoenix-api-core/src/core/sessions.rs |
| artifacts and filesystem (artifacts-files) | api/workspace, api/hashline, api/ast-grep, api/repo-map, api/repo-twin, api/file-write-intents | 12 | FEAT-021-artifacts-files | crates/hosts/phoenix-api-execution/src/execution/workspace_fs.rs |
| notifications (notifications) | api/notifications, api/suggestions, api/input-polish | 11 | FEAT-022-notifications | crates/hosts/phoenix-api-execution/src/execution/operations.rs |
| governance and approvals (governance-approvals) | api/approvals, api/mods, api/deliberation, api/goal-integrity | 25 | FEAT-023-governance-approvals | crates/hosts/phoenix-api-governance/src/governance/estop.rs |
| proactive and sentinel (proactive-sentinel) | api/proactive, api/rsi, api/autonomy | 36 | FEAT-024-proactive-sentinel | crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs |
| UI configuration (ui-config) | api/features, api/preferences, api/presets, api/plugins, api/unification, work/ | 12 | FEAT-025-ui-config | crates/hosts/phoenix-api-core/src/core/unification.rs |

## Detailed route map

Historical map generated from the 839-endpoint manifest; 12 current families are unmapped in checked-in cases (see Gaps). Every line below is an endpoint from that older manifest, mapped to its feature-area case — regenerate from the current `qa/endpoint-manifest.json` rather than trusting the counts below.

### threads and runs — FEAT-001-threads-runs

Case: `tests/agent-evals/cases/features/FEAT-001-threads-runs.json` (area `threads-runs`).

`api/threads` (20 endpoints):

- `GET /api/threads` — `crates/hosts/phoenix-api/src/lib.rs`
- `POST /api/threads/{thread_id}/branches` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/{thread_id}/compact` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/export` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/{thread_id}/fork` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/mcp-tasks` — `crates/hosts/phoenix-api-integrations/src/mcp_tasks.rs`
- `GET /api/threads/{thread_id}/messages/page` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/mode` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/{thread_id}/move` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/name` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/network-waits` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/runs/{run_id}/join` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/runs/page` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/token-usage` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/{thread_id}/undo` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/{thread_id}/uploads` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/threads/{thread_id}/uploads/list` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/restore` — `crates/hosts/phoenix-api-execution/src/execution/operator.rs`
- `POST /api/threads/search` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `POST /api/threads/search/content` — `crates/hosts/phoenix-api-core/src/core/threads.rs`

`api/runs` (16 endpoints):

- `GET /api/runs` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}/artifacts` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/runs/{run_id}/chat/events/stream` — `crates/hosts/phoenix-api-integrations/src/browser.rs`
- `GET /api/runs/{run_id}/children` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}/delegations` — `crates/hosts/phoenix-api-collaboration/src/collaboration/delegation.rs`
- `GET /api/runs/{run_id}/events` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}/events/stream` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}/feedback` — `crates/hosts/phoenix-api-core/src/core/threads.rs`
- `GET /api/runs/{run_id}/inspector` — `crates/hosts/phoenix-api-integrations/src/browser.rs`
- `GET /api/runs/{run_id}/messages` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/{run_id}/supervision` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/runs/{run_id}/tools` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/runs/recovery` — `crates/hosts/phoenix-api/src/lib.rs`
- `POST /api/runs/stream` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `POST /api/runs/wait` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`

`v1/threads` (3 endpoints):

- `GET /v1/threads` — `crates/hosts/phoenix-api-collaboration/src/collaboration/assistants.rs`
- `GET /v1/threads/{thread_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/assistants.rs`
- `GET /v1/threads/{thread_id}/runs/{run_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/assistants.rs`

`api/console` (4 endpoints):

- `GET /api/console/insights` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/console/runs` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/console/stats` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/console/usage` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/cursors` (2 endpoints):

- `GET /api/cursors/{channel}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`
- `PUT /api/cursors/{channel}/{scope_id}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

### bots — FEAT-002-bots

Case: `tests/agent-evals/cases/features/FEAT-002-bots.json` (area `bots`).

`api/bots` (51 endpoints):

- `GET /api/bots` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}/chat` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/clone` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/clone-engine` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/companies` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/dm` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}/dm-schema` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/ensure` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/escalate` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/events` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/{bot_id}/evolve` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/groups` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/handoff` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/heartbeat` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}/inbox` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/{bot_id}/match` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/mode` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/pause` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}/performance` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/projects` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/record-task` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/resume` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/{bot_id}/route-task` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/screen` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/screen/handback` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/screen/takeover` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/skills/distill` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/smoke` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/soul/backfill` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/state` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_id}/state` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/{bot_id}/template` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/{bot_id}/workflow` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/{bot_id}/working` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/{bot_name}/claim` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `GET /api/bots/departments` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/doctor` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/events` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/forge` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/forge/auto` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/bots/generate-org` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/handoff` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/bots/health/overview` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/organization-chart` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/roster` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/route-task` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/bots/select` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/bots/template/import` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/bots/templates` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/bots/working` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`

`api/agents` (3 endpoints):

- `GET /api/agents` — `crates/hosts/phoenix-api/src/lib.rs`
- `POST /api/agents` — `crates/hosts/phoenix-api-parity-rest/src/agents_ext.rs`
- `GET /api/agents/check` — `crates/hosts/phoenix-api-parity-rest/src/agents_ext.rs`

`api/assistants` (3 endpoints):

- `GET /api/assistants/{assistant_id}` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `GET /api/assistants/{assistant_id}/graph` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `POST /api/assistants/search` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`

`api/experts` (2 endpoints):

- `GET /api/experts` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`
- `POST /api/experts/route` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`

`api/souls` (1 endpoint):

- `GET /api/souls/{kind}/{scope_id}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

`api/subagents` (10 endpoints):

- `GET /api/subagents` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/subagents/batches/{batch_id}/tasks` — `crates/hosts/phoenix-api-governance/src/governance/batches.rs`
- `GET /api/subagents/control` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/subagents/control/{subagent_id}` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/subagents/control/adopt` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/subagents/control/promote` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/subagents/control/spawn` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/subagents/extensions` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`
- `POST /api/subagents/plan` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/subagents/scenarios` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`

`api/capability-mesh` (12 endpoints):

- `GET /api/capability-mesh/calibration` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/capability` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `POST /api/capability-mesh/compose` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/drift` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/independence` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/memory` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/policy` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/profiles` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/profiles/{bot_name}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `POST /api/capability-mesh/route` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `GET /api/capability-mesh/shadow` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`
- `POST /api/capability-mesh/team` — `crates/hosts/phoenix-api-collaboration/src/collaboration/capability_mesh.rs`

### projects and goals — FEAT-003-projects

Case: `tests/agent-evals/cases/features/FEAT-003-projects.json` (area `projects`).

`api/projects` (22 endpoints):

- `GET /api/projects` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/approvals` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/archive` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/avo/iterate` — `crates/hosts/phoenix-api-parity-rest/src/projects.rs`
- `GET /api/projects/{project_id}/avo/lineage` — `crates/hosts/phoenix-api-parity-rest/src/projects.rs`
- `GET /api/projects/{project_id}/context` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/crew` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/events` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/goals/{goal_id}` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/heartbeat` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/join` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/lead` — `crates/hosts/phoenix-api-execution/src/execution/operator.rs`
- `POST /api/projects/{project_id}/leave` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/memory` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/phase` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/presence` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/restore` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `POST /api/projects/{project_id}/rsi/cycle` — `crates/hosts/phoenix-api-parity-rest/src/projects.rs`
- `GET /api/projects/{project_id}/rsi/status` — `crates/hosts/phoenix-api-parity-rest/src/projects.rs`
- `GET /api/projects/{project_id}/state` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/threads` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`
- `GET /api/projects/{project_id}/war-room` — `crates/hosts/phoenix-api-execution/src/execution/projects.rs`

`api/goals` (6 endpoints):

- `GET /api/goals` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/goals/{goal_id}/projection` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/goals/contracts` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/goals/contracts` — `crates/hosts/phoenix-api-parity-ext/src/goals_ext.rs`
- `GET /api/goals/contracts/{contract_id}` — `crates/hosts/phoenix-api-parity-ext/src/goals_ext.rs`
- `POST /api/goals/contracts/{contract_id}/plans` — `crates/hosts/phoenix-api-parity-ext/src/goals_ext.rs`

`api/decisions` (2 endpoints):

- `GET /api/decisions` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`
- `POST /api/decisions/clear` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`

`api/live-sources` (2 endpoints):

- `GET /api/live-sources` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`
- `POST /api/live-sources/plan` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`

`api/plan-mode` (3 endpoints):

- `POST /api/plan-mode/dispatch` — `crates/hosts/phoenix-api-cognitive/src/cognitive/plan_mode.rs`
- `POST /api/plan-mode/evaluate` — `crates/hosts/phoenix-api-cognitive/src/cognitive/plan_mode.rs`
- `POST /api/plan-mode/interview/review` — `crates/hosts/phoenix-api-cognitive/src/cognitive/plan_mode.rs`

`api/tasks` (1 endpoint):

- `GET /api/tasks` — `crates/hosts/phoenix-api/src/lib.rs`

### kanban board and lanes — FEAT-004-kanban-board

Case: `tests/agent-evals/cases/features/FEAT-004-kanban-board.json` (area `kanban-board`).

`api/lanes` (1 endpoint):

- `PUT /api/lanes/{lane_id}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

`api/workflow` (1 endpoint):

- `PUT /api/workflow/gates/{gate_id}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

### messages and rooms — FEAT-005-messages-rooms

Case: `tests/agent-evals/cases/features/FEAT-005-messages-rooms.json` (area `messages-rooms`).

`api/groups` (38 endpoints):

- `GET /api/groups` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/activity` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/activity/heartbeat` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/activity/reconcile` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/ancestors` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/attendance` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/authority` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups_nested.rs`
- `GET /api/groups/{name}/children` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/clone` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/coordination/claims` — `crates/hosts/phoenix-api-collaboration/src/collaboration/group_coordination.rs`
- `GET /api/groups/{name}/descendants` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/escalate` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/events` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `DELETE /api/groups/{name}/links/{link_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `PATCH /api/groups/{name}/links/reorder` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/merge` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `PUT /api/groups/{name}/mode` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/move` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/pinned` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/presence` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/promote` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/reconcile` — `crates/hosts/phoenix-api-collaboration/src/collaboration/group_coordination.rs`
- `POST /api/groups/{name}/relays` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups_nested.rs`
- `GET /api/groups/{name}/roll_call` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/roster` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `DELETE /api/groups/{name}/rules/{rule_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/rules/preview` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/runs/{run_id}` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/groups/{name}/search` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/{name}/subgroups` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/threads` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/{name}/unread` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/by-project/{project_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/from-template` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `POST /api/groups/mentions/preview` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/templates` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`
- `GET /api/groups/tree` — `crates/hosts/phoenix-api-collaboration/src/collaboration/groups.rs`

`api/channels` (14 endpoints):

- `GET /api/channels` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `GET /api/channels/` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `GET /api/channels/{channel_id}/health` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `POST /api/channels/{channel_id}/send` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `POST /api/channels/{channel}/activate` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `POST /api/channels/{channel}/connect` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `POST /api/channels/{channel}/redeem` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `POST /api/channels/{channel}/restart` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `POST /api/channels/{channel}/sync-commands` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `GET /api/channels/bindings` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `GET /api/channels/connections` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `GET /api/channels/messages` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`
- `GET /api/channels/providers` — `crates/hosts/phoenix-api-parity-rest/src/channels_ext.rs`
- `POST /api/channels/webhook/{channel_id}` — `crates/hosts/phoenix-api/src/routes/integrations/channels.rs`

`api/war-rooms` (7 endpoints):

- `GET /api/war-rooms` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `GET /api/war-rooms/{room_id}` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `POST /api/war-rooms/{room_id}/contributions` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `GET /api/war-rooms/{room_id}/transcript` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `GET /api/war-rooms/analytics` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `POST /api/war-rooms/evaluate` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`
- `GET /api/war-rooms/trigger-policy` — `crates/hosts/phoenix-api-company-enterprise/src/war_rooms.rs`

`api/phoenix-link` (7 endpoints):

- `POST /api/phoenix-link/board` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `GET /api/phoenix-link/contacts` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `GET /api/phoenix-link/identity` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `POST /api/phoenix-link/identity/init` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `GET /api/phoenix-link/messages` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `POST /api/phoenix-link/messages/{id}/read` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`
- `POST /api/phoenix-link/send` — `crates/hosts/phoenix-api-integrations/src/phoenix_link.rs`

`api/missions` (5 endpoints):

- `GET /api/missions` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/missions/{mission_id}` — `crates/hosts/phoenix-api-parity-ext/src/missions_ext.rs`
- `GET /api/missions/{mission_id}/events` — `crates/hosts/phoenix-api-parity-ext/src/missions_ext.rs`
- `GET /api/missions/{mission_id}/events/history` — `crates/hosts/phoenix-api-parity-ext/src/missions_ext.rs`
- `POST /api/missions/{mission_id}/threads` — `crates/hosts/phoenix-api-parity-ext/src/missions_ext.rs`

### memory — FEAT-006-memory

Case: `tests/agent-evals/cases/features/FEAT-006-memory.json` (area `memory`).

`api/memory` (44 endpoints):

- `DELETE /api/memory` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory` — `crates/hosts/phoenix-api/src/lib.rs`
- `POST /api/memory/backup` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/beliefs` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/beliefs/check` — `crates/hosts/phoenix-api-execution/src/execution/engines.rs`
- `POST /api/memory/benchmark` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/cognitive/conflicts` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/cognitive/consolidate` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/cognitive/overview` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/cognitive/recall` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/cognitive/reconcile` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/config` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/conflicts` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/consequence` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/consolidate` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/decay` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/dream` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/export` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/extraction/health` — `crates/hosts/phoenix-api-execution/src/execution/engines.rs`
- `GET /api/memory/facts` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/failures` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/ground` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/health` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/import` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/overview` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/procedures` — `crates/hosts/phoenix-api-execution/src/execution/engines.rs`
- `GET /api/memory/prospective` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/recall` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/records` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/relations` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/relations/{record_id}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/reload` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/repair` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/restore` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/status` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/substrate` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/substrate/{record_id}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/substrate/benchmark` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/substrate/export` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/substrate/recall` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `POST /api/memory/substrate/remember` — `crates/hosts/phoenix-api-cognitive/src/cognitive/memory.rs`
- `GET /api/memory/summaries` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `POST /api/memory/summarize` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`
- `GET /api/memory/types` — `crates/hosts/phoenix-api-cognitive/src/cognitive/agent_memory.rs`

`api/letta` (18 endpoints):

- `GET /api/letta/blocks` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/blocks/{label}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/blocks/{label}/edit` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/blocks/{label}/revisions` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/commands` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/commands/{name}/expand` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/dreams` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/dreams/proposals` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/dreams/start` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/memfs` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/memfs/commits` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/memfs/sync` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/mods` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/mods/{mod_id}/state` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/search` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `POST /api/letta/search/index` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/status` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`
- `GET /api/letta/subagents` — `crates/hosts/phoenix-api-cognitive/src/cognitive/letta.rs`

`api/epistemic` (3 endpoints):

- `GET /api/epistemic/beliefs` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`
- `POST /api/epistemic/beliefs/{key}` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`
- `GET /api/epistemic/contradictions` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`

`api/experience` (2 endpoints):

- `POST /api/experience/{id}/outcome` — `crates/hosts/phoenix-api-cognitive/src/cognitive/experience.rs`
- `POST /api/experience/retire` — `crates/hosts/phoenix-api-cognitive/src/cognitive/experience.rs`

`api/learning` (1 endpoint):

- `GET /api/learning/graph` — `crates/hosts/phoenix-api/src/lib.rs`

`api/feedback` (3 endpoints):

- `GET /api/feedback` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`
- `GET /api/feedback/opportunities` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`
- `GET /api/feedback/stats` — `crates/hosts/phoenix-api-evolution/src/evolution/learning.rs`

### brain files — FEAT-007-brain-files

Case: `tests/agent-evals/cases/features/FEAT-007-brain-files.json` (area `brain-files`).

`api/brain` (3 endpoints):

- `GET /api/brain/backups/{name}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/brain.rs`
- `GET /api/brain/files` — `crates/hosts/phoenix-api-cognitive/src/cognitive/brain.rs`
- `GET /api/brain/files/{name}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/brain.rs`

### users, auth and permissions — FEAT-008-users-auth-permissions

Case: `tests/agent-evals/cases/features/FEAT-008-users-auth-permissions.json` (area `users-auth-permissions`).

`api/v1` (13 endpoints):

- `GET /api/v1/auth/callback/{provider}` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `POST /api/v1/auth/change-password` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `POST /api/v1/auth/initialize` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `POST /api/v1/auth/login/local` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `POST /api/v1/auth/logout` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/me` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/oauth/{provider}` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `GET /api/v1/auth/pats` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/providers` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `POST /api/v1/auth/register` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/roles` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/setup-status` — `crates/hosts/phoenix-api-core/src/core/auth.rs`
- `GET /api/v1/auth/users` — `crates/hosts/phoenix-api-core/src/core/auth.rs`

`api/user-profile` (1 endpoint):

- `GET /api/user-profile` — `crates/hosts/phoenix-api-core/src/core/auth.rs`

`api/credentials` (1 endpoint):

- `POST /api/credentials/submit` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/policy` (3 endpoints):

- `POST /api/policy/evaluate` — `crates/hosts/phoenix-api-core/src/core/policy.rs`
- `GET /api/policy/policies` — `crates/hosts/phoenix-api-core/src/core/policy.rs`
- `DELETE /api/policy/policies/{policy_id}` — `crates/hosts/phoenix-api-core/src/core/policy.rs`

`api/estop` (2 endpoints):

- `GET /api/estop` — `crates/hosts/phoenix-api-governance/src/governance/estop.rs`
- `POST /api/estop/{id}/clear` — `crates/hosts/phoenix-api-governance/src/governance/estop.rs`

`api/estops` (1 endpoint):

- `GET /api/estops` — `crates/hosts/phoenix-api-governance/src/governance/estop.rs`

### skills and proposals — FEAT-009-skills

Case: `tests/agent-evals/cases/features/FEAT-009-skills.json` (area `skills`).

`api/skills` (25 endpoints):

- `GET /api/skills` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/{skill_name}` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/{skill_name}/pin` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/{skill_name}/restore` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/curator` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/curator/run` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/custom` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/custom/{skill_name}/export` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/docs` — `crates/hosts/phoenix-api-core/src/core/unification.rs`
- `PUT /api/skills/docs/{slug}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`
- `GET /api/skills/graph` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/install` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/install/upload` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/reload` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/retrieve` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/search` — `crates/hosts/phoenix-api-core/src/core/unification.rs`
- `GET /api/skills/tiers` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/tiers/{skill_name}/graduate` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/tiers/{skill_name}/loadable` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `GET /api/skills/tiers/quarantine` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/tiers/quarantine` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `GET /api/skills/usage` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/workshop/distil` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`
- `POST /api/skills/workshop/distill` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `POST /api/skills/workshop/publish` — `crates/hosts/phoenix-api-evolution/src/evolution/skills.rs`

`api/recipes` (10 endpoints):

- `GET /api/recipes` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `GET /api/recipes/{name}` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `PUT /api/recipes/{name}` — `crates/hosts/phoenix-api-core/src/core/unification.rs`
- `GET /api/recipes/{name}/plan` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `GET /api/recipes/{name}/render` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `POST /api/recipes/{name}/run` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `GET /api/recipes/{name}/validate` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `GET /api/recipes/runs` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `POST /api/recipes/runs/{run_id}/resume` — `crates/hosts/phoenix-api-evolution/src/evolution/recipes.rs`
- `GET /api/recipes/search` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

`api/evolution` (18 endpoints):

- `GET /api/evolution/{experiment_id}` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs`
- `GET /api/evolution/{experiment_id}/report` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs`
- `POST /api/evolution/avo/mutate` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution_adaptive.rs`
- `POST /api/evolution/bundles` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution_adaptive.rs`
- `POST /api/evolution/candidates` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `GET /api/evolution/config` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs`
- `GET /api/evolution/identity` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `GET /api/evolution/ledger` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/evolution/metacompiler` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution_adaptive.rs`
- `POST /api/evolution/recursion` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution_adaptive.rs`
- `POST /api/evolution/self-tuning` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution_adaptive.rs`
- `GET /api/evolution/targets` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs`
- `POST /api/evolution/update-apply` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `POST /api/evolution/update-check` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `POST /api/evolution/update-recover` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `POST /api/evolution/update-skip` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `GET /api/evolution/update-state` — `crates/hosts/phoenix-api-parity-ext/src/evolution_ext.rs`
- `GET /api/evolution/versions` — `crates/hosts/phoenix-api-evolution/src/evolution/evolution.rs`

`api/adaptive` (4 endpoints):

- `POST /api/adaptive/contrast` — `crates/hosts/phoenix-api-evolution/src/evolution/adaptive.rs`
- `POST /api/adaptive/parallel` — `crates/hosts/phoenix-api-evolution/src/evolution/adaptive.rs`
- `POST /api/adaptive/proposals` — `crates/hosts/phoenix-api-evolution/src/evolution/adaptive.rs`
- `POST /api/adaptive/transfer` — `crates/hosts/phoenix-api-evolution/src/evolution/adaptive.rs`

### workflows and orchestration — FEAT-010-workflows

Case: `tests/agent-evals/cases/features/FEAT-010-workflows.json` (area `workflows`).

`api/workflows` (30 endpoints):

- `GET /api/workflows` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/{workflow_id}/runs` — `crates/hosts/phoenix-api-parity-ext/src/workflows_ext.rs`
- `POST /api/workflows/dynamic/execute` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/dynamic/perceive` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/hydrate` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/quarantine` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/quarantine/{record_id}` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs/{run_id}` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/cancel` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs/{run_id}/drift` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs/{run_id}/events` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/fork` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs/{run_id}/history` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/patch` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/project` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/recover` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/replan` — `crates/hosts/phoenix-api-parity-ext/src/workflows_ext.rs`
- `POST /api/workflows/runs/{run_id}/replay` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/runs/{run_id}/report` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/resume` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/signals` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/step` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/runs/{run_id}/suspend` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/simulate` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/system/durability` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/system/executors` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/system/registries` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `GET /api/workflows/triggers/due` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`
- `POST /api/workflows/turns` — `crates/hosts/phoenix-api-execution/src/execution/workflows.rs`

`api/control` (6 endpoints):

- `POST /api/control/imports` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`
- `GET /api/control/plans/{goal_id}/history` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`
- `POST /api/control/providers/routes` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`
- `GET /api/control/providers/routes/{capability}` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`
- `POST /api/control/worktrees` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`
- `GET /api/control/worktrees/{scope_id}` — `crates/hosts/phoenix-api-execution/src/execution/control_plane.rs`

`api/lifecycle` (1 endpoint):

- `POST /api/lifecycle/intent` — `crates/hosts/phoenix-api-execution/src/execution/lifecycle.rs`

`api/harness` (17 endpoints):

- `GET /api/harness/{*rest}` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `POST /api/harness/active/{bundle_id}/activate` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `POST /api/harness/active/{bundle_id}/rollback` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/budgets` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/bundles/{bundle_id}` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/bundles/{bundle_id}/diff` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/config` — `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs`
- `GET /api/harness/experiences` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/lessons` — `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs`
- `GET /api/harness/promotions` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/runs` — `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs`
- `POST /api/harness/runs` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/runs/{run_id}` — `crates/hosts/phoenix-api-evolution/src/evolution/harness.rs`
- `POST /api/harness/runs/{run_id}/cancel` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/runs/{run_id}/events` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `POST /api/harness/runs/{run_id}/resume` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`
- `GET /api/harness/status` — `crates/hosts/phoenix-api-parity-rest/src/harness.rs`

`api/commands` (7 endpoints):

- `GET /api/commands` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `POST /api/commands/auto-trigger` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `GET /api/commands/categories` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `POST /api/commands/execute` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `GET /api/commands/lifecycle-rules` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `POST /api/commands/phase-transition` — `crates/hosts/phoenix-api-integrations/src/commands.rs`
- `GET /api/commands/search` — `crates/hosts/phoenix-api-integrations/src/commands.rs`

### schedules and cron — FEAT-011-schedules-cron

Case: `tests/agent-evals/cases/features/FEAT-011-schedules-cron.json` (area `schedules-cron`).

`api/cron` (6 endpoints):

- `GET /api/cron/jobs` — `crates/hosts/phoenix-api-integrations/src/cron.rs`
- `GET /api/cron/jobs/{job_id}` — `crates/hosts/phoenix-api-integrations/src/cron.rs`
- `POST /api/cron/jobs/{job_id}/run` — `crates/hosts/phoenix-api-integrations/src/cron.rs`
- `GET /api/cron/jobs/{job_id}/runs` — `crates/hosts/phoenix-api-integrations/src/cron.rs`
- `GET /api/cron/preview` — `crates/hosts/phoenix-api-integrations/src/cron.rs`
- `GET /api/cron/status` — `crates/hosts/phoenix-api-integrations/src/cron.rs`

`api/scheduled-tasks` (7 endpoints):

- `GET /api/scheduled-tasks` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `POST /api/scheduled-tasks/{job_id}/pause` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `POST /api/scheduled-tasks/{job_id}/resume` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `GET /api/scheduled-tasks/{job_id}/runs` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `POST /api/scheduled-tasks/{job_id}/trigger` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `POST /api/scheduled-tasks/preview-cron` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`
- `GET /api/scheduled-tasks/queue-health` — `crates/hosts/phoenix-api-parity-rest/src/scheduled.rs`

`api/scheduled-jobs` (1 endpoint):

- `GET /api/scheduled-jobs` — `crates/hosts/phoenix-api/src/lib.rs`

`api/automations` (6 endpoints):

- `GET /api/automations` — `crates/hosts/phoenix-api-integrations/src/automations.rs`
- `POST /api/automations/{id}/disable` — `crates/hosts/phoenix-api-integrations/src/automations.rs`
- `POST /api/automations/{id}/enable` — `crates/hosts/phoenix-api-integrations/src/automations.rs`
- `POST /api/automations/{id}/run` — `crates/hosts/phoenix-api-integrations/src/automations.rs`
- `GET /api/automations/{id}/runs` — `crates/hosts/phoenix-api-integrations/src/automations.rs`
- `GET /api/automations/runs` — `crates/hosts/phoenix-api-integrations/src/automations.rs`

`api/jobs` (4 endpoints):

- `GET /api/jobs` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/jobs/{job_id}` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/jobs/{job_id}/cancel` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/jobs/{job_id}/logs` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`

`api/contracts` (2 endpoints):

- `GET /api/contracts/jobs` — `crates/hosts/phoenix-api-governance/src/governance/contracts.rs`
- `PATCH /api/contracts/jobs/{job_id}` — `crates/hosts/phoenix-api-governance/src/governance/contracts.rs`

### swarms and fleet supervision — FEAT-012-swarm-fleet

Case: `tests/agent-evals/cases/features/FEAT-012-swarm-fleet.json` (area `swarm-fleet`).

`api/swarms` (26 endpoints):

- `GET /api/swarms` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/swarms/{swarm_id}` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/cancel` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/consensus` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/{swarm_id}/events` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/expand` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/{swarm_id}/graph` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/swarms/{swarm_id}/incidents` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/{swarm_id}/leader` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/swarms/{swarm_id}/members` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/swarms/{swarm_id}/memory` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/{swarm_id}/metrics` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/swarms/{swarm_id}/pause` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `GET /api/swarms/{swarm_id}/plan` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/replan` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/swarms/{swarm_id}/resume` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/run-async` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `POST /api/swarms/{swarm_id}/start` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/{swarm_id}/step` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/{swarm_id}/tasks` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`
- `POST /api/swarms/evaluate` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/governor/status` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/recovery` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `POST /api/swarms/recovery/{goal_id}` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`
- `GET /api/swarms/restart-recovery` — `crates/hosts/phoenix-api-company-workforce/src/workforce_restart_recovery.rs`
- `POST /api/swarms/supervise` — `crates/hosts/phoenix-api-company-workforce/src/company_workforce.rs`

`api/teams` (4 endpoints):

- `GET /api/teams/{swarm_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/teams.rs`
- `GET /api/teams/{swarm_id}/report.md` — `crates/hosts/phoenix-api-collaboration/src/collaboration/teams.rs`
- `GET /api/teams/{swarm_id}/roster` — `crates/hosts/phoenix-api-collaboration/src/collaboration/teams.rs`
- `GET /api/teams/roster` — `crates/hosts/phoenix-api-collaboration/src/collaboration/teams.rs`

`api/supervision` (6 endpoints):

- `POST /api/supervision/adopt` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`
- `GET /api/supervision/anomalies` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`
- `GET /api/supervision/fleet` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`
- `POST /api/supervision/heartbeat` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`
- `GET /api/supervision/observation` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`
- `POST /api/supervision/recover` — `crates/hosts/phoenix-api-collaboration/src/collaboration/supervision.rs`

`api/council` (3 endpoints):

- `GET /api/council/cases` — `crates/hosts/phoenix-api-collaboration/src/collaboration/council.rs`
- `GET /api/council/cases/{case_id}` — `crates/hosts/phoenix-api-collaboration/src/collaboration/council.rs`
- `POST /api/council/cases/{case_id}/reviews` — `crates/hosts/phoenix-api-collaboration/src/collaboration/council.rs`

### company and workforce — FEAT-013-company-workforce

Case: `tests/agent-evals/cases/features/FEAT-013-company-workforce.json` (area `company-workforce`).

`api/company` (24 endpoints):

- `POST /api/company/{org_id}/pause` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/{org_id}/resume` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/archetypes` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/attendance/pulse` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/attendance/roll-call` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/attendance/status` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/company/bootstrap` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/discover-work` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/evolution-journal` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/executive-digest` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/groups` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/groups/create` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/groups/message` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/kanban/agent-check-in` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/kanban/events` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/company/kanban/events/log` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/kanban/sync` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/kpis` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/company/production-line/advance` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/production-line/submit` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `POST /api/company/retrospective` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/status` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/company/strategy/replan` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`
- `GET /api/company/swarm/bots` — `crates/hosts/phoenix-api-parity-rest/src/company_ops.rs`

`api/companies` (18 endpoints):

- `GET /api/companies` — `crates/hosts/phoenix-api-company-core/src/company/company.rs`
- `DELETE /api/companies/{slug}` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/{slug}` — `crates/hosts/phoenix-api-company-core/src/company/company.rs`
- `GET /api/companies/{slug}/approvals` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/archive` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `PATCH /api/companies/{slug}/charter` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/{slug}/loop/rituals` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/loop/tick` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/{slug}/metrics` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/objectives` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/{slug}/org` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/{slug}/overview` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/projects` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/projects/index` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/schedules` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/{slug}/state` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `GET /api/companies/archetypes` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`
- `POST /api/companies/preview` — `crates/hosts/phoenix-api-company-core/src/company/companies.rs`

`api/enterprise` (15 endpoints):

- `GET /api/enterprise/council/releases` — `crates/hosts/phoenix-api-company-enterprise/src/enterprise_releases.rs`
- `POST /api/enterprise/council/stage` — `crates/hosts/phoenix-api-company-enterprise/src/enterprise_releases.rs`
- `GET /api/enterprise/csuite` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `POST /api/enterprise/dag/validate` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/enterprise/departments` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `GET /api/enterprise/discovery` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `GET /api/enterprise/hierarchy` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/enterprise/missions/pipeline` — `crates/hosts/phoenix-api-company-enterprise/src/enterprise_pipeline.rs`
- `POST /api/enterprise/release/attest` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/enterprise/rfc/verdict` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/enterprise/rfcs/{rfc_id}` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/enterprise/sprints/compile` — `crates/hosts/phoenix-api-company-enterprise/src/enterprise_pipeline.rs`
- `GET /api/enterprise/telemetry` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/enterprise/treasury` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/enterprise/treasury/simulate` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`

`api/apex` (28 endpoints):

- `GET /api/apex/{session_id}` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/agents/spawn` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/approvals` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `PUT /api/apex/contract` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/cycle` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/disable` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/enable` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/estop` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/executive/sweep` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/goals/{goal_id}` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/goals/{goal_id}/replan` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/goals/{goal_id}/steer` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/goals/{goal_id}/tasks` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/goals/{goal_id}/verify` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/invariants` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/locks` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `DELETE /api/apex/locks/{name}` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/mode` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/pause` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/policy` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/resume` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `DELETE /api/apex/sessions/{session_id}` — `crates/hosts/phoenix-api-parity-ext/src/apex_tail.rs`
- `GET /api/apex/sessions/{session_id}` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/sessions/{session_id}/cycle` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/sessions/{session_id}/steer` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `GET /api/apex/status` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/stop` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`
- `POST /api/apex/strategy` — `crates/hosts/phoenix-api-company-apex/src/apex.rs`

`api/autopilot` (3 endpoints):

- `POST /api/autopilot/enroll` — `crates/hosts/phoenix-api-cognitive/src/cognitive/autopilot.rs`
- `POST /api/autopilot/goals` — `crates/hosts/phoenix-api-cognitive/src/cognitive/autopilot.rs`
- `GET /api/autopilot/status` — `crates/hosts/phoenix-api-cognitive/src/cognitive/autopilot.rs`

`api/workers` (1 endpoint):

- `GET /api/workers` — `crates/hosts/phoenix-api-company-workforce/src/workforce.rs`

`api/arena` (11 endpoints):

- `POST /api/arena/estimate` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `GET /api/arena/runs` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/arena/runs` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `GET /api/arena/runs/{run_id}` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `POST /api/arena/runs/{run_id}/card` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `GET /api/arena/runs/{run_id}/pairings` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `POST /api/arena/runs/{run_id}/resume` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `POST /api/arena/runs/{run_id}/start` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/arena/runs/{run_id}/stop` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `GET /api/arena/runs/{run_id}/winner` — `crates/hosts/phoenix-api-parity-ext/src/arena_ext.rs`
- `POST /api/arena/tournament` — `crates/hosts/phoenix-api-collaboration/src/collaboration/arena.rs`

### tools and permissions — FEAT-014-tools-permissions

Case: `tests/agent-evals/cases/features/FEAT-014-tools-permissions.json` (area `tools-permissions`).

`api/tools` (3 endpoints):

- `GET /api/tools` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/tools/permissions` — `crates/hosts/phoenix-api-integrations/src/tool_permissions.rs`
- `GET /api/tools/visible` — `crates/hosts/phoenix-api/src/lib.rs`

`api/toolsets` (1 endpoint):

- `GET /api/toolsets` — `crates/hosts/phoenix-api/src/lib.rs`

`api/computer` (2 endpoints):

- `POST /api/computer/dispatch` — `crates/hosts/phoenix-api-execution/src/execution/operator.rs`
- `GET /api/computer/policy` — `crates/hosts/phoenix-api-execution/src/execution/operator.rs`

`api/protocols` (3 endpoints):

- `GET /api/protocols/a2a/cards/{agent_id}` — `crates/hosts/phoenix-api-integrations/src/a2a.rs`
- `POST /api/protocols/a2a/delegate` — `crates/hosts/phoenix-api-integrations/src/a2a.rs`
- `POST /api/protocols/a2a/tasks` — `crates/hosts/phoenix-api-integrations/src/a2a.rs`

### providers and models — FEAT-015-providers-models

Case: `tests/agent-evals/cases/features/FEAT-015-providers-models.json` (area `providers-models`).

`api/models` (15 endpoints):

- `GET /api/models` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/models/{model_id}` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/models/discovery` — `crates/hosts/phoenix-api-core/src/core/models.rs`
- `POST /api/models/discovery/refresh` — `crates/hosts/phoenix-api-core/src/core/models.rs`
- `GET /api/models/free/catalog` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `POST /api/models/free/chat` — `crates/hosts/phoenix-api-parity-rest/src/free_router.rs`
- `POST /api/models/free/probe` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/models/free/router` — `crates/hosts/phoenix-api-parity-rest/src/free_router.rs`
- `POST /api/models/free/sync` — `crates/hosts/phoenix-api-parity-rest/src/free_router.rs`
- `GET /api/models/local/health` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/models/moa` — `crates/hosts/phoenix-api-core/src/core/models.rs`
- `POST /api/models/moa/run` — `crates/hosts/phoenix-api-core/src/core/models.rs`
- `GET /api/models/providers` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/models/providers/configure` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `GET /api/models/providers/quota-claims` — `crates/hosts/phoenix-api/src/routes/models_quota_claims.rs`

`api/providers` (1 endpoint):

- `GET /api/providers/diagnostics` — `crates/hosts/phoenix-api/src/lib.rs`

`api/compat` (1 endpoint):

- `POST /api/compat/openai/chat/completions` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`

`api/multimodal` (5 endpoints):

- `GET /api/multimodal/capabilities` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/multimodal/image-gen` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `GET /api/multimodal/requests` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `POST /api/multimodal/tts` — `crates/hosts/phoenix-api-parity-rest/src/office.rs`
- `GET /api/multimodal/voice` — `crates/hosts/phoenix-api/src/routes/integrations/multimodal_voice.rs`

`api/delegation` (2 endpoints):

- `PUT /api/delegation/backend` — `crates/hosts/phoenix-api-collaboration/src/collaboration/delegation.rs`
- `GET /api/delegation/routing` — `crates/hosts/phoenix-api-collaboration/src/collaboration/delegation.rs`

`api/routing` (1 endpoint):

- `GET /api/routing/decisions` — `crates/hosts/phoenix-api/src/lib.rs`

`api/completion` (5 endpoints):

- `GET /api/completion/checks` — `crates/hosts/phoenix-api-parity-completion/src/completion.rs`
- `GET /api/completion/health` — `crates/hosts/phoenix-api-parity-completion/src/completion.rs`
- `GET /api/completion/scopes/{scope_id}` — `crates/hosts/phoenix-api-parity-completion/src/completion.rs`
- `GET /api/completion/scopes/{scope_id}/gates` — `crates/hosts/phoenix-api-parity-completion/src/completion.rs`
- `POST /api/completion/scopes/{scope_id}/start` — `crates/hosts/phoenix-api-parity-completion/src/completion.rs`

`voice/` (1 endpoint):

- `GET /voice` — `crates/hosts/phoenix-api/src/server.rs`

### vitals and system health — FEAT-016-vitals-system

Case: `tests/agent-evals/cases/features/FEAT-016-vitals-system.json` (area `vitals-system`).

`api/system` (6 endpoints):

- `GET /api/system/alerts` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/system/capabilities` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/system/history` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/system/network/interfaces` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/system/processes` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/system/vitals` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/vitals` (1 endpoint):

- `GET /api/vitals` — `crates/hosts/phoenix-api/src/lib.rs`

`api/health` (1 endpoint):

- `GET /api/health` — `crates/hosts/phoenix-api/src/lib.rs`

`api/ready` (1 endpoint):

- `GET /api/ready` — `crates/hosts/phoenix-api/src/lib.rs`

`api/ops` (14 endpoints):

- `GET /api/ops/advice` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/context-windows` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/event-loop` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/execution-modes` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/integration-health` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/metrics` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/network` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `POST /api/ops/network/recheck` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/readiness` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/reliability` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/resources` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/runtime` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/status` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/ops/version` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/diagnostics` (1 endpoint):

- `GET /api/diagnostics/evals` — `crates/hosts/phoenix-api/src/lib.rs`

`api/failures` (1 endpoint):

- `GET /api/failures/taxonomy` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/live` (1 endpoint):

- `GET /api/live` — `crates/hosts/phoenix-api/src/lib.rs`

`api/usage` (2 endpoints):

- `GET /api/usage` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/usage/dashboard` — `crates/hosts/phoenix-api-core/src/core/usage.rs`

`api/intelligence` (21 endpoints):

- `GET /api/intelligence/calibration` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/intelligence/capabilities` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/difficulty` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/experts` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/experts/{expert_id}` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/experts/graph` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/experts/weak` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/forecast` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/intelligence/health` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/inventory` — `crates/hosts/phoenix-api-governance/src/governance/inventory.rs`
- `GET /api/intelligence/inventory/{registry}` — `crates/hosts/phoenix-api-governance/src/governance/inventory.rs`
- `GET /api/intelligence/inventory/status` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/investigations` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/journal` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/learning` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/mode` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/paging` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/regressions` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/replay` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/snapshots` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`
- `GET /api/intelligence/state` — `crates/hosts/phoenix-api-parity-rest/src/intelligence.rs`

`api/quality` (5 endpoints):

- `POST /api/quality/citations` — `crates/hosts/phoenix-api-governance/src/governance/quality.rs`
- `POST /api/quality/decision` — `crates/hosts/phoenix-api-governance/src/governance/quality.rs`
- `POST /api/quality/grounding` — `crates/hosts/phoenix-api-governance/src/governance/quality.rs`
- `POST /api/quality/plan` — `crates/hosts/phoenix-api-governance/src/governance/quality.rs`
- `POST /api/quality/rubric` — `crates/hosts/phoenix-api-governance/src/governance/quality.rs`

`api/invariants` (1 endpoint):

- `GET /api/invariants` — `crates/hosts/phoenix-api-governance/src/governance/invariants.rs`

`api/self` (2 endpoints):

- `GET /api/self/capabilities` — `crates/hosts/phoenix-api-cognitive/src/cognitive/autopilot.rs`
- `GET /api/self/status` — `crates/hosts/phoenix-api-core/src/core/self_status.rs`

`api/world` (1 endpoint):

- `GET /api/world` — `crates/hosts/phoenix-api-execution/src/execution/world.rs`

`api/benchmarks` (3 endpoints):

- `GET /api/benchmarks/results` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/benchmarks/suites` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `POST /api/benchmarks/suites/{name}/run` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`health/` (1 endpoint):

- `GET /health` — `crates/hosts/phoenix-api/src/lib.rs`

`health/ready` (1 endpoint):

- `GET /health/ready` — `crates/hosts/phoenix-api/src/lib.rs`

`undefined/` (1 endpoint):

- `GET /` — `crates/hosts/phoenix-api/src/lib.rs`

### backup, restore and evidence — FEAT-017-backup-restore

Case: `tests/agent-evals/cases/features/FEAT-017-backup-restore.json` (area `backup-restore`).

`api/artifacts` (2 endpoints):

- `GET /api/artifacts` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `POST /api/artifacts/verify` — `crates/hosts/phoenix-api-execution/src/execution/operator.rs`

`api/captures` (3 endpoints):

- `GET /api/captures` — `crates/hosts/phoenix-api-integrations/src/captures.rs`
- `GET /api/captures/{id}` — `crates/hosts/phoenix-api-integrations/src/captures.rs`
- `GET /api/captures/coverage` — `crates/hosts/phoenix-api-integrations/src/captures.rs`

`api/side-effects` (3 endpoints):

- `GET /api/side-effects` — `crates/hosts/phoenix-api-governance/src/governance/effects.rs`
- `GET /api/side-effects/{tool_call_id}` — `crates/hosts/phoenix-api/src/routes/parity/tail.rs`
- `GET /api/side-effects/summary` — `crates/hosts/phoenix-api-governance/src/governance/effects.rs`

`api/audit` (2 endpoints):

- `GET /api/audit` — `crates/hosts/phoenix-api-governance/src/governance/audit.rs`
- `GET /api/audit/{id}` — `crates/hosts/phoenix-api-governance/src/governance/audit.rs`

`api/evidence` (2 endpoints):

- `GET /api/evidence/candidates` — `crates/hosts/phoenix-api-governance/src/governance/evidence.rs`
- `GET /api/evidence/records` — `crates/hosts/phoenix-api-governance/src/governance/evidence.rs`

`api/action-ledger` (2 endpoints):

- `GET /api/action-ledger/intents` — `crates/hosts/phoenix-api-governance/src/governance/evidence.rs`
- `GET /api/action-ledger/receipts` — `crates/hosts/phoenix-api-governance/src/governance/evidence.rs`

`api/repair` (2 endpoints):

- `GET /api/repair/attempts` — `crates/hosts/phoenix-api-governance/src/governance/repair.rs`
- `GET /api/repair/handoffs` — `crates/hosts/phoenix-api-governance/src/governance/repair.rs`

### peer network — FEAT-018-peer-network

Case: `tests/agent-evals/cases/features/FEAT-018-peer-network.json` (area `peer-network`).

`api/peer-network` (17 endpoints):

- `GET /api/peer-network/card` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/discover` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/events` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/peer-network/github/publish` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/inbound/messages` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/invite` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/invite/redeem` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/messages` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/pair` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/pair/rotate` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/peers` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/peers/{peer_id}` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `PATCH /api/peer-network/peers/{peer_id}/trust` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `POST /api/peer-network/remote/pair` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/status` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/transcripts` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`
- `GET /api/peer-network/ws` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`

`api/peers` (4 endpoints):

- `GET /api/peers` — `crates/hosts/phoenix-api-collaboration/src/collaboration/peers.rs`
- `POST /api/peers/invites` — `crates/hosts/phoenix-api-collaboration/src/collaboration/peers.rs`
- `POST /api/peers/invites/accept` — `crates/hosts/phoenix-api-collaboration/src/collaboration/peers.rs`
- `GET /api/peers/receipts` — `crates/hosts/phoenix-api-collaboration/src/collaboration/peers.rs`

`api/webhooks` (1 endpoint):

- `POST /api/webhooks/github` — `crates/hosts/phoenix-api-integrations/src/webhooks.rs`

`api/gateway` (1 endpoint):

- `NEST /api/gateway` — `crates/hosts/phoenix-api/src/routes/integrations/mod.rs`

`.well-known/agent.json` (1 endpoint):

- `GET /.well-known/agent.json` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`

`.well-known/agent-card.json` (1 endpoint):

- `GET /.well-known/agent-card.json` — `crates/hosts/phoenix-api-parity-peer-ext/src/peer_network.rs`

### integrations and MCP — FEAT-019-integrations-mcp

Case: `tests/agent-evals/cases/features/FEAT-019-integrations-mcp.json` (area `integrations-mcp`).

`api/integrations` (5 endpoints):

- `POST /api/integrations/lark/auth/complete` — `crates/hosts/phoenix-api-parity-ext/src/integrations.rs`
- `POST /api/integrations/lark/auth/start` — `crates/hosts/phoenix-api-parity-ext/src/integrations.rs`
- `POST /api/integrations/lark/config/start` — `crates/hosts/phoenix-api-parity-ext/src/integrations.rs`
- `POST /api/integrations/lark/install` — `crates/hosts/phoenix-api-parity-ext/src/integrations.rs`
- `GET /api/integrations/lark/status` — `crates/hosts/phoenix-api-parity-ext/src/integrations.rs`

`api/mcp` (5 endpoints):

- `POST /api/mcp/cache/reset` — `crates/hosts/phoenix-api-parity-ext/src/mcp_ext.rs`
- `GET /api/mcp/config` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `PUT /api/mcp/config` — `crates/hosts/phoenix-api-parity-ext/src/mcp_ext.rs`
- `PUT /api/mcp/config/server` — `crates/hosts/phoenix-api-parity-ext/src/mcp_ext.rs`
- `GET /api/mcp/spend` — `crates/hosts/phoenix-api-collaboration/src/collaboration/delegation.rs`

### sessions — FEAT-020-sessions

Case: `tests/agent-evals/cases/features/FEAT-020-sessions.json` (area `sessions`).

`api/sessions` (6 endpoints):

- `GET /api/sessions/messages` — `crates/hosts/phoenix-api-core/src/core/sessions.rs`
- `GET /api/sessions/modes` — `crates/hosts/phoenix-api-core/src/core/sessions.rs`
- `GET /api/sessions/peers` — `crates/hosts/phoenix-api-core/src/core/sessions.rs`
- `POST /api/sessions/peers` — `crates/hosts/phoenix-api-core/src/core/sessions.rs`
- `DELETE /api/sessions/peers/{name}` — `crates/hosts/phoenix-api-core/src/core/sessions.rs`
- `GET /api/sessions/search` — `crates/hosts/phoenix-api/src/lib.rs`

### artifacts and filesystem — FEAT-021-artifacts-files

Case: `tests/agent-evals/cases/features/FEAT-021-artifacts-files.json` (area `artifacts-files`).

`api/workspace` (4 endpoints):

- `GET /api/workspace/fs/list` — `crates/hosts/phoenix-api-execution/src/execution/workspace_fs.rs`
- `GET /api/workspace/fs/read` — `crates/hosts/phoenix-api-execution/src/execution/workspace_fs.rs`
- `POST /api/workspace/fs/validate` — `crates/hosts/phoenix-api-execution/src/execution/workspace_fs.rs`
- `PUT /api/workspace/fs/write` — `crates/hosts/phoenix-api-execution/src/execution/workspace_fs.rs`

`api/hashline` (2 endpoints):

- `POST /api/hashline/edit` — `crates/hosts/phoenix-api-execution/src/execution/hashline.rs`
- `POST /api/hashline/read` — `crates/hosts/phoenix-api-execution/src/execution/hashline.rs`

`api/ast-grep` (1 endpoint):

- `POST /api/ast-grep/search` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`

`api/repo-map` (1 endpoint):

- `GET /api/repo-map` — `crates/hosts/phoenix-api-execution/src/execution/repo_map.rs`

`api/repo-twin` (1 endpoint):

- `POST /api/repo-twin/preview` — `crates/hosts/phoenix-api-execution/src/execution/repo_twin.rs`

`api/file-write-intents` (1 endpoint):

- `GET /api/file-write-intents` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

### notifications — FEAT-022-notifications

Case: `tests/agent-evals/cases/features/FEAT-022-notifications.json` (area `notifications`).

`api/notifications` (4 endpoints):

- `POST /api/notifications/{notification_id}/read` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `POST /api/notifications/read-all` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `POST /api/notifications/test` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`
- `GET /api/notifications/unread-count` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/suggestions` (1 endpoint):

- `GET /api/suggestions/config` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/input-polish` (1 endpoint):

- `POST /api/input-polish` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

### governance and approvals — FEAT-023-governance-approvals

Case: `tests/agent-evals/cases/features/FEAT-023-governance-approvals.json` (area `governance-approvals`).

`api/approvals` (3 endpoints):

- `GET /api/approvals` — `crates/hosts/phoenix-api/src/lib.rs`
- `GET /api/approvals/{approval_id}` — `crates/hosts/phoenix-api-integrations/src/browser.rs`
- `GET /api/approvals/review` — `crates/hosts/phoenix-api/src/lib.rs`

`api/mods` (15 endpoints):

- `GET /api/mods` — `crates/hosts/phoenix-api-execution/src/execution/mods.rs`
- `GET /api/mods/{mod_name}` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `GET /api/mods/audit` — `crates/hosts/phoenix-api-execution/src/execution/mods.rs`
- `GET /api/mods/audit/export` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `GET /api/mods/chain` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `GET /api/mods/commands` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/mods/commands/{command_name}` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `GET /api/mods/holds` — `crates/hosts/phoenix-api-execution/src/execution/mods.rs`
- `POST /api/mods/holds/{hold_id}/approve` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `POST /api/mods/holds/{hold_id}/reject` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `POST /api/mods/holds/{id}/resolve` — `crates/hosts/phoenix-api-execution/src/execution/mods.rs`
- `POST /api/mods/holds/{scope}/{target}` — `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs`
- `POST /api/mods/preview` — `crates/hosts/phoenix-api-execution/src/execution/mods.rs`
- `GET /api/mods/state` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`
- `GET /api/mods/ui-cards` — `crates/hosts/phoenix-api-parity-ext/src/mods_ext.rs`

`api/deliberation` (2 endpoints):

- `POST /api/deliberation/evaluate` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`
- `POST /api/deliberation/run` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`

`api/goal-integrity` (1 endpoint):

- `POST /api/goal-integrity/audit` — `crates/hosts/phoenix-api-governance/src/governance/goal_integrity.rs`

### proactive and sentinel — FEAT-024-proactive-sentinel

Case: `tests/agent-evals/cases/features/FEAT-024-proactive-sentinel.json` (area `proactive-sentinel`).

`api/proactive` (13 endpoints):

- `GET /api/proactive/candidates` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `GET /api/proactive/candidates/{id}` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/accept` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/complete` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/dismiss` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `GET /api/proactive/candidates/{id}/events` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/promote` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/snooze` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/candidates/{id}/unsnooze` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `GET /api/proactive/goals/{id}/events` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `GET /api/proactive/metrics` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `GET /api/proactive/signals/{id}/events` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`
- `POST /api/proactive/signals/{id}/retry` — `crates/hosts/phoenix-api-cognitive/src/cognitive/proactive.rs`

`api/rsi` (1 endpoint):

- `GET /api/rsi/predictive/status` — `crates/hosts/phoenix-api-parity-rest/src/ops_tail.rs`

`api/autonomy` (7 endpoints):

- `GET /api/autonomy/sentinel/analytics` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `GET /api/autonomy/sentinel/escalations` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `GET /api/autonomy/sentinel/kinds` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `GET /api/autonomy/sentinel/reports` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `POST /api/autonomy/sentinel/run` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `GET /api/autonomy/sentinel/signals` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`
- `GET /api/autonomy/status` — `crates/hosts/phoenix-api-parity-ext/src/autonomy.rs`

### UI configuration — FEAT-025-ui-config

Case: `tests/agent-evals/cases/features/FEAT-025-ui-config.json` (area `ui-config`).

`api/features` (1 endpoint):

- `GET /api/features` — `crates/hosts/phoenix-api-execution/src/execution/operations.rs`

`api/preferences` (1 endpoint):

- `GET /api/preferences` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

`api/presets` (1 endpoint):

- `GET /api/presets` — `crates/hosts/phoenix-api-collaboration/src/collaboration/experts.rs`

`api/plugins` (1 endpoint):

- `GET /api/plugins` — `crates/hosts/phoenix-api/src/lib.rs`

`api/unification` (1 endpoint):

- `GET /api/unification/audit` — `crates/hosts/phoenix-api-core/src/core/unification.rs`

`work/` (1 endpoint):

- `GET /work` — `crates/hosts/phoenix-api/src/server.rs`

## Existing coverage outside the FEAT cases

- `cases/api/API-001-automation-runs-owner-scope.json` and `cases/ownership/OWN-001-encoded-id-guard.json` already cover `api/automations` (owner scope).
- `cases/security/SEC-001-viewer-memory-delete.json` already covers `api/memory` (viewer delete guard).
- `cases/security/SEC-002-viewer-brain-write.json` already covers `api/brain` (viewer write guard).
- `cases/security/SEC-003-proposal-error-mapping.json` already covers `api/skills` (proposal error mapping).
- `cases/ui/UI-001-42-views-programmatic-audit.json` covers the frontend view list, not an HTTP route family.

The FEAT cases for those four areas extend coverage from a single endpoint to the whole route family; they are not duplicates of the single-endpoint attack cases.

## Gaps

GAP (2026-12-10): all 25 areas have a checked-in case, but 12 current manifest families have none — `api/admin`, `api/checkpoints`, `api/config`, `api/graph`, `api/prompt-history`, `api/roaming`, `api/security`, `api/templates`, `boom/`, `missing/`, `probe/`, `v1/assistants` — and are covered only by harness-derived temp cases. The declared `undefined/` family no longer exists in the manifest. Regenerate this map and backfill checked-in cases.

What is deliberately **not** claimed: endpoint-by-endpoint live verification, browser or model execution, database-backed observation, and any claim that a CASE PASS proves server behavior. The cases cover route families deterministically at the grader level only.

## Verification

```powershell
node --test tests/agent-evals/**/*.test.mjs
```

The features gate itself runs 5 tests: schema/contract, real route-file references, complete manifest family coverage, area-from-manifest coverage, and per-case clean-PASS / degraded-FAIL replay with reports under `os.tmpdir()`.

## Suspicious route behavior noticed while reading source (not edited)

All three earlier notes are now fixed and have been removed: `search_threads`
filters before computing `has_more` (`threads.rs:463`); the no-`session_id`
branch collects failures and returns `Err` (`sessions.rs:148-151`); `vitals`
now sits at `phoenix-api/src/lib.rs:1820+` and derives the watched path from
`config.database.surreal.path` (a `ws://` endpoint yields no disk figure).
