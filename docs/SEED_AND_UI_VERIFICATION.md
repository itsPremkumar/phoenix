# Seed + UI Verification — 2026-11-20

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


## Service state
- `phoenix serve` running (PID 27104), `/api/health` → `{"status":"ok","version":"0.1.0"}`
- External SurrealDB on `ws://127.0.0.1:8000` reachable, namespace `phoenix`, db `phoenix`
- Frontend compiled dist served by API on `:8181`; Vite dev server on `:3000`

## Seeding
- Ran `.tmp/seed_everything.ps1` (comprehensive write-endpoint seeding).
- Result: **107 successful writes, 79 rejected** (rejections are mostly 409
  already-exists, wrong-ID 404, or payload-shape 400/422 from stale seed targets —
  the seed script was written for an earlier API).
- Genuine data landed across: unification defaults (20), brain files, goals,
  missions, departments, groups/messages/polls/rules, company extras, APEX
  sessions/goals, souls, preferences, cursors, E-STOP, notifications.

## DB counts (verified via surreal CLI)
- `phoenix_project` 17, `bot` 23, `managed_subagent` 11, `agent_message` 131,
  `skill` 11, `memory_item` 50, `goal` 45.

## API verification (shell path, 200 + item counts)
- `projects` 17, `bots` 23, `subagents` 11, `companies` 2, `goals` 45,
  `skills` 26, `swarms` 12, `groups` 14, `missions` 4, `commands` 109,
  `brain/files` present, `ops/status` present, `notifications` 45 with
  preferences + valid_types, `notification-preferences` `{all: enabled}`.

## UI verification (in-app browser, built frontend on :8181)
Rendered and confirmed with live data:
- **App shell**: full nav (Overview, Chat, War Room, Bots, Projects, Companies,
  Board, Messages, Usage, Settings, More Views), "Gateway online", 45 unread
  notifications bell, 23 agents available.
- **Projects view**: all 17 seeded projects with names, descriptions, states,
  crew-type filter chips ("All (17)"), scope filters.
- **Companies view**: both seeded companies (Northwind Robotics, Helios Studio)
  with 6 bots / 3 projects / 9 cards / 6 rooms each.
- **Fleet health**: 23 bots seen, health score 1.00 (measured timestamp).
- **Chat composer**: model selector, subagent mode, APEX, attachments, project inspector.

## Known browser limitation
The in-app browser reaches the API through a proxy that intermittently returns
502 for some assets/endpoints (CSS asset, `/api/bots`, `/api/groups`, etc.).
The same endpoints return 200 with data from the shell. The app handles these
failures honestly ("roster read failed — not empty", connectivity "not
reported"), which is the intended behavior. This is an environment/proxy
issue, not an application defect. Pixel screenshots also require a visible
desktop window; DOM/accessibility snapshots were used instead.

## Conclusion
Seed data is present in the external DB and flows through the real API into
the UI for the major feature surfaces. Backend is healthy. In-browser 502s are
proxy-related. Final binary (with all 11 rounds of fixes) is still building.

## Stale seeded swarms (follow-up, 2026-12-06)

The write-endpoint seeder also admitted coordinator swarms (`POST /api/swarms`)
without the follow-up `POST /api/swarms/{id}/run-async`. Four of them survive in
`planning` with one pending task each and sit in the chat Tasks board forever:
objectives `Seeded swarm goal 1`..`4`, one `Coordinator swarm` per goal, ceiling 1.

They are demo residue, not a scheduler failure. Read back from the store:
goal and swarm are both `planning`, the task is `pending` with no `assigned_bot`,
and there is no `task_swarm` edge, plan revision or swarm run. `seed/*.surql`
never creates them - the seed importer only imports those files, and none of
them mentions a swarm or goal.

Identify them read-only with the SurrealDB CLI:

```sql
SELECT record_id, name, state, max_concurrency, goal_id, created_at FROM swarm WHERE state = 'planning';
SELECT record_id, description, state FROM goal WHERE state = 'planning';
```

Clean up:

- Start them if the work is wanted: Team Ops -> Swarms -> Run, or
  `POST /api/swarms/{swarm_id}/run-async` (it activates the planning goal).
  `POST /api/swarms/{swarm_id}/start` now does the same activation.
- Discard them if they are demo residue: `GET /api/swarms/recovery` lists a
  planning goal while no live swarm owns it, and
  `POST /api/swarms/recovery/{goal_id}` with `{"action":"discard"}` cancels a
  never-started swarm with reason `discarded before start` and cancels the goal.
  Team Ops -> Swarms -> Cancel is the equivalent single-swarm action, but it
  leaves the goal planning; the recovery discard cleans up both.

