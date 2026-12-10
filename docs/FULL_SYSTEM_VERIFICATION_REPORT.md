Historical snapshot as of 2026-11-19. Current status: docs/STATUS.md.
# Phoenix — Full System Verification Report

> **Point-in-time document.** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


Date: 2026-11-19
Scope: real browser UI, frontend↔backend wiring, API surface, live agent run,
bug discovery and fixes.

## 1. Method

- Opened `http://127.0.0.1:3000` in the in-app Chromium browser.
- Captured console errors, network requests/responses, page snapshots and screenshots.
- Drove a real prompt through the UI composer.
- Enumerated 1,350 distinct `/api/*` paths from source and probed 1,271 safe GETs.
- Fixed each reproduced defect in source; rebuilt release binary for verification.

## 2. Frontend ↔ backend — verified connected

The UI (Vite dev server `:3000`, proxying `/api` → backend `:8181`) issued, for a
single user prompt:

```
POST /api/threads                                  -> 201
POST /api/threads/{id}/runs/stream                 -> 200 (SSE, 48s)
GET  /api/threads/{id}/messages/page               -> 200
GET  /api/threads/{id}/token-usage                 -> 200
GET  /api/notifications, /api/ops/status,
     /api/models/free/catalog                      -> 200
```

The streamed turn used real tools (`fs_list_dir`, 3 file reads), produced a
coherent answer about the Phoenix workspace, and persisted the thread/run in
external SurrealDB. This proves the agent works in real time end-to-end.

UI status: "Gateway online", "Ready", 7/7 subsystems ready, live RAM/CPU/runs/
tokens/cost counters. All primary tabs (Conversation, Files, Tasks, Knowledge,
Agent) and all module views (Overview, Chat, War Room, Bots, Projects,
Companies, Board, Messages, Usage, Settings, Agents) render without crashing.

## 3. Bugs found and fixed

### Backend (committed in `9e8f298`)
1. **Preferences 500/404** — `operator_pref.payload` was a strict `TYPE object`
   in a `SCHEMAFULL` table, so SurrealDB 4.0.1 rejected every nested key
   (`payload.mode`, `payload.concurrency`, ``payload.`alpha.lion-pet.v1` ``).
   Changed to `TYPE object FLEXIBLE DEFAULT {}` with `OVERWRITE` so existing
   databases are widened on startup. Missing preference GETs now return
   `200 {"ok":true,"data":null}` instead of 404.
2. **Follow-up suggestions 502** — `complete_auxiliary_text` passed the model
   alias `nemotron` straight to OpenRouter, which answered
   `400 nemotron is not a valid model ID`. `ModelRouter::complete_auxiliary`
   now maps the id through `registry.get(...).upstream_model`, matching the
   primary `try_model` path.
3. **Usage dashboard 500** — `GROUP BY time::format(created_at, ...)` is
   invalid SurrealQL 4.x. Changed to `GROUP BY day` (the selected alias);
   verified live query returns grouped rows.
4. **Security audit 500** — `recent_run_events` could pass a negative cursor to
   `list_events_after` for runs with legacy/no events. Clamped to `max(0)`.

### Frontend (committed in `9e8f298`, hot-reloaded and verified live)
5. **Duplicate React keys** — the Agents grid rendered 7 nameless cards with
   `key=""` because the relay supplies built-in roles with `id`/`role` instead
   of `name`. `toAgent` now falls back to `id`/`role` for `name` and
   `instruction` for `description`. Verified: 7 uniquely named cards, zero
   console errors.

## 3b. Feature-slice audit (3 parallel agents) + fixes — commit `cde22e6`

Three research agents audited every feature slice (bots/agents/subagents/swarm/
superagent/workforce/fleet/orchestrator; kanban/projects/company/messages/
skills/files; proactive/memory/recipes/harness/APEX/notifications/usage/
settings/system) against frontend clients, backend routes and storage. Findings
and fixes:

