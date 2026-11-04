# Alpha → Phoenix frontend parity matrix

> Generated from measured code, not from intent. `alpha` side = every API path literal
> the shared frontend (`alpha/frontend/src`) references; `phoenix` side = every axum
> route registered in `crates/hosts/phoenix-api/src`.

## How status is derived

| Status | Meaning |
|---|---|
| `present` | Phoenix registers the same normalized path (any HTTP method). |
| `aliased` | The frontend's template form maps onto a registered route (e.g. trailing `{}` from a query string). |
| `missing` | No registered route matches the normalized path. |

**Normalization:** `{param}`, `:param`, `<param>` and `${…}` all become `{}`;
wildcards become `*`; query strings are dropped. This is what makes the two sides comparable.

**What this matrix does not prove:** that a handler returns the exact JSON shape the UI
renders, or that its data is correct. Route registration is the first gate; behavioural
verification is tracked separately in `docs/ALPHA_PARITY_VERIFICATION.md`.

## Totals

- Frontend path shapes: **312**
- Phoenix registered routes: **1007**
- Present: **304**
- Aliased: **8**
- Missing: **0**

## Coverage by area

| Area | Paths present |
|---|---|
| `/api/projects` | 47 |
| `/api/groups` | 36 |
| `/api/threads` | 26 |
| `/api/completion` | 24 |
| `/api/bots` | 18 |
| `/api/enterprise` | 14 |
| `/api/memory` | 13 |
| `/api/harness` | 12 |
| `/api/apex` | 11 |
| `/api/models` | 8 |
| `/api/scheduled-tasks` | 7 |
| `/api/company` | 6 |
| `/api/multimodal` | 6 |
| `/api/ops` | 6 |
| `/api/commands` | 5 |
| `/api/skills` | 5 |
| `/api/subagents` | 5 |
| `/api/system` | 5 |
| `/api/arena` | 4 |
| `/api/mods` | 4 |
| `/api/benchmarks` | 3 |
| `/api/companies` | 3 |
| `/api/notifications` | 3 |
| `/api/policy` | 3 |
| `/api/swarms` | 3 |
| `/api/channels` | 2 |
| `/api/console` | 2 |
| `/api/council` | 2 |
| `/api/jobs` | 2 |
| `/api/mcp` | 2 |
| `/api/plan-mode` | 2 |
| `/api/side-effects` | 2 |
| `/api/supervision` | 2 |
| `/api/war-rooms` | 2 |
| `/api/agents` | 1 |
| `/api/checkpoints` | 1 |
| `/api/evolution` | 1 |
| `/api/goals` | 1 |
| `/api/intelligence` | 1 |
| `/api/missions` | 1 |
| `/api/peer-network` | 1 |
| `/api/user-profile` | 1 |
| `/api/workflows` | 1 |

## Capability modules added for this parity pass

Each module is durable (SurrealDB capability ledger) and owner-scoped. `state-only` means the
route records and advances operator state without executing model work — stated in the
response and repeated in the limitations section.

### `parity/completion.rs` (27 routes)

- `/api/completion/checks`
- `/api/completion/health`
- `/api/completion/scopes`
- `/api/completion/scopes/{}`
- `/api/completion/scopes/{}/cancel`
- `/api/completion/scopes/{}/contract`
- `/api/completion/scopes/{}/contract/revise`
- `/api/completion/scopes/{}/dispatch`
- `/api/completion/scopes/{}/dispatches/{}/confirm`
- `/api/completion/scopes/{}/dispatches/{}/launch-failed`
- `/api/completion/scopes/{}/dispatches/{}/return`
- `/api/completion/scopes/{}/events`
- `/api/completion/scopes/{}/finalization/preview`
- `/api/completion/scopes/{}/finalize`
- `/api/completion/scopes/{}/gates`
- `/api/completion/scopes/{}/gates/{}/approval`
- `/api/completion/scopes/{}/gates/{}/approve`
- `/api/completion/scopes/{}/gates/{}/review`
- `/api/completion/scopes/{}/gates/{}/revoke`
- `/api/completion/scopes/{}/gates/{}/run`
- `/api/completion/scopes/{}/reconciliation`
- `/api/completion/scopes/{}/recover`
- `/api/completion/scopes/{}/schedule`
- `/api/completion/scopes/{}/start`
- `/api/completion/scopes/{}/tasks`
- `/api/completion/scopes/{}/tasks/{}/block`
- `/api/completion/scopes/{}/tasks/{}/verify`

