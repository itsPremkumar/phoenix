# Phoenix — Feature Interlinking Analysis (complete)

How Bots, Projects, Company, Kanban/Board and Messages connect today.
Every feature is a **workspace view** in one shell (`ChatView.tsx`), never a
separate app. The shell owns cross-navigation callbacks and the URL contract.

## Global navigation contract (shared by all five)
- View ids: `NavTabs.tsx:58`; sections lazy-loaded in `ChatView.tsx:198,219,226,296`.
- URL params whitelisted per view (`lib/workspace-view.ts:129`):
  `projects:["project"]`, `kanban:["project"]`, `company:["company","panel"]`,
  `messages:["room"]`. Others stripped (`:150`).
- Builders (`workspace-view.ts:172-199`): `projectViewUrl`, `boardViewUrl`,
  `roomViewUrl`, `companyViewUrl`, `botDetailUrl` (`/bots/:name`, a real route).
- One-shot requests in `ChatView.tsx`: `openProjectDetails` (:924),
  `openProjectBoard` (:962), `openRoomDetail` (:983), `openCompany` (:991),
  `openEmployeeBot` (:1002); `applyUrlTargets` (:1029) resolves URL params on
  mount + popstate. Ack props (`:3922-4055`) let sections consume requests.

---

## 1. BOTS — hub-and-spoke (explained previously)
- Reads a bot-shaped slice of the other four via `/bots/{name}/...` endpoints.
- → Projects: `projectViewUrl(row.id)` at `BotDetailView.tsx:587`.
- → Company: `companyViewUrl(row.company_id,"workforce")` at `:720`.
- → Messages: generic `ViewLink view="messages"` (no `?room=`).
- → Kanban: `kanbanTasksFor(tasks,name)` exact-assignee filter, generic
  `ViewLink view="kanban"` (no `?project=`).
- ← Company: `openEmployeeBot(handle)` (`ChatView.tsx:1002`) opens bot profile.
- ← Projects: crew rows `href="/bots/{name}"` (`ProjectsSection.tsx:1250`,
  `ProjectCrewPanel.tsx:220`).

## 2. PROJECTS — the central switchboard
Projects is the most connected view. It reads `onOpenRoom`, `onOpenProjectBoard`,
`onOpenCompany` and uses direct `<a href="/bots/{name}">` for crew.

Outbound links (all in `ProjectsSection.tsx`):
- **→ Bot (direct URL)**: crew/member rows link to `/bots/{bot_name}` (`:1250`);
  same in `ProjectCrewPanel.tsx:220`. Opens the real bot profile route.
- **→ Messages/room**: each project's room row calls `props.onOpenRoom(room.name)`
  (`:459-467`, `:621`) → `openRoomDetail` → `?view=messages&room=<name>` with
  the room selected.
- **→ Kanban/board**: "Board" button `props.onOpenProjectBoard(p.id)` (`:1168`)
  → `?view=kanban&project=<id>` with that project's board selected.
- **→ Company**: "Company" button uses the reverse attribution map
  `companiesByProject.get(p.id)[0]` → `props.onOpenCompany(company_id)`
  (`:1193-1199`, `:998-1014`) → `?view=company&company=<id>`. Only shown when the
  reverse read succeeded (honest about unknown attribution).
- **→ Thread/chat**: `onOpenThread(thread_id)` (`:1537,1596`) opens the
  conversation; also `onOpenLiveProject` (`:1506`) opens the live per-project
  control surface (`ProjectOverviewPanel.tsx:345-347`).
- **→ Inspector tabs**: "Memory" / "Conversations" open `ProjectInspectorSection`
  with the relevant tab (`:1173-1189`). Inspector is reachable from a global
  deep link `?view=projects&project=<id>`.
Inbound: Bot, Company, Kanban and Messages all call `openProjectDetails`.

### Projects deep-read — additional confirmed detail
- **17 parallel reads** in `inspectProject()` (`lib/project-inspector.ts:1242-1279`),
  each failure isolated as data, never a crash (`:93-99`).
- One-shot request + ack contract: `openProjectDetails(id, tab?)` (`ChatView.tsx:938-956`);
  callers include Messages, Kanban, Company, Workforce, GroupProfilePanel and
  BotWorkspaceRail; `onOpenProjectRequestHandled` clears the request.
- Inspector has 9 tabs (`:2115-2183`): Overview, Crew & room, Board,
  Conversations, Memory & context, Governance, Activity, Work & cost, Autonomy.
- "Live controls" → Workforce with `setFocusedProjectId(projectId)` (`ChatView.tsx:4043-4050`).
- Backend response shapes are **thinner than the frontend expects** for
  `/state`, `/crew`, `/constitution`, `/war-room`, `/decisions`, `/events`,
  `/approvals`, `/locks`, `/handoffs`, `/checkpoints`, `/meta-compiler/lineage`,
  `/self-config/status` — so most inspector panels render "not reported".
- **FIXED**: `PATCH /projects/{id}/collaboration` used to treat a missing
  `members` key as an empty roster and detach the whole crew; it now only
  mutates membership when `members` is actually supplied.
- "Delete" only archives (`delete_project` → `set_project_archived(true)`), no
  real removal route exists; Archive and Delete are the same operation.
- Instructions subsystem (`/projects/{id}/instructions`) is stubbed
  (`unavailable()`); effective instructions live in `project.description`.
- APEX has zero project links in either direction; no project-scoped file/task
  enumeration route exists.

## 3. COMPANY — the org layer, links out to everything
`CompanySection.tsx` receives four callbacks (`:90-101`) and forwards them to
its panels (`:270-277,324-331,437-450`).