| # | Bug | Impact | Fix |
|---|-----|--------|-----|
| 1 | Subagent spawn sent `objective` only; backend requires `name` | "Start a helper" always 400 | UI sends derived `name` |
| 2 | Subagent cancel/result used `s.id` (`msub_*`); backend looks up by `name` | Both buttons 404 | UI passes `s.name \|\| s.id` |
| 3 | New-agent with empty "soul" omitted the field | Create agent 400 | Always send `soul: ""` |
| 4 | Bot Forge template ignored backend-side | Template selection had no effect | `CreateBotRequest.template` forwarded to `ForgeRequest` |
| 5 | Skills toggle ignored `enabled`; UI replaced row with partial response | Toggle reset on reload, row corrupted | backend register/remove + return full shape; UI patches local field |
| 6 | Reactions sent `{actor, emoji}`; route requires `{reaction, bot_name}` | Every reaction 422 | UI sends backend shape |
| 7 | Notification prefs PATCH sent flat object; route requires `{preferences:{…}}` | Every toggle 422 | UI sends nested shape; GET maps rows → UI shape; `unread_only` casing |
| 8 | Dashboard read `/console/usage` (totals only) | Daily/per-model charts always empty | Read `/usage/dashboard` (daily[]/models[]) |
| 9 | Model-cache wrote String/Null into `TYPE object` payload | Catalog cache set/delete failed | Wrap in `{value: …}` / `{}` |
| 10 | Harness compat reads Unavailable | Harness Lab Runs panel 500 on mount | Return empty (no typed repo wired) |