### `parity/harness.rs` (11 routes)

- `/api/harness/active/{}/activate`
- `/api/harness/active/{}/rollback`
- `/api/harness/bundles`
- `/api/harness/candidates/{}/approve`
- `/api/harness/candidates/{}/reject`
- `/api/harness/experiences/{}`
- `/api/harness/promotions`
- `/api/harness/runs/{}/cancel`
- `/api/harness/runs/{}/resume`
- `/api/harness/status`
- `/api/harness/{}`

### `parity/office.rs` (16 routes)

- `/api/arena/config`
- `/api/arena/profiles`
- `/api/arena/runs`
- `/api/arena/runs/{}/start`
- `/api/company/attendance/status`
- `/api/company/kanban/events`
- `/api/company/kanban/tasks`
- `/api/company/kanban/tasks/{}/update`
- `/api/company/kpis`
- `/api/company/status`
- `/api/multimodal/capabilities`
- `/api/multimodal/image-gen`
- `/api/multimodal/ocr`
- `/api/multimodal/stt`
- `/api/multimodal/tts`
- `/api/multimodal/voice`

### `parity/projects.rs` (17 routes)

- `/api/projects/{}/avo/iterate`
- `/api/projects/{}/meta-compiler/benchmark`
- `/api/projects/{}/meta-compiler/compile`
- `/api/projects/{}/meta-compiler/hotswap`
- `/api/projects/{}/meta-compiler/lineage`
- `/api/projects/{}/meta-compiler/rollback`
- `/api/projects/{}/perpetual/consolidate`
- `/api/projects/{}/perpetual/discover`
- `/api/projects/{}/perpetual/goals`
- `/api/projects/{}/perpetual/heartbeat`
- `/api/projects/{}/perpetual/start`
- `/api/projects/{}/perpetual/status`
- `/api/projects/{}/perpetual/stop`
- `/api/projects/{}/rsi/cycle`
- `/api/projects/{}/self-config/infer`
- `/api/projects/{}/self-config/status`
- `/api/projects/{}/self-config/tune`

### `parity/scheduled.rs` (7 routes)

- `/api/scheduled-tasks`
- `/api/scheduled-tasks/blueprints`
- `/api/scheduled-tasks/blueprints/{}/launch`
- `/api/scheduled-tasks/{}/pause`
- `/api/scheduled-tasks/{}/resume`
- `/api/scheduled-tasks/{}/runs`
- `/api/scheduled-tasks/{}/trigger`

### `parity/surfaces.rs` (28 routes)

- `/api/bots/handoff`
- `/api/bots/route-task`
- `/api/bots/working`
- `/api/channels/connections`
- `/api/commands/auto-trigger`
- `/api/evolution/ledger`
- `/api/goals/contracts`
- `/api/groups/{}/runs`
- `/api/groups/{}/runs/{}/cancel`
- `/api/intelligence/control-plane`
- `/api/jobs`
- `/api/jobs/{}/cancel`
- `/api/mcp/config`
- `/api/mcp/config/servers`
- `/api/memory/prospective/{}/{}`
- `/api/missions`
- `/api/models/free/probe`
- `/api/models/local/health`
- `/api/models/providers`
- `/api/models/providers/configure`
- `/api/models/providers/credentials-storage`
- `/api/mods/commands`
- `/api/mods/holds/{}/{}`
- `/api/peer-network/events`
- `/api/subagents/scenarios`
- `/api/supervision/anomalies`
- `/api/threads/{}/runs/{}/artifacts/archive`
- `/api/threads/{}/runs/{}/cancel`

## Full matrix

