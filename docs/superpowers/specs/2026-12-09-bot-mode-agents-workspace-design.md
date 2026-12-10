# Phoenix Agents Workspace 2.0 - Design

> **Point-in-time document (2026-12-09).** This file is a dated historical snapshot and may not match current code. For current behaviour see `docs/ARCHITECTURE.md`, `docs/STATUS.md`, and the code itself.


- **Date:** 2026-12-09
- **Status:** Approved in conversation (scope B). This file records the design.
- **Related:** `docs/superpowers/plans/2026-12-06-agent-feature-roadmap.md`
- **Implementation plan:** `docs/superpowers/plans/2026-12-09-bot-mode-agents-workspace-foundation.md`

## Intent and why

Bot Mode today is a card wall (`BotGallery`) plus a long read-only survey page
(`/bots/:name` -> `BotDetailView`) with settings buried inside it. It is complete
but hard to use: there is no single agent home, no persistent roster, and no clear
hierarchy between "who is working", "what needs me" and "where do I configure this".

The redesign gives agents one workspace while reusing every existing panel. It is
a re-shell, not a rewrite.

## Goals

- One agent-centric home: roster, attention, agent hub, settings, chat, routines.
- Reuse every existing panel and route; no identifier changes.
- Honest states: a failed read never renders as "no agents"; absence stays
  "not reported", never zero.
- A professional, calm, dark-first visual language built on Phoenix's existing
  HSL tokens.
- Backend and schema only where the UI needs them, implemented in the
  `phoenix-bot` plugin.

## Non-goals

- No embedded database. Phoenix keeps one external SurrealDB server.
- No feature deletion, rename or big-bang rewrite.
- No operator config edits (`phoenix.toml`, `.env`, `operator.toml`).
- No full Hermes-Olympus platform parity in this plan (approval gate, messaging
  gateway, sandbox leases, voice runtime, marketplace). Those stay in the
  existing five-wave roadmap.

## Anti-goals

- A Hermes skin clone. Borrow the information architecture, not the skin.
- A second implementation of group rooms, DMs, board or company.
- A UI that claims capability the backend does not have.

## Approaches considered

| | Approach | Outcome |
|---|---|---|
| A | Skin-only polish | Rejected: better looks, same survey-page IA. |
| B | Agent-centric workspace | **Chosen.** Real IA change, all panels reused, reversible. |
| C | Full Hermes parity | Deferred to later waves; too large as a first step. |

## The design

### Information architecture

The Agents workspace lives inside the existing Bots destination first, so the
global navigation shell is untouched in wave 1.

```
Agents workspace
├── Inbox        attention queue
├── Agents       roster sidebar -> agent hub
├── Group chats  existing rooms, opened in the stage
├── Routines     scheduled work
├── Runs         run history
├── Fleet        health, pause/resume, kill switch
└── Settings     workspace-level settings
```

Layout: a local icon rail (64px), a roster sidebar (320px), the stage, and an
optional context pane (300px). `/bots/:name` keeps working and opens the hub in
the workspace with query-addressed tabs and settings sections.

### Roster sidebar

- Search, filters and sort.
- Machine groups when more than one backend is connected.
- User sections (folders) with counts, drag/drop, inline rename, delete + Undo.
- Agent rows: face, name, title, status dot, attention icon, unread count, pin,
  up to three nested chats and "Show all (N)".
- Hidden-agents drawer outside the scroll viewport, with an attention dot.
- Attention inbox: approval -> input -> failure -> running -> unread.

### Agent hub

Header: breadcrumb, face, name, title, status, machine badge, model badge,
department; actions New chat, Message, Pause/Resume, and a More menu (Edit,
Duplicate, Set default, Hide, Copy handle, Archive, Delete).

Tabs: **Overview, Chats, Work, Organization, Settings**.

- Overview: Now, Health, Performance, Identity, Model, Screen, Routines,
  Projects/Board, Groups/DMs, Evolution, recent events. Two columns at >=1100px,
  one below; each card fails alone.