Outbound:
- **→ Bot**: employee handle is `<Link href={botDetailUrl(e.agent_handle)}>`
  (`CompanySection.tsx` employee row; import at `:47`) → `/bots/{handle}` real
  route. Also `onOpenEmployeeBot` (`:437`) and `onOpenBots` (`:441`) for the
  in-workspace quick panel and the Bots section.
- **→ Project**: each project row calls `props.onOpenProjectDetails(id)`
  (`:448`) → project full read.
- **→ Kanban**: `props.onOpenProjectBoard(projectId)` (`:449`) → that
  project's board.
- **→ Messages/room**: `GroupsPanel` calls `props.onOpenRoom(name)` (`:453`) →
  `?view=messages&room=<name>`.
- **→ Company workspace panel**: `onOpenCompanyWorkspace` navigation (`:188`)
  for the plugin-owned workspace (bots/projects/cards/rooms per company).
Note: **two company systems coexist** — `/api/companies` (core) and the
workspace plugin `/api/plugins/phoenix.company.workspace/v1`. `CompanySection`
uses the core list; `CompanyWorkspacePanel` uses the plugin. They are not
unified in one list — a seeded company in one does not automatically appear in
the other.

## 4. KANBAN / BOARD — project-scoped, links back to Projects
`KanbanSection.tsx` receives `onOpenProjectDetails` and the one-shot board
request (`:104,114`).

Outbound:
- **→ Project**: a card carrying `projectId` renders a button
  `props.onOpenProjectDetails(c.projectId)` (`:1020-1026`), with
  `event.stopPropagation()` so it doesn't open the card editor. The board's
  project filter also has "open the filtered project" (`:762-765`).
Inbound: Projects "Board" button, Company "board" callback, Bot "Open Board".
The board is filtered by `?project=<id>`; without it, it falls back to "Default
board". Cards can move across lanes; `assignee` is the link to bots but is a
plain string (no click-through to a bot profile) — a gap.

### Company/Kanban deep-read — structural findings
- **Two company systems are not unified**: Company OS (`/api/companies`, core
  `phoenix_company_document`, CompanySection "company-os") vs the workspace
  plugin (`/api/plugins/phoenix.company.workspace/v1`, KV snapshot + sync into
  `phoenix_project`/`phoenix_group`/`agent_message`). UI toggles between them.
- **Three card stores**: Company-OS work items (goal-linked TaskRows), plugin
  cards (`company:{id}` board), legacy `/company/kanban/tasks`. The board shown
  in a project inspector can differ from the one "Open this board" opens.
- **`CompanyWorkspaceRoute` was dead code**; the panel's "Open Projects /
  Board / Messages" buttons only switched a local tab because `onNavigate`
  was never supplied. FIXED: ChatView now passes `onOpenCompanyWorkspace`
  that navigates to the real top-level view with the target id/room.
- **Project → Company deep link landed in the wrong registry**: request skipped
  while the workspace-plugin directory was active. FIXED: switch to
  `company-os` directory when a core company id request arrives.
- Room naming differs: Company OS uses raw names, plugin uses
  `company:{id}:{room}` — cross-view room links can miss.

### Bots deep-read — additional findings
- Bots UI is NOT one `BotsSection.tsx`; it is ChatView + `BotGallery.tsx` +
  `BotOpsSection.tsx`, plus the `/bots/:name` detail route.
- Bots → Projects: `createProject(name, instructions, [{name, role:"lead"}])`
  from the bot panel, then `setView("projects")`.
- Bots → Company: employment rows link via `companyViewUrl(id,"workforce")`.
- Bots → Kanban/Messages: read-only filtered views + generic `ViewLink`s
  (no room/card deep link).
- **FIXED**: `/bots/{name}/groups` returns rooms under `data` while the client
  read `rooms` — the Groups section was always empty.
- **FIXED**: `/bots/departments` returns `{data:[{department}]}` while client
  read `{departments:[]}`.
- Remaining: `bot_chat` hardcodes empty history; smoke-probe response contract
  differs; activity fields absent from `bot_json`; no cross-navigation from
  Messages/Kanban/Skills/APEX back to bots.

## 5. MESSAGES — three mailboxes in one view, links to Projects
`MessagesSection.tsx` receives `onOpenProjectDetails` (`:375`), the one-shot
room request (`:367`), and an internal `openRoom(name)` (`:2492,2557,3736,4485`).

Outbound:
- **→ Project**: `onOpenProjectDetails={props.onOpenProjectDetails}` is passed
  down to `MessageItem`/sub-panels (`:3692,4132`), so a project-tagged message
  can open the project hub.
- **→ Room (internal)**: clicking a room/child/group calls `openRoom(name)`,
  which sets `roomOpenRequest` + `?view=messages&room=<name>`; clone/share flows
  also re-open via `props.onOpenRoom` (`:4131`).
Inbound: Projects room row, Company GroupsPanel, Bot "Open Messages" generic.

Three messaging systems are shown in one screen but are **not unified**:
1. group rooms (`/api/groups/*`) → Groups chip,
2. thread-scoped agent messages (`/api/threads/{id}/agent-messages/*`) → A2A /
   A→U chips,
3. A2A plugin records → A2A attribution on individual messages.
Filters: All / Unread / Groups / A2A / A→U / Decisions / Blockers, computed by
`matchesFilter` (`:1100-1187`) from the loaded conversations.

## Gap summary (what is NOT properly linked)
1. Bot → Messages and Bot → Kanban use generic section links, not room/card targets.
2. Kanban card `assignee` (bot name) is not clickable to a bot profile.
3. Company core list vs Company Workspace plugin list are two separate stores.
4. Messages room→project works, but Bot page's room list has no `?room=`.
5. Only ~11 call sites use the canonical deep-link builders; the rest are
   hand-spelled URLs/params, so a rename can silently break a link.