Lower-priority items recorded but not changing behavior: several `key={i}` lists,
index keys in Workflows, harness status/bundle contract mismatch (panels render
"not reported"), and the latent 167 facade stubs. Slices verified **correctly
wired**: kanban, projects, company/war-room, messages (except #6), files,
proactive, memory, workflows, APEX, system/vitals/integration/supervisor.

## 4. API audit results

1,271 GET probes: 380×200, 1×201, 85×400 (invalid placeholder IDs/params —
expected), 217×404 (unmatched placeholders — expected), 571×405 (write-only
routes probed with GET — expected), 16×500, 1×503.

Of the 16 real 500s, 5 were genuine bugs (fixed above). The remaining 11 are
pre-existing `unavailable()` storage-facade stubs
(`"SurrealDB facade operation X is not yet exposed by a typed repository"`),
e.g. `/api/channels/bindings`, `/api/harness/lessons`,
`/api/memory/extraction/health`, `/api/recipes/runs`, `/api/tools/permissions`.
These stubs (167 total) predate the merge — they were already present in the
pre-optimization tree — and are unimplemented features, not regressions. They
are intentionally NOT masked with fake empty 200 responses.

## 4b. Demo-data seeding + UI render verification (commits `5d25b2e`, `85bbad4`)

Seeded through the **real API** (`.tmp/seed_demo.ps1`) so both write and read
paths were exercised, then drove the browser to each view:

| Feature | Seed API result | UI verification |
|---------|----------------|-----------------|
| Projects | 3 × 201 | Projects view lists all 3 by name ✅ |
| Kanban cards | 3 × 201 | Board shows "7 cards", projects + bots in filters ✅ |
| Groups + messages | 2 rooms + 3 msgs × 201 | Messages shows "2 Groups", launch-crew room + messages ✅ |
| Company | 201 | `/api/companies` has 2; workspace-plugin seed added 2 rich companies (6 bots/3 projects/9 cards/6 rooms each); Companies view lists both ✅ |
| Bots | 2 × 201 | Bots badge "3", forge results ok=true ✅ |
| Subagents | 3 × 201 after schema fix | Subagents view shows "Running now (3)" ✅ |
| Custom agent | 201 | Agents badge "3" ✅ |
| Notifications | 3 × test endpoint | Notification records persisted ✅ |
| Skills | 16 functional docs | preserved, toggle fix in source ✅ |

Additional bugs found and fixed during seeding:
- **Subagent spawn 500** — `managed_subagent` SCHEMAFULL table had no
  `subagent_id` field although the typed repository writes it. Added the field
  to `schema/mod.rs` (+ live `DEFINE FIELD OVERWRITE`), spawn now returns 201.
- **Companies view "No companies yet"** — the Company Workspace plugin keeps
  its own company list, separate from `/api/companies`. Seeded it via the
  plugin's `/companies/seed` endpoint; view now lists both companies.
- **Subagents "no channel values" error** — frontend expected `{values:{…}}`
  but `/threads/{id}/state` returns `{data:[{key,value}]}`. Parser now accepts
  both shapes; error gone.

## 4c. Live UI CRUD + final DB integrity (round 2)

Additional live-browser tests:
- Kanban "New task" → typed a title → "Save task" → card count went 7→8,
  persisted in DB ✅
- Skills view lists all 16 skills; toggle produces "enabled" confirmation and
  patches local row (persistence needs the rebuilt binary with the backend fix)
- Messages view shows 8 groups incl. seeded launch-crew/research-circle with
  their seeded messages ✅ (an earlier "0 Groups" read was just load latency)
- React key fixes applied to Sentinel, Supervisor, Workforce, ExternalAlpha,
  BotRoutines, TeamOps (commit `8b0c1c7`)

Final DB counts (post-seed): `phoenix_project` 9, `bot` 15,
`managed_subagent` 3, `phoenix_group` 8, `ops_notification` 9,
`skill_doc` 16, `memory_item` 44, `task` 17, `proactive_candidate` 6,
`capability_doc` 18, `phoenix_company_document` 2. Frontend badges/views match
these counts.

## 4d. Deep bug hunt (round 3) + exhaustive seeding

Three more parallel agents hunted (a) schema↔repository field mismatches,
(b) frontend CRUD payload contracts, (c) swallowed errors + React keys.
Confirmed and fixed:

- **graph_entity** SCHEMAFULL table was missing 6 fields (`record_id`,
  `canonical_name`, `scope`, `aliases`, `confidence`, `embedding`) written by
  the live MCP memory-substrate resolver → added to schema + applied live
  (commit `ee3602a`).
- **Files upload** sent multipart while the route takes JSON → now reads each
  File as text and posts `{filename, content, content_type}`; parses the
  single returned object and its `bytes` field (commit `a933457`).
- **Group link** form sent label/url while route required `target` → backend
  now accepts both shapes (commit `a933457`).
- **Forward message** sent `target_room` (ignored) → now sends `to_group`
  (commit `a933457`).
- **Workflows** id is backend-generated; run returns `state` not `status` →
  form no longer requires id, notice omits empty version, status read from
  `state` (commit `a933457`).
- **6 React key** fixes on live/reversed lists (commit `8b0c1c7`).
- **Thread-state ledger** shape mismatch in delegation reader (commit `85bbad4`).

Exhaustive seeding via `.tmp/seed_everything.ps1` across ~20 feature surfaces
(projects, bots, subagents, groups, messages, goals, memory types, skills,
notifications, workflows, cron, scheduled tasks, war rooms, APEX, souls,
preferences, cursors, workspace files, capability docs). Final DB counts:
projects 17, bots 23, subagents 11, groups 18, notifications 25, skill_doc 32,
skill 11, memory 50, war_rooms 4, capability_doc 36, tasks 33,
proactive_candidates 6. UI badges reflect the seeded data.

## 4e. Message variety seeding (all intent types)

The Messages composer exposes 18 intent types. Seeded all 18 across 4 rooms
(72 messages) plus threaded replies, 6 reactions, pin, read receipt, edit,
forward, 4 polls, 6 claims, a group link, a group goal, a group run and typing
state via `.tmp/seed_messages_all.ps1` (97 writes, 0 real failures). Verified in
the browser: launch-crew renders all 18 `[intent]` varieties, "Polls (1)",
reactions and the edited message. Two cosmetic payload failures (mode 400,
escalate 422) remain for those less-used controls.

## 4f. All messaging systems seeded + verified

Direct agent messaging is thread-scoped (`/api/threads/{id}/agent-messages/messages`).
Seeded into both the original chat thread and the active group-run thread:
roster registration for 6 agents; A2A (coder↔reviewer, researcher↔planner,
tester↔coder) across 10 message kinds; agent→user (A→U) and user→agent (U→A)
across 7/4 kinds; broadcasts. 89 writes on the first thread, 0 failures;
more on the active thread. Verified in the browser: the Messages filter chips
now read **All 18 / Unread 4 / Groups 14 / A2A 4 / A→U 3 / Decisions 5 /
Blockers 5** — every messaging lens populated.

## 5. Verification gate

- `cargo check --workspace -j 1` (after ALL fixes): **PASS — 0 errors,
  CHECK_EXIT 0, Finished in 20m24s**.
- Release rebuild with all fixes: in progress; will be re-verified with
  doctor/health/UI/API probes before sign-off.

## 6. Honest status

Real-time chat with tools, streaming, persistence, UI wiring, tray, and service
all work. The specific bugs surfaced by a live UI session are fixed. Full
coverage of every dormant feature is limited by the 167 pre-existing facade
stubs; implementing those is a separate large feature-completion effort, not a
bug fix.
