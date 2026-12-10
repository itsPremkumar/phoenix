# Browser feature sweep — lane 2 (remaining workspace views)

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06
Lane: 2 of 2. The other lane (`ses_db4a0fab`) covers Bots roster, one bot
detail + settings sections, Projects, Companies, Board, Messages, Chat, War
Room, Usage, Settings and 5 sample More Views. This file records only the
other 34 registered views.

Method: this session has **no browser tool** (the Code Mode catalogue was
searched for "browser" and returned nothing), so per the task instructions each
view was swept over HTTP instead:

1. `GET http://127.0.0.1:8181/?view=<id>` for every view id from
   `frontend/src/lib/workspace-view.ts` (`VIEW_REGISTRY`, 43 ids) — all 34 in
   this lane returned 200 with the SPA shell (`<div id="root">`).
2. The section component's import graph was walked to its `src/lib` clients,
   every `get`/`send`/`req` path literal was extracted, and each endpoint was
   probed against the live server with a 20 s timeout (POST-only routes were
   probed with GET, so a 405 there is expected, not a bug).
3. Where an endpoint needs an id, a real id from the live list response was
   substituted (thread `thr_01a24b58-…`, war room `evt_01a1f91a-…`, project
   `prj_01a1f916…`, subagent batch thread, proactive candidate `pcand_383d…`,
   signal `psig_0e7c…`).
4. Every 200 response was compared against the parsing code in the view's
   client (`asList` keys, `pick` field names, envelope unwrapping). A mismatch
   there is a "broken view" even though the SPA serves.

The full frontend unit suite was green before the sweep (3424 pass, 0 fail).

## Status table (34 views)

Legend: **OK** = route serves and every probed data path answered with the
shape the client reads; **FIXED** = a provable frontend bug was found and
fixed; **BACKEND** = the client is correct but the live endpoint does not
serve the documented contract (reported, not fixed); **EMPTY** = endpoint
answered correctly but the installation has no data for it.

| View | Status | Evidence / notes |
| --- | --- | --- |
| overview | OK | `/bots`, `/projects`, `/workflows`, `/skills`, `/memory`, `/scheduled-tasks`, `/channels`, `/agents`, `/console/runs` all 200; `countOf`/`previewOf` keys match. |
| deliberation | OK | `/api/war-rooms` 200 (`{data:[…]}` handled), `/api/war-rooms/analytics` 200, room detail + transcript 200, trigger-policy 200. |
| peers | OK | `/peer-network/status`, `/peers`, `/conversations`, `/transcripts` 200. `/peer-network/invite` 503 with the explicit "peer network is disabled" refusal — an honest refusal, not a broken control. |
| external-alpha | OK | `/peer-network/transcripts?limit=20` and `/transcripts/analytics` 200; no transcripts exist yet. |
| runs | OK | `/ops/context-windows`, `/threads/{id}/runs`, `/threads/{id}/state`, `/token-usage`, run detail, run verification all 200. |
| run-inspector | OK | Shares the runs client; same endpoints verified 200. |
| files | OK | `/threads/{id}/uploads/list` 200 (`{data:[]}` handled); artifact URL 404 only because no artifact exists. |
| scheduled | **FIXED** | Every live task rendered as "manual": the route sends `schedule_kind`/`schedule_cron`/`schedule_interval_seconds`/`schedule`, but `toTask` read only `schedule_type`/`schedule_spec`. Fixed in `frontend/src/lib/scheduled.ts`; pinned by `scheduled-schedule-kind.test.mjs`. |
| subagents | OK | `/subagents` 200 (11 rows), `/subagents/control` 200, `/threads/{id}/subagent-batches` 200. Slow (≈6 s) but within the client's 60 s default. |
| skills | OK | `/skills` 200, `/skills/proposals` 200 (`{data:[]}`). Note: installed skills report `missing:true`; the UI lists them as enabled because the server still says `enabled:true` — backend data, not a client bug. |
| memory | OK | `/memory/cognitive/working` and `/semantic` 200; `reload` and the substrate routes are POST-only (405 on GET is expected). |
| agents | OK | `/agents` 200 (roles + custom personas), `/user-profile` 200. |
| vitals | OK | `/system/vitals`, `/alerts`, `/history`, `/network/interfaces`, `/processes`, `/ops/network`, `/supervision/fleet`, `/console/runs` all 200; `processes.top_cpu` matches the parser. `/ops/network/recheck` is POST-only. |
| team | OK | `/groups` (empty), `/swarms`, `/jobs`, `/arena/runs`, `/company/kanban/tasks`, `/bots/events`, `/bots/kill-switch` all 200. Group-scoped paths unexercised because no group exists. |
| channels | OK | `/channels/connections` 200 (`{connections:[],count:0}`). |
| workforce | OK | `/council/cases`, `/missions`, `/console/insights`, `/projects`, `/skills/curator`, `/ops/advice` 200. POST-only routes 405 with GET. |
| system | OK | `/commands`, `/commands/categories`, `/commands/search`, `/mcp/config`, `/mcp/config/servers`, `/plan-mode/mode`, `/supervision/fleet`, `/system/*` all 200. |
| integration | OK | `/ops/integration-health` 200, `/plugins` 200 (`{data:[…]}` handled). |
| workflows | OK | `/workflows`, `/checkpoints`, `/goals/contracts`, `/jobs` 200 (bare arrays handled by `asList`). |
| forge | OK | `/benchmarks/results`, `/benchmarks/suites`, `/evolution/ledger`, `/policy/policies` 200. |
| supervisor | BACKEND | `GET /api/autonomy/status` 200 but returns only `{sentinel,last_run,signals_total,escalations_total,escalations_open}`. `supervisor.ts` reads `supervisor.enabled`, `supervisor.loops` and `config.available`; the handler (`crates/hosts/phoenix-api-parity-ext/src/autonomy.rs::status`) never sends them, so the panel always reads "supervisor disabled", zero loops and no config. `/autonomy/sentinel/signals` 200. |
| protocols | OK | `/protocols/a2a/cards` 200 (11 cards), `/scheduled-tasks/blueprints` 200. |
| apex | OK | `/apex/status`, `/approvals`, `/goals`, `/invariants`, `/sessions` 200. `/apex/policy?profile=…` 422 for an invalid profile is the documented validation. |
| intelligence | BACKEND | `GET /api/intelligence/control-plane` 200 but returns `{plane,backend,collections,state_only,detail}`. The client expects the composed `alpha.control-plane.v1` payload (`schema_version`, `mode`, `loop_health`, `ledger`, `journal`, `capability_fabric`, `replay`, `goals`, `metrics`, `summary`), so all seven source cards render unavailable. Handler: `crates/hosts/phoenix-api-parity-rest/src/surfaces.rs::intelligence_control_plane`. |
| execution-modes | OK | `/arena/runs` 200 (empty). |
| harness-lab | BACKEND | `/harness/bundles`, `/harness/promotions`, `/harness/status` 200; `GET /harness/runs` → **501** `{"error":"listing harness runs is not implemented: no typed harness repository is wired","unimplemented":true}`. The runs panel cannot load. |
| proactive | OK | `/proactive/candidates`, `?status=…&limit=…`, `/metrics`, `/notifications/preferences`, `/notifications/receipts`, `/signals` 200; candidate `/events`, `/outcomes` and signal `/events` 200 with real ids. |
| utilities | OK | `/tools`, `/toolsets`, `/approvals`, `/approvals/review`, `/learning/graph`, `/runs/recovery`, `/sessions/search` 200. |
| runtime-config | BACKEND | `GET /api/admin/config` → **404** on the live server (the route is registered in `crates/hosts/phoenix-api/src/routes/admin_config.rs` but is not served by the running build), so the section cannot load. `/prompt-history` and `/skills/search` 200. |
| completion | OK | `/completion/checks`, `/completion/health`, `/completion/scopes` 200. |
| mods | **FIXED** | The router wraps every read in `data` (`/mods` → `{data:{chain,holds,audit}}`, `/mods/holds` and `/mods/audit` → `{data:[…]}`), but `mapFleet`/`mapHoldList`/`mapAuditPage` read the unwrapped keys. A readable empty chain rendered as "no chain was returned" and the holds/audit panels as "not reported". Fixed in `frontend/src/lib/mods.ts`; pinned by `mods-envelope.test.mjs`. |
| sentinel | OK | `/autonomy/sentinel/signals` 200 (`{signals:[],count:0}`), `/analytics?limit=10` 200, `/kinds` 200, `/escalations` 200 (`{escalations:[],count:0}`), `/reports` 200 (`{reports:[],count:0}`). |
| effects | OK | `/side-effects/summary` 200 (`by_status`, `by_level`, `unaccounted`). |
| reliability | OK | `/ops/reliability` 200 (`runs`, `completed`, `failed`, `cancelled`, `success_rate`). |

