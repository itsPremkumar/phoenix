# Browser Feature Sweep

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-12-06 · Live UI: http://127.0.0.1:8181/ · Browser: OpenCode in-app browser
(chromium) driven through Code Mode `tools.browser.*` (snapshot, console, network,
evaluate). The backend was never restarted and no operator config was edited.

## Method

Each view was opened one at a time, waited on, then measured with:

- an accessibility snapshot / `document.body.innerText` for what rendered,
- `tools.browser.console` for console errors (filtered to the visit's time window),
- `tools.browser.network.list` for failed requests (`statusCode >= 400`),
- a text scan for visible broken states (`error`, `failed`, `unavailable`, `Cannot read`, …).

The live server serves `frontend/dist`. At the start of the sweep that bundle was
from 05/12 and older than the source tree (e.g. it did not contain the bot settings
panel that exists in `frontend/src`). The sweep records what the live build did;
each defect was then reconciled against the current source. After fixes the
frontend was rebuilt (`bun run build`, dist is gitignored) and the affected view
re-measured in the same browser.

## Per-view results

| # | View | URL | Status | What rendered | Console errors | Failed requests | Broken states |
|---|------|-----|--------|---------------|----------------|-----------------|---------------|
| 1 | Bots roster | `/?view=bots` | works | 11 bot profiles, filters, team-ops tab, fleet health strip | `/api/companies` 503 | `GET /api/companies` 503 | none in-view; kill-switch banner reports the backend crash loop |
| 2 | Bot detail | `/bots/copywriter` | partial | header, capabilities, projects, company employment, board tasks, routines, model config, screen takeover | `/api/companies` 503 | `GET /api/companies` 503 | settings sections (General/Instructions/Chat/Memory/Voice/Tools/Plugins/Providers/Safety) and Logs absent from that build — stale dist, present in source |
| 3 | Projects | `/?view=projects` | works | project list, templates, create form | `/api/companies` 503 | `GET /api/companies` 503 | company list error disclosed inline |
| 4 | Companies | `/?view=company` | partial | Company OS directory | `/api/companies` 503 | `GET /api/companies` 503 | the stale build showed the "No companies yet" empty state while the read failed; current source renders an ErrorBox instead |
| 5 | Board | `/?view=kanban` | works | 31 cards, 7 done, project/agent/company filters | `/api/companies` 503 | `GET /api/companies` 503 | none |
| 6 | Messages | `/?view=messages` | partial | filter rail, External · Phoenix Link panel, empty conversation state | `/api/companies` 503 | `GET /api/companies`, `GET /api/phoenix-link/messages`, `GET /api/phoenix-link/identity` all 503 | Phoenix Link unavailable on this install; source keeps link errors separate from an empty inbox |
| 7 | Chat | `/` | works | conversation shell, composer, sidebar | none | none | none — sent `Reply with exactly: phoenix-ok`; assistant answered exactly `phoenix-ok` |
| 8 | War Room | `/?view=warroom` | works | preview-labelled enterprise board, live coordination, "No room selected" | `/api/companies` 503 | `GET /api/companies` 503 | none; preview vs measured is labelled |
| 9 | Usage | `/?view=dashboard` | works | agent status, workers, subagents, run history | `/api/companies` 503 | `GET /api/companies` 503 | none; a past run's `failed` status is real data |
| 10 | Settings | `/?view=settings` | works | identity, workspace profile, feature flags, diagnostics | `/api/companies` 503 | `GET /api/companies` 503 | none |
| 11 | More Views — Overview | `/?view=overview` | works | registry overview | `/api/companies` 503 | `GET /api/companies` 503 | none |
| 12 | More Views — Team Ops | `/?view=team` | works | groups/swarms/jobs, empty rooms state | `/api/companies` 503 | `GET /api/companies` 503 | none |
| 13 | More Views — Workforce | `/?view=workforce` | **broken** | error boundary: `Cannot read properties of undefined (reading 'length')` | `TypeError: Cannot read properties of undefined (reading 'length')` in `WorkforceSection` | `GET /api/companies` 503 | whole section replaced by "Something went wrong: workforce" + Reload |
| 14 | More Views — Vitals | `/?view=vitals` | works | subsystem readings | `/api/companies` 503 | `GET /api/companies` 503 | company-store failure disclosed inline |
| 15 | More Views — System | `/?view=system` | works | status, shortcuts, apps | `/api/companies` 503 | `GET /api/companies` 503 | provider `openrouter` request failure disclosed inline (backend/network state) |

## Cross-cutting failures (not frontend bugs)

- `GET /api/companies` → **503** on every view. Body: `Request failed (HTTP 503). The
  company store could not be read: storage error: invalid type: string
  "2026-01-01T00:00:00Z", expected f64 at line 1 column 1337`. This is a backend
  storage/data fault; the frontend discloses it where it reads the list.
- `GET /api/phoenix-link/messages`, `GET /api/phoenix-link/identity` → **503** on the
  Messages view. Phoenix Link is unavailable on this installation.
- System view reports `provider openrouter failed: error sending request for url
  (https://openrouter.ai/api/v1/chat/completions)` — provider connectivity, not UI.
- Voice controls are disabled by configuration (`voice.enabled=false`).

## Frontend bugs found and fixed

### 1. Workforce view crashed on the real war-room payload

- **Symptom (live browser):** `TypeError: Cannot read properties of undefined
  (reading 'length')`, whole view replaced by the error boundary.
- **Root cause:** `GET /api/projects/{id}/war-room` answers exactly
  `{project_id, phase, open_conflicts, pending_handoffs, recent_events}` (verified
  against the live route). `WarRoomSnapshot` declared `members`, `active_locks`
  and `events` as required arrays, and `WorkforceSection` dereferenced
  `warRoom.data.members.length`, `.active_locks.length`, `.events.length`
  unguarded. After fixing those, the rebuilt UI exposed the same class of defect
  on `metaLineage.data?.pareto_frontier.map(...)`: the lineage route answers
  `{project_id, active_revision, revisions, benchmarks, hotswaps}` with no
  `pareto_frontier`.
- **Fix:** `reportedList()` in `src/lib/workforce.ts` keeps "the Gateway sent no
  list" apart from "the Gateway sent an empty list"; `WarRoomSnapshot` now models
  the fields the route actually reports as optional; the Workforce panels render
  an explicit "not reported" line instead of a fabricated zero or a crash.
- **Test:** `frontend/tests/unit/workforce-war-room-contract.test.mjs` (6 tests,
  written red first).
- **Verified:** `bun run build` + hard reload of `?view=workforce` in the browser:
  the error boundary and the `Cannot read properties of undefined` console error
  were gone. The Gateway then went down mid-sweep (`ERR_CONNECTION_REFUSED` on
  `127.0.0.1:8181`), so the individual panels could not be re-walked; no backend
  restart was performed, per instructions.

## Verification

- Baseline full unit suite before changes: **3419 pass, 0 fail** (`node --test
  tests/unit/*.test.mjs`, exit 0).
- Every suite that touches Workforce after the fix: **98 pass, 0 fail**
  (workforce honesty/picker/contract, use-async-read, project inspector/overview,
  design tokens, project deep links).
- `bun run typecheck`: no error in any changed file. (A concurrent session's edit
  to `SwarmRunBoard.tsx` currently fails TS2741 `notStarted`; that file is not
  mine and is untouched by this sweep.)
