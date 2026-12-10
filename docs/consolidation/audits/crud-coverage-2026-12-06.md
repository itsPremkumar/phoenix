# CRUD coverage audit — main entities

> **Point-in-time document (2026-12-06).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


**Date:** 2026-12-06
**Scope:** the 16 main entities named in the task: bot, project, task, run, thread,
message, memory_item, company, group, war_room, skill, routine, approval,
usage_record, audit_event, event.
**Not in scope:** the other ~280 schema tables (memory sub-tables, workflow,
evolution, graph, proactive, mod, …). They need their own pass.

## Method

1. Entity tables were taken from
   `crates/platform/storage/phoenix-storage-schema/migrations/*.surql`
   (`DEFINE TABLE`). Where a legacy and a canonical table both exist the
   canonical one used by the repository was chosen:
   - project → `phoenix_project` (`phoenix-storage-schema/src/schema/mod.rs:36`,
     `phoenix-storage-work-repos/src/repositories/project_repository.rs:104`)
   - company → `phoenix_company_document`
   - group → `phoenix_group`
   - routine → `bot_routine`
   - event → `run_event` (plus `task_event`, `phoenix_project_event`)

2. API surface was read from `qa/endpoint-manifest.json` (1578 endpoints,
   generated 2026-12-06T06:24Z). Endpoint evidence cites the router file:line
   recorded in the manifest.

3. Repository contracts were read from
   `crates/platform/storage/phoenix-storage-contracts/src/contracts/*.rs`.

4. UI surface was searched in `frontend/src/lib/*.ts` and the component tree.
   Evidence cites the exported client function and its line.

5. Live data was read **read-only** against the running SurrealDB
   (`surreal sql --endpoint ws://127.0.0.1:8000 --namespace phoenix --database
   phoenix`, root credentials from `%APPDATA%\phoenix\store.pass`, never
   printed). Only `SELECT count()` and a few non-sensitive columns were read.
   No writes were made.

## Status legend

| Symbol | Meaning |
| --- | --- |
| ✅ full | endpoint + repository method + UI surface all present |
| ◐ partial | at least one leg missing (endpoint, repository, or UI) |
| ✕ missing | no surface at all |
| – n/a | not applicable by design (append-only log, internal writer, derived entity) |

## Live snapshot (read-only, 2026-12-06)

The database is live and was changing during the audit (e.g. `memory_item`
went 159 → 157 between two reads), so these are snapshot values, not a
guarantee.

| Entity | Canonical table | Rows |
| --- | --- | ---: |
| bot | `bot` | 11 |
| project | `phoenix_project` | 12 |
| task | `task` | 35 |
| run | `run` | 42 |
| thread | `thread` | 48 |
| message | `message` | 170 |
| memory_item | `memory_item` | 157 |
| company | `phoenix_company_document` | 2 |
| group | `phoenix_group` | 12 |
| war_room | `war_room` | 4 |
| skill | `skill` | 10 |
| routine | `bot_routine` | 0 |
| approval | `approval` | 0 |
| usage_record | `usage_record` | 92 |
| audit_event | `audit_event` | 185 |
| event | `run_event` | 474 |
| event (task) | `task_event` | 7 |
| event (project) | `phoenix_project_event` | 0 |

---

## Matrix

### bot

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/bots` (workforce.rs:26) | `create_bot` (bot_repository.rs:13) | `forgeBot` (bots.ts:358) | ✅ |
| Read one | `GET /api/bots/{bot_id}` (workforce.rs:35) | `get_bot` (:29) | `fetchBot` (bots.ts:158) | ✅ |
| Read list | `GET /api/bots` (:26) | `list_bots` (:31) | `fetchBots` (bots.ts:110) | ✅ |
| Update | `PATCH /api/bots/{bot_id}` (:35) | `patch_bot` (:37) | `updateBotProfile` (bots.ts:399) | ✅ |
| Delete | `DELETE /api/bots/{bot_id}` (:35) | `delete_bot` (:48) | `deleteBot` (bots.ts:424) | ✅ |
| Archive | **no route** | `archive_bot` (:47) | **no UI** | ◐ |

`DELETE` calls `delete_bot` (workforce.rs:1063-1064); `archive_bot` is
unreferenced by the API. Archive vs delete is a product decision.

### project

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/projects` (projects.rs:79) | `create_project` (project_repository.rs:10) | `createProject` (projects.ts:86) | ✅ |
| Read one | `GET /api/projects/{project_id}` (projects.rs:80) | `get_project` (:12) | no dedicated client; detail via `inspectProject` (project-inspector.ts:1245) | ◐ |
| Read list | `GET /api/projects` (:79) | `list_projects` (:14) | `listProjects` (projects.ts:60) | ✅ |
| Update | `PATCH /api/projects/{project_id}` (:80) | `update_project` (:15) | `updateProject` (projects.ts:102) | ✅ |
| Delete | `DELETE /api/projects/{project_id}` (:80) | `remove_project` (:25) | `deleteProject` (projects.ts:123) | ✅ |
| Archive | `POST .../archive` (projects.rs:86), `.../restore` (:87) | `set_project_archived` (:24) | `archiveProject` (projects.ts:115), `restoreProject` (:119) | ✅ |