Cross-cutting note: `GET /api/companies` → **500**
`{"detail":"The company store could not be read: storage error: invalid type: string \"2026-01-01T00:00:00Z\", expected f64 at line 1 column 1337"}`.
Companies is the other lane's view, but the same endpoint backs Bots, Board,
Messages and Projects, so it is recorded here as backend-caused breakage.

## Bugs fixed (this lane)

| View | Root cause | Fix | Tests | Commit |
| --- | --- | --- | --- | --- |
| Scheduled | `toTask` read `schedule_type`/`schedule_spec` only; the live route sends `schedule_kind`, `schedule_cron`, `schedule_interval_seconds` and the display `schedule`, so `describeSchedule` fell through to "manual" for every task. | `frontend/src/lib/scheduled.ts`: read the real fields (legacy spellings still win), keep a display fallback. | `frontend/tests/unit/scheduled-schedule-kind.test.mjs` (4 tests) | `9ac35298` |
| Mods | The `/mods`, `/mods/holds` and `/mods/audit` mappers did not unwrap the router's `data` envelope, so a successful empty read rendered as an absent one. | `frontend/src/lib/mods.ts`: `unwrapData` in `mapFleet`, `mapHoldList`, `mapAuditPage`. | `frontend/tests/unit/mods-envelope.test.mjs` (6 tests) | `35e37bac` |

Both fixes were verified with the full gates: `bun run test` → 3437 pass,
0 fail; `bun run typecheck` → clean.

## Environment note

Under parallel probing (4 concurrent requests) on this host (RAM ≈95 %,
CPU ≈90 %), `/memory/cognitive/*`, `/scheduled-tasks`, `/skills` and
`/subagents` exceeded the 20 s probe timeout; re-probed sequentially all
answered in under 6 s. The UI's default timeout is 60 s, so these are host
load observations, not frontend hangs. During the final typecheck the server
temporarily stopped answering entirely (`000`) while `phoenix.exe` remained
alive; it was not restarted (per the task rules) and recovered on its own.