| # | Path | Status | Notes |
|---|---|---|---|
| 1 | `/api/agents` | present | get |
| 2 | `/api/apex/{}` | present | get |
| 3 | `/api/apex/approvals` | present | get |
| 4 | `/api/apex/goals` | present | get |
| 5 | `/api/apex/invariants` | present | get |
| 6 | `/api/apex/policy` | present | get |
| 7 | `/api/apex/sessions` | present | get |
| 8 | `/api/apex/sessions/{}/acceptance` | present | post |
| 9 | `/api/apex/sessions/{}/cycle` | present | post |
| 10 | `/api/apex/sessions/{}/dispatch` | present | post |
| 11 | `/api/apex/sessions/{}/replan` | present | post |
| 12 | `/api/apex/sessions/{}/steer` | present | post |
| 13 | `/api/arena/config` | present | get — added by `parity/office.rs` |
| 14 | `/api/arena/profiles` | present | get — added by `parity/office.rs` |
| 15 | `/api/arena/runs` | present | get — added by `parity/office.rs` |
| 16 | `/api/arena/runs/{}/start` | present | post — added by `parity/office.rs` |
| 17 | `/api/benchmarks/results` | present | get |
| 18 | `/api/benchmarks/suites` | present | get |
| 19 | `/api/benchmarks/suites/{}/run` | present | post |
| 20 | `/api/bots` | present | get |
| 21 | `/api/bots/{}/chat` | present | get |
| 22 | `/api/bots/{}/dm` | present | post |
| 23 | `/api/bots/{}/inbox/{}/ack` | present | post |
| 24 | `/api/bots/{}/match` | present | post |
| 25 | `/api/bots/{}/pause` | present | post |
| 26 | `/api/bots/{}/resume` | present | post |
| 27 | `/api/bots/{}/routines` | present | get |
| 28 | `/api/bots/{}/smoke` | present | post |
| 29 | `/api/bots/departments` | present | get |
| 30 | `/api/bots/events` | present | get |
| 31 | `/api/bots/handoff` | present | post — `parity/surfaces.rs`; now accepts the frontend/Alpha structured task package, validates both bot profiles and recipient dispatch state, and persists the package with its journal event in the owner-scoped SurrealDB ledger. Source-only; unverified. |
| 32 | `/api/bots/health/overview` | present | get |
| 33 | `/api/bots/kill-switch` | present | get |
| 34 | `/api/bots/route-task` | present | post — added by `parity/surfaces.rs` |
| 35 | `/api/bots/select` | present | post |
| 36 | `/api/bots/templates` | present | get |
| 37 | `/api/bots/working` | present | get — added by `parity/surfaces.rs` |
| 38 | `/api/channels` | present | get |
| 39 | `/api/channels/connections` | present | get — added by `parity/surfaces.rs` |
| 40 | `/api/checkpoints` | present | get |
| 41 | `/api/commands` | present | get |
| 42 | `/api/commands/auto-trigger` | present | post — added by `parity/surfaces.rs` |
| 43 | `/api/commands/categories` | present | get |
| 44 | `/api/commands/execute` | present | post |
| 45 | `/api/commands/search` | present | get |
| 46 | `/api/companies` | present | get |
| 47 | `/api/companies/{}/charter` | present | patch |
| 48 | `/api/companies/{}/work` | present | get |
| 49 | `/api/company/attendance/status` | present | get — added by `parity/office.rs` |
| 50 | `/api/company/kanban/events` | present | get — added by `parity/office.rs` |
| 51 | `/api/company/kanban/tasks` | present | get — added by `parity/office.rs` |
| 52 | `/api/company/kanban/tasks/{}/update` | present | post — added by `parity/office.rs` |
| 53 | `/api/company/kpis` | present | get — added by `parity/office.rs` |
| 54 | `/api/company/status` | present | get — added by `parity/office.rs` |
| 55 | `/api/completion/checks` | present | get — added by `parity/completion.rs` |
| 56 | `/api/completion/health` | present | get — added by `parity/completion.rs` |
| 57 | `/api/completion/scopes` | present | get — added by `parity/completion.rs` |
| 58 | `/api/completion/scopes/{}/cancel` | present | post — added by `parity/completion.rs` |
| 59 | `/api/completion/scopes/{}/contract` | present | get — added by `parity/completion.rs` |
| 60 | `/api/completion/scopes/{}/contract/revise` | present | post — added by `parity/completion.rs` |
| 61 | `/api/completion/scopes/{}/dispatch` | present | post — added by `parity/completion.rs` |
| 62 | `/api/completion/scopes/{}/dispatches/{}/confirm` | present | post — added by `parity/completion.rs` |
| 63 | `/api/completion/scopes/{}/dispatches/{}/launch-failed` | present | post — added by `parity/completion.rs` |
| 64 | `/api/completion/scopes/{}/dispatches/{}/return` | present | post — added by `parity/completion.rs` |
| 65 | `/api/completion/scopes/{}/finalization/preview` | present | get — added by `parity/completion.rs` |
| 66 | `/api/completion/scopes/{}/finalize` | present | post — added by `parity/completion.rs` |
| 67 | `/api/completion/scopes/{}/gates/{}/approval` | present | get — added by `parity/completion.rs` |
| 68 | `/api/completion/scopes/{}/gates/{}/approve` | present | post — added by `parity/completion.rs` |
| 69 | `/api/completion/scopes/{}/gates/{}/review` | present | post — added by `parity/completion.rs` |
| 70 | `/api/completion/scopes/{}/gates/{}/revoke` | present | post — added by `parity/completion.rs` |
| 71 | `/api/completion/scopes/{}/gates/{}/run` | present | post — added by `parity/completion.rs` |
| 72 | `/api/completion/scopes/{}/reconciliation` | present | get — added by `parity/completion.rs` |
| 73 | `/api/completion/scopes/{}/recover` | present | post — added by `parity/completion.rs` |
| 74 | `/api/completion/scopes/{}/schedule` | present | post — added by `parity/completion.rs` |
| 75 | `/api/completion/scopes/{}/start` | present | post — added by `parity/completion.rs` |
| 76 | `/api/completion/scopes/{}/tasks` | present | get — added by `parity/completion.rs` |
| 77 | `/api/completion/scopes/{}/tasks/{}/block` | present | post — added by `parity/completion.rs` |
| 78 | `/api/completion/scopes/{}/tasks/{}/verify` | present | post — added by `parity/completion.rs` |
| 79 | `/api/console/insights` | present | get |
| 80 | `/api/console/runs` | present | get |
| 81 | `/api/council/cases` | present | get |
| 82 | `/api/council/cases/{}/reviews` | present | post |
| 83 | `/api/enterprise/council/releases` | present | get |
| 84 | `/api/enterprise/council/releases/{}/benchmark` | present | post |
| 85 | `/api/enterprise/council/releases/{}/promote` | present | post |
| 86 | `/api/enterprise/council/releases/{}/sign` | present | post |
| 87 | `/api/enterprise/heartbeat` | present | post |
| 88 | `/api/enterprise/hierarchy` | present | get |
| 89 | `/api/enterprise/rfcs` | present | get |
| 90 | `/api/enterprise/rfcs/{}/debate` | present | post |
| 91 | `/api/enterprise/rfcs/{}/gate` | present | post |
| 92 | `/api/enterprise/rfcs/{}/review` | present | post |
| 93 | `/api/enterprise/sprints/{}/step` | present | post |
| 94 | `/api/enterprise/telemetry` | present | get |
| 95 | `/api/enterprise/treasury` | present | get |
| 96 | `/api/enterprise/treasury/reset-breaker` | present | post |
| 97 | `/api/evolution/ledger` | present | get — added by `parity/surfaces.rs` |
| 98 | `/api/goals/contracts` | present | get — added by `parity/surfaces.rs` |
| 99 | `/api/groups` | present | get |
| 100 | `/api/groups/{}/activity` | present | get |
| 101 | `/api/groups/{}/activity/reconcile` | present | post |
| 102 | `/api/groups/{}/ancestors` | present | get |
| 103 | `/api/groups/{}/children` | present | get |
| 104 | `/api/groups/{}/claims` | present | get |
| 105 | `/api/groups/{}/claims/{}/reclaim` | present | post |
| 106 | `/api/groups/{}/clone` | present | post |
| 107 | `/api/groups/{}/coordination` | present | get |
| 108 | `/api/groups/{}/coordination/claims` | present | post |
| 109 | `/api/groups/{}/coordination/claims/{}/reclaim` | present | post |
| 110 | `/api/groups/{}/coordination/claims/{}/release` | present | post |
| 111 | `/api/groups/{}/events` | present | get |
| 112 | `/api/groups/{}/goals` | present | get |
| 113 | `/api/groups/{}/lifecycle` | present | put |
| 114 | `/api/groups/{}/links` | present | get |
| 115 | `/api/groups/{}/links/reorder` | present | patch |
| 116 | `/api/groups/{}/members` | present | get |
| 117 | `/api/groups/{}/members/{}/exclude` | present | post |
| 118 | `/api/groups/{}/messages` | present | get |
| 119 | `/api/groups/{}/messages/{}/forward` | present | post |
| 120 | `/api/groups/{}/messages/{}/pin` | present | post |
| 121 | `/api/groups/{}/messages/{}/read` | present | post |
| 122 | `/api/groups/{}/move` | present | post |
| 123 | `/api/groups/{}/policy` | present | get |
| 124 | `/api/groups/{}/profile` | present | get |
| 125 | `/api/groups/{}/project-link` | present | get |
| 126 | `/api/groups/{}/promote` | present | post |
| 127 | `/api/groups/{}/reconcile` | present | post |
| 128 | `/api/groups/{}/rules/{}` | present | delete |
| 129 | `/api/groups/{}/runs` | present | get — added by `parity/surfaces.rs` |
| 130 | `/api/groups/{}/runs/{}/cancel` | present | post — added by `parity/surfaces.rs` |
| 131 | `/api/groups/{}/subgroups` | present | post |
| 132 | `/api/groups/{}/typing` | present | get |
| 133 | `/api/groups/mentions/preview` | present | post |
| 134 | `/api/groups/tree` | present | get |
| 135 | `/api/harness/*` | present | get |
| 136 | `/api/harness/active/{}/activate` | present | post — added by `parity/harness.rs` |
| 137 | `/api/harness/active/{}/rollback` | present | post — added by `parity/harness.rs` |
| 138 | `/api/harness/bundles` | present | get — added by `parity/harness.rs` |
| 139 | `/api/harness/candidates/{}/approve` | present | post — added by `parity/harness.rs` |
| 140 | `/api/harness/candidates/{}/reject` | present | post — added by `parity/harness.rs` |
| 141 | `/api/harness/experiences/{}` | present | get — added by `parity/harness.rs` |
| 142 | `/api/harness/promotions` | present | get — added by `parity/harness.rs` |
| 143 | `/api/harness/runs` | present | get |
| 144 | `/api/harness/runs/{}/cancel` | present | post — added by `parity/harness.rs` |
| 145 | `/api/harness/runs/{}/resume` | present | post — added by `parity/harness.rs` |
| 146 | `/api/harness/status` | present | get — added by `parity/harness.rs` |
| 147 | `/api/intelligence/control-plane` | present | get — added by `parity/surfaces.rs` |
| 148 | `/api/jobs` | present | get — added by `parity/surfaces.rs` |
| 149 | `/api/jobs/{}/cancel` | present | post — added by `parity/surfaces.rs` |
| 150 | `/api/mcp/config` | present | get — added by `parity/surfaces.rs` |
| 151 | `/api/mcp/config/servers` | present | get — added by `parity/surfaces.rs` |
| 152 | `/api/memory` | present | delete, get |
| 153 | `/api/memory/cognitive/consolidate` | present | post |
| 154 | `/api/memory/cognitive/episodic` | present | get |
| 155 | `/api/memory/cognitive/overview` | present | get |
| 156 | `/api/memory/cognitive/procedural` | present | get |
| 157 | `/api/memory/cognitive/recall` | present | post |
| 158 | `/api/memory/cognitive/semantic` | present | get |
| 159 | `/api/memory/cognitive/working` | present | get |
| 160 | `/api/memory/facts` | present | get |
| 161 | `/api/memory/prospective` | present | get |
| 162 | `/api/memory/prospective/{}/{}` | present | post — explicit `/complete` and `/cancel` handlers in `routes/memory.rs`; owner-scoped memory repository resolves the actual intention |
| 163 | `/api/memory/reload` | present | post |
| 164 | `/api/memory/status` | present | get |
| 165 | `/api/missions` | present | get — added by `parity/surfaces.rs` |
| 166 | `/api/models` | present | get |
| 167 | `/api/models/discovery` | present | get |
| 168 | `/api/models/discovery/refresh` | present | post |
| 169 | `/api/models/free/probe` | present | post — added by `parity/surfaces.rs` |
| 170 | `/api/models/local/health` | present | get — added by `parity/surfaces.rs` |
| 171 | `/api/models/providers` | present | get — added by `parity/surfaces.rs` |
| 172 | `/api/models/providers/configure` | present | post — added by `parity/surfaces.rs` |
| 173 | `/api/models/providers/credentials-storage` | present | get — added by `parity/surfaces.rs` |
| 174 | `/api/mods` | present | get |
| 175 | `/api/mods/commands` | present | get — added by `parity/surfaces.rs` |
| 176 | `/api/mods/holds/{}/{}` | present | post — added by `parity/surfaces.rs` |
| 177 | `/api/mods/preview` | present | post |
| 178 | `/api/multimodal/capabilities` | present | get — added by `parity/office.rs` |
| 179 | `/api/multimodal/image-gen` | present | post — added by `parity/office.rs` |
| 180 | `/api/multimodal/ocr` | present | post — added by `parity/office.rs` |
| 181 | `/api/multimodal/stt` | present | post — added by `parity/office.rs` |
| 182 | `/api/multimodal/tts` | present | post — added by `parity/office.rs` |
| 183 | `/api/multimodal/voice` | present | get status + authenticated WebSocket — `routes/multimodal_voice.rs` |
| 184 | `/api/notifications/{}/read` | present | post |
| 185 | `/api/notifications/preferences` | present | get |
| 186 | `/api/notifications/read-all` | present | post |
| 187 | `/api/ops/advice` | present | get |
| 188 | `/api/ops/context-windows` | present | get |
| 189 | `/api/ops/integration-health` | present | get |
| 190 | `/api/ops/network` | present | get |
| 191 | `/api/ops/network/recheck` | present | post |
| 192 | `/api/ops/reliability` | present | get |
| 193 | `/api/peer-network/events` | present | get — added by `parity/surfaces.rs` |
| 194 | `/api/plan-mode/interview/questions` | present | post |
| 195 | `/api/plan-mode/mode` | present | get |
| 196 | `/api/policy/approvals/{}/decide` | present | post |
| 197 | `/api/policy/evaluate` | present | post |
| 198 | `/api/policy/policies` | present | get |
| 199 | `/api/projects` | present | get |
| 200 | `/api/projects/{}/agents` | present | get |
| 201 | `/api/projects/{}/approvals` | present | get |
| 202 | `/api/projects/{}/approvals/{}/resolve` | present | post |
| 203 | `/api/projects/{}/archive` | present | post |
| 204 | `/api/projects/{}/avo/iterate` | present | post — added by `parity/projects.rs` |
| 205 | `/api/projects/{}/canary/probe` | present | post |
| 206 | `/api/projects/{}/checkpoints` | present | get |
| 207 | `/api/projects/{}/checkpoints/{}/restore` | present | post |
| 208 | `/api/projects/{}/collaboration` | present | get |
| 209 | `/api/projects/{}/completion-check` | present | post |
| 210 | `/api/projects/{}/constitution` | present | get |
| 211 | `/api/projects/{}/context` | present | get |
| 212 | `/api/projects/{}/crew` | present | get |
| 213 | `/api/projects/{}/decisions` | present | get |
| 214 | `/api/projects/{}/epistemics/claims` | present | get |
| 215 | `/api/projects/{}/epistemics/claims/{}/evidence` | present | post |
| 216 | `/api/projects/{}/events` | present | get |
| 217 | `/api/projects/{}/handoffs` | present | get |
| 218 | `/api/projects/{}/handoffs/{}/accept` | present | post |
| 219 | `/api/projects/{}/join` | present | post |
| 220 | `/api/projects/{}/leave` | present | post |
| 221 | `/api/projects/{}/locks` | present | get |
| 222 | `/api/projects/{}/memory` | present | get |
| 223 | `/api/projects/{}/meta-compiler/benchmark` | present | post — added by `parity/projects.rs` |
| 224 | `/api/projects/{}/meta-compiler/compile` | present | post — added by `parity/projects.rs` |
| 225 | `/api/projects/{}/meta-compiler/hotswap` | present | post — added by `parity/projects.rs` |
| 226 | `/api/projects/{}/meta-compiler/lineage` | present | get — added by `parity/projects.rs` |
| 227 | `/api/projects/{}/meta-compiler/rollback` | present | post — added by `parity/projects.rs` |
| 228 | `/api/projects/{}/perpetual/consolidate` | present | post — added by `parity/projects.rs` |
| 229 | `/api/projects/{}/perpetual/discover` | present | post — added by `parity/projects.rs` |
| 230 | `/api/projects/{}/perpetual/goals` | present | get — added by `parity/projects.rs` |
| 231 | `/api/projects/{}/perpetual/heartbeat` | present | post — added by `parity/projects.rs` |
| 232 | `/api/projects/{}/perpetual/start` | present | post — added by `parity/projects.rs` |
| 233 | `/api/projects/{}/perpetual/status` | present | get — added by `parity/projects.rs` |
| 234 | `/api/projects/{}/perpetual/stop` | present | post — added by `parity/projects.rs` |
| 235 | `/api/projects/{}/phase` | present | post |
| 236 | `/api/projects/{}/presence` | present | get |
| 237 | `/api/projects/{}/restore` | present | post |
| 238 | `/api/projects/{}/rsi/cycle` | present | post — added by `parity/projects.rs` |
| 239 | `/api/projects/{}/self-config/infer` | present | post — added by `parity/projects.rs` |
| 240 | `/api/projects/{}/self-config/status` | present | get — added by `parity/projects.rs` |
| 241 | `/api/projects/{}/self-config/tune` | present | post — added by `parity/projects.rs` |
| 242 | `/api/projects/{}/state` | present | get |
| 243 | `/api/projects/{}/threads` | present | get |
| 244 | `/api/projects/{}/trajectories/{}/replay` | present | post |
| 245 | `/api/projects/{}/war-room` | present | get |
| 246 | `/api/scheduled-tasks` | present | get — added by `parity/scheduled.rs` |
| 247 | `/api/scheduled-tasks/{}/pause` | present | post — added by `parity/scheduled.rs` |
| 248 | `/api/scheduled-tasks/{}/resume` | present | post — added by `parity/scheduled.rs` |
| 249 | `/api/scheduled-tasks/{}/runs` | present | get — added by `parity/scheduled.rs` |
| 250 | `/api/scheduled-tasks/{}/trigger` | present | post — added by `parity/scheduled.rs` |
| 251 | `/api/scheduled-tasks/blueprints` | present | get — added by `parity/scheduled.rs` |
| 252 | `/api/scheduled-tasks/blueprints/{}/launch` | present | post — added by `parity/scheduled.rs` |
| 253 | `/api/side-effects/{}/reconcile` | present | post |
| 254 | `/api/side-effects/summary` | present | get |
| 255 | `/api/skills` | present | get |
| 256 | `/api/skills/curator` | present | get |
| 257 | `/api/skills/proposals` | present | get |
| 258 | `/api/skills/proposals/{}/approve` | present | post |
| 259 | `/api/skills/proposals/{}/reject` | present | post |
| 260 | `/api/subagents` | present | get |
| 261 | `/api/subagents/control` | present | get |
| 262 | `/api/subagents/control/{}/cancel` | present | post |
| 263 | `/api/subagents/plan` | present | post |
| 264 | `/api/subagents/scenarios` | present | get — added by `parity/surfaces.rs` |
| 265 | `/api/supervision/anomalies` | present | get — added by `parity/surfaces.rs` |
| 266 | `/api/supervision/fleet` | present | get |
| 267 | `/api/swarms` | present | get |
| 268 | `/api/swarms/{}/events/stream` | present | get |
| 269 | `/api/swarms/{}/messages` | present | get |
| 270 | `/api/system/alerts` | present | get |
| 271 | `/api/system/history` | present | get |
| 272 | `/api/system/network/interfaces` | present | get |
| 273 | `/api/system/processes` | present | get |
| 274 | `/api/system/vitals` | present | get |
| 275 | `/api/threads` | present | get |
| 276 | `/api/threads/{}/goal` | present | get |
| 277 | `/api/threads/{}/mcp-tasks` | present | get |
| 278 | `/api/threads/{}/messages/page` | present | get |
| 279 | `/api/threads/{}/move` | present | post |
| 280 | `/api/threads/{}/network-waits` | present | get |
| 281 | `/api/threads/{}/runs` | present | get |
| 282 | `/api/threads/{}/runs/{}/artifacts/archive` | present | post — added by `parity/surfaces.rs` |
| 283 | `/api/threads/{}/runs/{}/cancel` | present | post — added by `parity/surfaces.rs` |
| 284 | `/api/threads/{}/runs/{}/feedback` | present | get |
| 285 | `/api/threads/{}/runs/{}/messages` | present | get |
| 286 | `/api/threads/{}/runs/{}/verification` | present | get |
| 287 | `/api/threads/{}/runs/{}/verification/recheck` | present | post |
| 288 | `/api/threads/{}/runs/{}/workspace-changes` | present | get |
| 289 | `/api/threads/{}/runs/page` | present | get |
| 290 | `/api/threads/{}/state` | present | get |
| 291 | `/api/threads/{}/subagent-batches` | present | get |
| 292 | `/api/threads/{}/subagent-batches/{}/cancel` | present | post |
| 293 | `/api/threads/{}/subagent-batches/{}/items` | present | get |
| 294 | `/api/threads/{}/subagent-batches/{}/items/{}/retry` | present | post |
| 295 | `/api/threads/{}/subagent-batches/{}/pause` | present | post |
| 296 | `/api/threads/{}/subagent-batches/{}/resume` | present | post |
| 297 | `/api/threads/{}/token-usage` | present | get |
| 298 | `/api/threads/{}/uploads` | present | post |
| 299 | `/api/threads/{}/uploads/list` | present | get |
| 300 | `/api/threads/search` | present | post |
| 301 | `/api/user-profile` | present | get |
| 302 | `/api/war-rooms/evaluate` | present | post |
| 303 | `/api/war-rooms/trigger-policy` | present | get |
| 304 | `/api/workflows` | present | get |
| 305 | `/api/apex/mode{}` | aliased | served as `/api/apex/mode` |
| 306 | `/api/policy/approvals{}` | aliased | served as `/api/policy/approvals` |
| 307 | `/api/protocols/a2a/cards{}` | aliased | served as `/api/protocols/a2a/cards` |
| 308 | `/api/side-effects/{}` | aliased | served as `/api/side-effects` |
| 309 | `/api/skills/workshop/evolution{}` | aliased | served as `/api/skills/workshop/evolution` |
| 310 | `/api/war-rooms/{}{}` | aliased | served as `/api/war-rooms/{}` |
| 311 | `/api/war-rooms/analytics{}` | aliased | served as `/api/war-rooms/analytics` |
| 312 | `/api/workflows/runs{}` | aliased | served as `/api/workflows/runs` |

## Regenerating this matrix

```powershell
# 1. every path literal the frontend uses
node tools/extract-frontend-endpoints.mjs '<alpha>\frontend\src' alpha-frontend-endpoints.json
# 2. every route Phoenix registers
node tools/extract-phoenix-routes.mjs '<phoenix>\crates\hosts\phoenix-api\src' phoenix-routes.json
# 3. the diff
node tools/diff-endpoints.mjs alpha-frontend-endpoints.json phoenix-routes.json endpoint-diff.json
```
