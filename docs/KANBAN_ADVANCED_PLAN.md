# Phoenix Kanban — Advanced Feature Plan & Implementation Record

Goal: a kanban board that is better than Trello/Jira/Linear because its
workers are AI agents — every feature below rides the canonical plugin store
(`phoenix.kanban.core` → SurrealDB `task` table), the plugin's HTTP surface
(`/api/plugins/phoenix.kanban.core/v1`), and the `kanban_board_manage` +
`kanban_*` agent tools. No second store, no schema fork.

## What already existed before this plan

- Cards CRUD + move, 9-status workflow, priorities, assignees, progress,
  deadline, evidence, block/unblock, attachments, board events (audit log),
  board metrics, scopes (`default`, `project:{id}`, `company:{id}`), sync.
- Agent tools: `kanban_board_manage` (list/create/move/update/delete/metrics)
  + the `kanban_*` family (list/show/create/comment/heartbeat/request_review/
  request_changes/block/unblock/link/attach/attach_url/attachments).
- Ticket worker dispatch (bots pick up cards autonomously), workspace-engine
  company boards with WIP limits + automation rules + handoffs.
- Frontend: local-first board, server merge (server status wins), filters,
  drag-and-drop, keyboard nav, 12s polling + `phoenix:workspace-refresh`.

## Gaps found (and status after implementation)

| # | Gap | Status |
|---|-----|--------|
| A1 | Card rich data (dependencies, history, attachments, files, tests) was **lost on every persistence round-trip** — `TaskRow` had no columns for it | ✅ `payload` JSON column on `task` (schema + record + row mapping) |
| A2 | No time tracking | ✅ `WorkSession` per card: `start/stop` timers + manual `log_time`; `time_spent_seconds` total; heartbeat-friendly |
| A3 | No effort estimates | ✅ `estimate_hours` on the card (patch + editor + tool) |
| A4 | Dependencies were free text; no enforcement | ✅ structured `dependencies: Vec<card_id>`; moves into Review/Testing/Approval/Done are **refused** while a dependency is not Done |
| A5 | No real-time delivery (12s poll) | ✅ SSE `/events/stream` (broadcast channel in `KanbanService`, `resync` on lag) |
| A6 | WIP limits existed only in the company-workspace engine | ✅ per-board column WIP limits in the plugin (`GET/PUT /wip`), surfaced as column badges in the UI |
| A7 | Metrics had no memory | ✅ metrics snapshots on every mutation (`GET /metrics/history`, capped 400/board) → flow charting |
| A8 | No per-card timeline in the UI | ✅ card editor renders the card's history log |
| A9 | No boards overview | ✅ "Boards" strip: every known scope (default/projects/companies) with card counts, one click to open |
| A10 | No swimlanes | ✅ group-by selector: assignee / project / priority / none |
| A11 | No bulk actions | ✅ multi-select + bulk move |
| A12 | No deadline/aging signals | ✅ deadline badge + ageing highlight on cards |
| A13 | Server-backed cards could not be deleted from the UI | ✅ Delete shows for plugin-backed cards (company-work mirrors stay move-only) |
| A14 | Agent could not discover/log time, WIP, dependencies | ✅ `kanban_board_manage` gained `work_start`, `work_stop`, `time_log`, `deps_set`, `wip_get`, `wip_set` |

## Deliberately deferred (Tier 3)

- External calendar sync, saved-filter views, card templates, recurring cards,
  CFD charting UI beyond the metrics endpoint, drag-to-reorder within column.

## New HTTP surface (all under `/api/plugins/phoenix.kanban.core/v1`)

```
POST /cards/{id}/work/start?board_id=…   {who}            → card
POST /cards/{id}/work/stop?board_id=…                     → card
POST /cards/{id}/time?board_id=…         {who,seconds,note?}
POST /cards/{id}/dependencies?board_id=… {dependencies:[…]}
POST /cards/{id}/estimate?board_id=…     {estimate_hours|null}
GET  /wip?board_id=…                                      → {limits}
PUT  /wip?board_id=…          {limits:{column:limit}}     → {limits}
GET  /metrics/history?board_id=…&limit=…                  → {history}
GET  /events/stream                                       → SSE board_event|resync
PATCH /cards/{id} now also accepts estimate_hours
```

## New agent tool actions (`kanban_board_manage`)

`work_start`, `work_stop`, `time_log`, `deps_set`, `wip_get`, `wip_set`.

## Persistence rules honored

- Every new serde field has `#[serde(default)]` (old rows read back).
- One canonical store (`task` table); rich card data lives in the row's
  `payload` JSON, not a second table (arch gate G18 preserved).
- Dependency enforcement lives in the service, so the UI, the API, and the
  agent tools all follow the same rule.
