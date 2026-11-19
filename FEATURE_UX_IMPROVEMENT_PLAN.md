# Phoenix — Advanced Feature Interlinking, Navigation & UX Improvement Plan

Status: ANALYSIS COMPLETE (4 parallel deep-reads of Bots, Projects,
Company+Kanban, Messages). Implementation in progress.

## Part A — Findings (what is actually broken today)

### A1. Five features, one shell — but no unified navigation primitive
Every feature is a workspace view in `ChatView.tsx`, but cross-links are a mix of:
- canonical builders (`projectViewUrl`, `boardViewUrl`, `roomViewUrl`,
  `companyViewUrl`, `botDetailUrl` — `lib/workspace-view.ts:172-199`), used by
  only ~11 call sites;
- hand-spelled `?view=` URLs and query params everywhere else;
- nonce-based one-shot requests (`openProjectDetails`, `openProjectBoard`,
  `openRoomDetail`, `openCompany`, `openEmployeeBot`) that each reimplement
  "switch view + select target + acknowledge".
Consequence: a param rename silently breaks a link; a target is often lost.

### A2. Entity identity is inconsistent
- **Two Company systems**: core `/api/companies` (`co-*` ids) vs workspace
  plugin (`id`/`slug`). UI toggles manually; deep links can land in the wrong one.
- **Three card stores**: Company-OS goal-linked work items, plugin `company:{id}`
  cards, legacy `/company/kanban/tasks`. The board shown ≠ the board opened.
- **Room naming**: raw (`companies.rs:2854`) vs `company:{id}:{room}` (plugin).
- **Board ids**: `company-{id}` (hyphen) vs `company:{id}` (colon).

### A3. API response envelopes disagree with clients (systemic)
Every feature has "always empty / not reported" panels because the Rust route
returns `{data:[...]}` or a thin shape while the TS client reads a named key:
- Projects: `/state`, `/crew`, `/constitution`, `/war-room`, `/decisions`,
  `/events`, `/approvals`, `/locks`, `/handoffs`, `/checkpoints`,
  `/meta-compiler/lineage`, `/self-config/status`.
- Bots: `/bots/{name}/groups` (data vs rooms), `/bots/departments`,
  smoke contract, activity fields absent from `bot_json`.
- Messages: goals, links, project binding, pinned, thread, readers, search,
  reconcile, clone, group-profile fields — 15 verified mismatches.
No single shared normalization layer exists; each client re-invents `asList`.

### A4. Broken / dead controls
- `CompanyWorkspaceRoute` dead; panel buttons only switched local tabs.
- Messages "Run supervision" calls `/groups/{name}/runs` — route doesn't exist.
- Goal toggle sends `status` but backend reads `state`.
- Clone sends `new_name`, backend reads `name`, then opens a nonexistent room.
- PATCH `/projects/{id}/collaboration` detached the whole crew (FIXED).
- Reconcile hits the wrong endpoint; claim reclaim body mismatch.

### A5. Missing cross-navigation
- Bot detail: generic `ViewLink`s with no bot context; room rows / kanban tasks /
  chat threads are plain text.
- Messages: no click-through from mention, avatar, sender, or message; no link
  to run detail, pinned list, or project badge in conversation rows.
- Kanban: assignee (bot) not clickable; no `onOpenCompany`/`onOpenRoom`.
- Notifications bell: no link into Messages despite "N unread messages".
- APEX isolated from all four.

## Part B — Target architecture

### B1. One navigation primitive (reusable)
`lib/feature-navigation.ts`:
- `ENTITY` registry: `{kind, view, param, builder}` for project, board, room,
  company, bot, task, run.
- `openEntity(kind, id, options)` — single function: resolves canonical URL via
  `workspaceViewUrlFor`, pushes history, and dispatches the shell's one-shot
  request. Sections accept one generic `onOpenEntity` prop instead of five.
- `useFeatureNavigation()` hook exposing `openProject`, `openBoard`,
  `openRoom`, `openCompany`, `openBot`, `openRun`, `openTask`.
- `WORKSPACE_VIEW_PARAMS` extended: `bots:["bot"]`, `kanban:["project","card"]`,
  `messages:["room","thread"]`, `company:["company","panel"]`,
  `projects:["project","tab"]` (fixes "tab lost on reload").

### B2. One envelope-normalization layer (reusable)
`lib/api-envelope.ts`:
- `unwrap(body, keys[])` — accept `{data}`, named key, or bare array.
- `rows(body, keys[])` — always an array of record objects.
- `firstString/firstNumber/firstBool(record, keys[])`, `asRecord`.
- Migrate `lib/groups-profile.ts`, `lib/bots.ts`, `lib/bot-detail.ts`,
  `lib/project-inspector.ts`, `lib/company.ts`, `lib/kanban.ts` to use it.
- Add unit tests over recorded live responses.

### B3. Canonical entity identity (backend + frontend)
- One `company_id` namespace: core is authoritative; plugin stores `company_id`
  as an FK and exposes by both id and slug.
- One room naming: `phoenix_group.name` canonical; plugin stores an alias column
  (`company_id`, `room_name`) instead of prefixing `name`.
- One board id: `company:{id}` everywhere; Company-OS work items gain `board_id`.
- Backward-compatible readers accept both old and new names.

### B4. Contextual cross-links (UX)
- Bot avatar/name in Messages → bot profile (real route) or DM.
- Kanban assignee → bot profile.
- Notification "N unread" → Messages view (one click).
- Room rows in Bot detail → `?room=`.
- Message → project/room badges clickable.
- "Open in…" menu on every entity with all five destinations.

### B5. Backend contract alignment
- Enrich thin handlers (`/projects/{id}/state`, `/war-room`, `/crew`,
  `/constitution`, bot `/groups`, `/chat`, smoke) to emit the documented shape
  (additive fields only — no feature removal).
- Add missing `/groups/{name}/runs` route (or point client at the real one).
- Accept both goal `{status,progress}` and `{state}`.

## Part C — Implementation status

DONE (commits `4cabefc`, `2bfb34f`, `1e05cb8`, `c8ad409`, `6b132af`):
- `api-envelope.ts` + `feature-navigation.ts` reusable layers.
- Extended workspace params (bot/tab/card/thread/run).
- Company workspace buttons navigate; project→company lands in right registry.
- Bot groups/departments envelopes; group goals/links/project/clone/reconcile
  contracts; goal toggle sends `state`; LiveSubagent carries `name`.
- Company/workspace project-creation wipe bug fixed.
- `EntityLink` + contextual links: kanban assignee → bot profile, messages
  roster member → bot profile, notifications "Open inbox" → Messages.
- `npx tsc --noEmit` clean (TSC_EXIT 0).

IN PROGRESS:
- Release build with all fixes (`release_build7`, restarted after session reset).
- Backend additive contract fixes (thin `/projects/{id}/state`, `/war-room`,
  `/crew`, smoke, `/groups/{name}/runs`) — planned, source not yet changed.

VERIFIED LIVE (post-reset): health 200; projects 17, bots 23, companies 2,
groups 14, kanban cards 20, skills 26, goals 25, subagents 11,
notifications 25 — all served by the API.

## Part C0 — Original sequence
1. `feature-navigation.ts` + `api-envelope.ts` (reusable foundation).
2. Wire `openEntity` into ChatView and the five sections.
3. Migrate clients to `rows/unwrap`; fix the 15 message mismatches.
4. Add contextual cross-links (avatars, assignees, notifications, badges).
5. Backend additive contract fixes; re-run check + release build.
6. Re-seed and re-verify all features end-to-end in the browser.