- Chats: canonical agent chat, recent chats with cursor paging, unread, open
  recent session, new chat.
- Work: routines, board tasks, projects, runs.
- Organization: company employment, org position, groups, DMs.
- Settings: grouped sub-navigation (Agent / Capabilities / Safety / Workspace),
  560px content, URL-addressable sections, Model moved in from the old detail
  page, every panel keeps its own read and failure state.

### Create / edit

A 720px sheet. Quick path: name, title, description, avatar. Advanced: clone from,
create empty, model pin, SOUL.md, skills/toolsets/MCP/plugins, copy keys, section,
groups, target machine. Live validation; warnings persist after creation.

### Chat, routines, groups, fleet

- Agent chat becomes a stage with the composer, mentions, queue, stop, working
  rows, subagent frames and approvals.
- Routines page with NEEDS ATTENTION / SCHEDULED / PAUSED, run history,
  run-now/stop, pause/resume, and a creation sheet with template, frequency,
  delivery target and first-run preview.
- Group chats open the existing room in the stage; no second room implementation.
- Fleet page with totals, a filterable agent table, per-agent pause/resume/archive
  and a kill switch with reason, confirm and audit trail.

### States, accessibility, responsive

- Loading skeletons shaped like content; empty states with one next action;
  typed errors with retry and the server reason; partial-data badges.
- ARIA tablist with arrows/Home/End and roving focus; visible focus; 24px minimum
  targets (44px touch); 4.5:1 contrast; status never color-only; reduced motion.
- >=1280 three panes; 1024-1279 collapsible roster; 768-1023 roster sheet;
  <768 single column with a bottom bar and sheets.

### Visual language

Extend the existing HSL tokens (`frontend/src/styles/globals.css`) with an
`--agent-*` semantic layer: surfaces, ink, lines, six status tones and eight
deterministic agent accents. No second brand. Type scale 11/12/13/14/16/20/24/32/40,
4px spacing grid, radii 4/6/8/12/16/full, three elevation levels, motion
120/180/240ms. Primitives: AgentAvatar, StatusDot, StatusBadge, AttentionBadge,
AgentCard, AgentRow, MachineGroup, SectionHeader, PageHeader, Tabs, Toolbar,
SearchField, StatTile, MetricRow, Timeline, DataTable, EmptyState, ErrorState,
Skeleton, Sheet, ConfirmDialog, CommandPalette, Toast.

## Backend and data

Wave 1 endpoints (all in the `phoenix-bot` plugin):

- `GET /api/bots/roster`
- `PATCH /api/bots/{id}/roster`
- `GET/POST /api/bot-sections`
- `PATCH/DELETE /api/bot-sections/{id}`

Migration `0105_agent_workspace.surql` adds two append-only tables:

- `bot_section(owner_id, name, sort_order, created_at, updated_at)` with a unique
  `(owner_id, name)` index.
- `bot_roster(owner_id, bot_name, section_id, hidden, pinned, sort_order,
  is_default, title, description, updated_at)` with a unique `(owner_id, bot_name)`
  index and a `(owner_id, section_id, sort_order)` index.

No existing table or column is dropped. Existing generic server preferences are
migrated once and kept read-only through the rollback window.

## Constraints

Follow `AGENTS.md`: external SurrealDB only; plugin-only backend features;
append-only migrations; one source of truth; no lint suppression, unsafe
shortcuts, `unwrap`/`expect`/`panic` in production; no test weakening; strict
Rust and frontend gates.

## Rollout and fallback

A "Classic Bot Mode" toggle keeps `BotGallery` and `BotDetailView` alive during
the rollback window. The new shell is opt-in for one release, then default.

## Success criteria

- Every current Bot Mode panel is reachable in the new hub (parity checklist).
- Roster, sections, hidden agents and pins round-trip through the plugin and
  SurrealDB on an isolated namespace.
- Same-named agents on different machines never share state.
- A failed roster read never renders as an empty roster.
- Frontend typecheck/unit tests and the Rust gates pass with evidence.