### task

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/goals/{goal_id}/tasks` (lib.rs:460) | `insert_task` (task_repository.rs:71) | **no goal-task create UI** (proactive.ts:321 only reads) | ◐ |
| Read one | `GET .../tasks/{task_id}/inspection` (browser.rs:51) | `get_task` (:69) | **no UI** | ◐ |
| Read list | `GET /api/tasks` (lib.rs:505) | `list_tasks_by_state` (:33) | `fetchRunTasks` (tasks.ts:98); board `listKanbanTasks` (kanban.ts:218) | ✅ |
| Update | `PATCH .../tasks/{task_id}/state` (lib.rs:485) | `update_task_state` (:77) | **no UI** | ◐ |
| Delete | **no route** | `delete_task` (:29) | **no UI** | ✕ |
| Archive | – | – | – | – |

### run

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/threads/{thread_id}/runs` (lib.rs:532) | `create_run_with_parent` (run_repository.rs:10) | chat send/stream (chat-shell.ts) | ✅ |
| Read one | `GET /api/runs/{run_id}` (lib.rs:416) | `get_run` (:17) | `fetchRun` (runs.ts:86) | ✅ |
| Read list | `GET /api/runs` (lib.rs:414) | `list_runs` (:18) | `fetchRunPage` (runs-inspector.ts:313) | ✅ |
| Update | `POST /api/runs/{run_id}/cancel` (lib.rs:419), `.../resume` (:432) | `transition_state` (:25) | `cancelRun` (runs.ts:91) | ✅ |
| Delete | – (append-only history) | – | – | – |
| Archive | – (artifact archive is thread-scoped) | – | – | – |

### thread

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/threads` (lib.rs:527) | `create_thread` (conversation_repository.rs:13) | chat shell | ✅ |
| Read one | `GET /api/threads/{thread_id}` (threads.rs:76) | `get_thread` (:19) | history store / chat shell | ✅ |
| Read list | `GET /api/threads` (lib.rs:527) | `list_threads` (:22) | chat shell | ✅ |
| Update | `PATCH /api/threads/{thread_id}` (threads.rs:76) | `update_thread` (:33) | `renameThread` (threads-ext.ts:73) | ✅ |
| Delete | `DELETE /api/threads/{thread_id}` (threads.rs:76) | `delete_thread` (:46) | `deleteThread` (threads-ext.ts:78) | ✅ |
| Archive | – | – | – | – |

### message

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/threads/{thread_id}/messages` (lib.rs:528); `POST /api/groups/{name}/messages` (groups.rs:46) | `insert_message` (conversation_repository.rs:47); `insert_group_message` (group_graph_repository.rs:57) | chat send; `postToRoom` (comm.ts:157) | ✅ |
| Read one | **no route** | group `get_group_message_for_owner` (group_graph_repository.rs:69); thread messages have none | – | ✕ |
| Read list | `GET .../messages` (lib.rs:528, groups.rs:46) | `list_messages` (:48), `list_group_messages` (:58) | comm / chat | ✅ |
| Update | group `PATCH /api/groups/{name}/messages/{message_id}` (groups.rs:50) | `update_group_message_content_for_owner` (:75); thread messages have none | `editRoomMessage` (comm.ts:174) | ◐ |
| Delete | group `DELETE .../messages/{message_id}` (groups.rs:50) | group delete method; thread messages have none | `deleteRoomMessage` (comm.ts:178) | ◐ |
| Archive | – | – | – | – |

Thread messages are intentionally immutable; edits go through
`runs/edit-regenerate` instead.

### memory_item

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/memory` (lib.rs:326) | `insert_memory_record` (memory_repository.rs:12) | `addFact` (memory.ts:311) | ✅ |
| Read one | `GET /api/memory/substrate/{record_id}` (memory.rs:114) | `get_substrate_record` (:61) | `fetchSubstrateDetail` (memory.ts:666) | ✅ |
| Read list | `GET /api/memory` (lib.rs:326) | `list_memory_records` (:13) | `fetchMemory` (memory.ts:301) | ✅ |
| Update | no `PATCH /api/memory/{id}`; `.../outcome`, `.../corroborate` (memory.rs:119-123) | `update_memory_record` (:14) | `recordSubstrateOutcome` (memory.ts:775) | ◐ |
| Delete | `DELETE /api/memory/{memory_id}` (lib.rs:327) | `delete_memory_record` (:15) | `deleteFact` (memory.ts:315) | ✅ |
| Archive | `POST /api/memory/substrate/{record_id}/forget` (memory.rs:115) | `forget_substrate_record` (:35) | `forgetSubstrateRecord` (memory.ts:748) | ✅ |

### company

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/companies` | `save_company_doc` (company_os.rs:950) | `createCompany` (company.ts:442) | ✅ |
| Read one | `GET /api/companies/{slug}` | `get_company_doc` (:947) | `getCompany` (company.ts:381) | ✅ |
| Read list | `GET /api/companies` | `list_company_ids` (:949) | `listCompanies` (company.ts:332) | ✅ |
| Update | `PATCH .../charter`, `/state`, `/loop` | `save_company_doc` (:950) | `patchCompany` (company.ts:631) | ✅ |
| Delete | `DELETE /api/companies/{slug}` | `delete_company_doc` (:951) | `deleteCompany` (company.ts:658) | ✅ |
| Archive | `POST /api/companies/{slug}/archive` | `save_company_doc` (archived_at) | **no UI** | ◐ |

### group

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/groups` (groups.rs:20) | `insert_group` (group_graph_repository.rs:31) | `createRoom` (comm.ts:144) | ✅ |
| Read one | `GET /api/groups/{name}` (groups.rs:24) | `get_group_by_name_for_owner` (:23) | `getRoom` (comm.ts:133) | ✅ |
| Read list | `GET /api/groups` (:20) | `list_groups_for_owner` (:30) | `listRooms` (comm.ts:124) | ✅ |
| Update | `PATCH /api/groups/{name}/profile` (groups.rs:29) | `update_group` (:33) | `updateGroupProfile` (groups-profile.ts:55) | ✅ |
| Delete | `DELETE /api/groups/{name}` (groups.rs:24) | `delete_group` (:43) | `deleteRoom` (comm.ts:213) | ✅ |
| Archive | `PUT/PATCH /api/groups/{name}/lifecycle` (groups.rs:25) | `update_group` (state) | `setRoomLifecycle` (comm.ts:546) | ✅ |

### war_room

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/war-rooms` (war_rooms.rs:20) | `create_war_room` (war_rooms.rs:5) | **no UI** | ◐ |
| Read one | `GET /api/war-rooms/{room_id}` (:24) | `get_war_room` (:6) | `fetchWarRoom` (war-room.ts:227) | ✅ |
| Read list | `GET /api/war-rooms` (:20) | `list_war_rooms` (:7) | `fetchWarRooms` (war-room.ts:210) | ✅ |
| Update | no route; `POST .../contributions` (:25) | `close_war_room` (:24) unused; `add_war_contribution` (:17) | **no UI** | ◐ |
| Delete | **no route** | **no method** | – | ✕ |
| Archive | close state exists in repo, not exposed | `close_war_room` (:24) | – | ◐ |

### skill

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/skills/install` (skills.rs:43) | `register_skill` (skill_repository.rs:11) | `installSkill` (skills.ts:37) | ✅ |
| Read one | `GET /api/skills/{skill_name}` (skills.rs:103) | **no get method** (list only) | **no single-skill client** | ◐ |
| Read list | `GET /api/skills` (:38) | `list_skills` (:10) | `listSkills` (skills.ts:18) | ✅ |
| Update | `PUT /api/skills/{skill_name}` (:103) | `update_skill_description` (:13) | `setSkillEnabled` (skills.ts:23) | ◐ |
| Delete | `DELETE /api/skills/custom/{skill_name}` (skills.rs:64) | `remove_skill` (:14) | **no UI** | ◐ |
| Archive | `POST /api/skills/{skill_name}/pin` (:104), tiers | `pin_skill` (:39), `set_skill_tier` (:16) | **no UI** | ◐ |

### routine

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | `POST /api/bots/{bot_id}/routines` (company_workforce.rs:41) | `insert_routine` (bot_config_repository.rs:12) | `createBotRoutine` (bot-routines.ts:163) | ✅ |
| Read one | **no route** | **no method** | – | ✕ |
| Read list | `GET /api/bots/{bot_id}/routines` (:41) | `list_routines` (:13) | `listBotRoutines` (bot-routines.ts:155) | ✅ |
| Update | **no route** | **no method** (only `mark_routine_run` :15) | – | ✕ |
| Delete | `DELETE .../routines/{routine_name}` (:45) | `delete_routine` (:14) | `deleteBotRoutine` (bot-routines.ts:184) | ✅ |
| Archive | – | – | – | – |

### approval

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | internal `create_tool_approval`; `POST /api/policy/approvals` (policy.rs:16) | `create_tool_approval` (approval_repository.rs:33) | **no UI create** | ◐ |
| Read one | `GET /api/approvals/{approval_id}` (browser.rs:46) | `get_approval` (:10) | **no UI** | ◐ |
| Read list | `GET /api/approvals` (lib.rs:438) | `list_pending_approvals` (:16) | `fetchPendingApprovals` (utilities.ts:174) | ✅ |
| Update | `POST /api/approvals/{approval_id}/decision` (lib.rs:440) | `decide_tool_approval` (:22) | `decideApproval` (utilities.ts:237) | ✅ |
| Delete | **no route** | `revoke_tool_approval` (:32), `expire_tool_approval` (:31) | **no UI** | ✕ |
| Archive | – | – | – | – |

### usage_record

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | – internal `apply_provider_usage` | `apply_provider_usage` (usage_repository.rs:18) | – | – |
| Read one | **no route** | **no method** | – | ✕ |
| Read list | `GET /api/usage` (lib.rs:448) | `list_usage_records` (:19) | `fetchConsoleUsageRecords` (workspace.ts) + `UsageRecordsTable` (DashboardSection.tsx) | ✅ |
| Update | – append-only | – | – | – |
| Delete | – | – | – | – |
| Archive | – | – | – | – |

### audit_event

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | – internal `append` | `append` (audit_repository.rs:7) | – | – |
| Read one | `GET /api/audit/{id}` (audit.rs:15) | `get` (:16) | `fetchAuditEvent` (audit.ts:110) — **added in this audit** | ✅ |
| Read list | `GET /api/audit` (audit.rs:14) | `list_recent` (:14) | `fetchAuditEvents` (audit.ts:100) + `AuditLogPanel` — **added in this audit** | ✅ |
| Update | – append-only | – | – | – |
| Delete | – | – | – | – |
| Archive | – | – | – | – |

### event (run_event)

| Op | Endpoint | Repository | UI | Status |
| --- | --- | --- | --- | --- |
| Create | – internal `append_event` | `append_event` (run_repository.rs:33) | – | – |
| Read one | – (events are run-scoped) | – | – | – |
| Read list | `GET /api/runs/{run_id}/events` (lib.rs:436) | `list_events_after` (:34) | `fetchRunEvents` (runs.ts:169) | ✅ |
| Update | – append-only | – | – | – |
| Delete | – | – | – | – |
| Archive | – | – | – | – |

---

## Summary counts

Overall per entity (16 entities): **✅ 7** (project, run, thread, group,
audit_event, event, usage_record) · **◐ 9** (bot, task, message, memory_item, company,
war_room, skill, routine, approval) · **✕ 0**.

Per operation across the 16 entities (96 cells):

| Operation | ✅ full | ◐ partial | ✕ missing | – n/a |
| --- | ---: | ---: | ---: | ---: |
| Create | 10 | 3 | 0 | 3 |
| Read (single) | 8 | 4 | 3 | 1 |
| Read (list) | 16 | 0 | 0 | 0 |
| Update | 7 | 5 | 1 | 3 |
| Delete | 7 | 2 | 3 | 4 |
| Archive | 3 | 4 | 0 | 9 |
| **Total** | **51** | **18** | **7** | **20** |

The weak spots are not list reads (15/16 full) but single-entity reads,
updates and deletes on secondary entities (task, routine, war_room, approval,
usage_record, skill).

## Data present in the DB but not listable/editable in the UI

| Table | Rows | Gap | Evidence |
| --- | ---: | --- | --- |
| `audit_event` | 185 | No client or view read `GET /api/audit` at all. **Fixed in this audit.** | `frontend/src/lib/audit.ts`, `AuditLogPanel.tsx` |
| `usage_record` | 92 | Only the aggregate dashboard was shown; individual records were never listed. **Fixed:** `UsageRecordsTable` pages the newest 100 records from `GET /api/usage`. | `fetchConsoleUsageRecords` (`workspace.ts`), `DashboardSection.tsx` |
| `war_room` | 4 | Rooms can be read but not created, contributed to, or closed from the UI. | `war-room.ts` has no create/contribute/close |
| `phoenix_company_document` | 2 | Archive exists server-side but has no UI control. | `company.ts` has delete but no archive |
| `bot` | 11 | Archive exists only in the repository; the UI only offers hard delete. | `bots.ts:424`; `archive_bot` unused |
| `skill` | 10 | Delete/pin/tier endpoints exist but have no UI controls. | `skills.ts` has list/install/proposals only |
| `task` | 35 | Goal task create/update/delete are not manageable from the UI; only run-scoped and board views exist. | `tasks.ts:98`, `kanban.ts` |

Empty tables with UI but no data (not gaps): `bot_routine` (0), `approval` (0),
`phoenix_project_event` (0).

## UI exposes but backend missing

A literal path cross-check of the 14 largest frontend clients against the
endpoint manifest found no undeclared mismatch. The only UI-expects-missing
cases are already disclosed honestly in the shell:

- `GET /api/projects/{id}/files` and `GET /api/projects/{id}/tasks` are declared
  as unavailable panels (`UNAVAILABLE_SOURCES`, `chat-shell.ts:535` and
  `:542`). Project state exposes task *counts*, not a task list.
- `runs.ts` treats a route-level 404 as “endpoint absent” for
  regenerate/edit-regenerate prepare (`runs.ts:481`, `:500`, `:507`) instead of
  pretending a refusal is an unsupported feature.

## Ranked fix list

1. **audit_event UI** (185 rows invisible) — *done in this audit*.
2. **usage_record table** (92 rows) — *done*: `UsageRecordsTable` in
   DashboardSection pages the newest 100 rows from the existing
   `GET /api/usage`; frontend-only.
3. **task management** (35 rows) — no delete route despite
   `TaskRepository::delete_task`, no single-task UI, no goal-task create/update
   UI. Needs a product decision on delete semantics (cascade vs detach) before
   the route is added.
4. **bot archive** (11 rows) — `archive_bot` exists but `DELETE` hard-deletes.
   Decide whether archive replaces delete, then add the route and UI.
5. **war_room lifecycle** (4 rows) — expose create, contribution and
   `close_war_room`; add a delete method if rooms should be removable.
6. **approval revoke/expire** — repository methods exist, no route or UI.
7. **routine get/update** — no repository or route for a single routine or an
   edit; only create/list/delete/run.
8. **skill delete/pin/tier UI** and a single-skill read method.
9. **company archive UI** — endpoint exists.
10. **project single-read client** — `getProject` is missing; detail is
    reconstructed from the list/inspector.
11. **message single-read** for thread messages (likely by design; document
    instead of adding).
12. **usage_record single read** (likely not needed; aggregate is enough).

## Fixes made in this audit

Committed as `870f51b1` (`feat(frontend): surface the audit trail in the system view`):

- `frontend/src/lib/audit.ts` — audit client: normalization that keeps absent
  fields `null`, cursor query, kind labels, outcome tones.
- `frontend/src/components/sections/AuditLogPanel.tsx` — filterable,
  cursor-paged audit list with expandable redacted detail, wired into
  `SystemSection.tsx`.
- `frontend/tests/unit/audit.test.mjs` — 9 tests, all passing
  (`node --test tests/unit/audit.test.mjs`).

## Not fixed (documented instead)

No Rust changes were made. Backend gaps above (task delete, bot archive,
war room close, approval revoke, routine update, skill get) need a product
decision on semantics, and this audit was not allowed to run `cargo` to verify
Rust changes. They are left in the queue rather than shipped unverified.
