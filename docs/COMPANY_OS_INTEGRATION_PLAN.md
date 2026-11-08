# Company OS Integration Plan — Alpha reference → Phoenix

Status: proposal / plan only. No implementation has been started from this document.
Reference source of truth: `C:\Users\PREM KUMAR\Videos\alpha` (read-only reference).
Target: `C:\Users\PREM KUMAR\Videos\phoenix` (`main`).

This document answers one question:

> Alpha already has companies, projects, bot employees, Kanban boards, and a
> nested-group messaging platform that are cross-linked in both UI and backend,
> plus a working deep-link/redirect and component-reuse model. What has to
> happen for Phoenix to have the same thing — correctly, once, and durably?

The short answer: Phoenix already has most of the **code**. What it does not
have is **one owner per concept**, **one navigation model**, and **the joins**
that turn the pieces into a company. The plan is therefore mostly
consolidation, mount-wiring, tenancy joins, and URL sync — not greenfield
feature work.

---

## 1. Alpha reference architecture (what we are copying, and what we are not)

### 1.1 Company OS is an index, not a second system

`alpha/backend/packages/harness/alpha/company_os/AGENTS.md` states the ownership
table explicitly:

| Concept | Real owner in Alpha |
|---|---|
| Employee | `alpha.bots` profile (`agent_handle`) |
| Project | `alpha.projects` project (`project_id`) — Gateway-owned repo |
| Work item | `alpha.kanban` card (`task_id`) |
| Group / meeting room | `alpha.groups` room (`room_id`) |
| Schedule | `alpha.scheduler` / `alpha.automations` (indexed, never fired) |
| Tick ledger | Company OS package, append-only JSONL |

The three rules that decide every review question there, and that must decide
ours:

1. **Index, never duplicate.** A second project or board model inside the
   company layer is the duplication the layer exists to remove. Every id in
   `PortfolioLink`, `WorkItemLink`, `GroupLink`, `ScheduleLink` is another
   subsystem's id.
2. **Measured or `None`.** Every figure that needs provenance carries its
   `MeasurementBasis`. An unmeasured number is not `0`; it is `None`.
3. **A proposal is never an action.** An approval request, a suggested card, a
   draft plan is a record until a human (or an explicitly authorised tier)
   accepts it; the index layer never performs the subsystem's work itself.

Two more Alpha behaviours worth carrying over:

- **Two dispatch planes, not one.** `groups/AGENTS.md` separates bot-to-bot
  channel commands from the interactive `/help` catalog. Copying one into the
  other advertises handlers that do not exist. Phoenix must keep the same
  distinction (tool/task dispatch vs. chat slash-commands).
- **War room is a scheduler over existing engines**, not a second deliberation
  engine. Phoenix already models this in `phoenix-workforce::war_room`.

### 1.2 Alpha UI navigation: one URL, one source of truth

Alpha's UI is the pattern we want. Measured facts:

| Behaviour | Alpha | Where |
|---|---|---|
| View id list is a single exported const | `WORKSPACE_VIEW_IDS` | `frontend/src/lib/workspace-view.ts` |
| `?view=` resolves **server-side**, passed down as `initialView` | yes | `frontend/src/app/page.tsx` |
| URL builder for links | `workspaceViewUrl(view, pathname, query)` | `frontend/src/lib/workspace-view.ts` |
| Cross-section links are real `<a href>` (deep-linkable, new-tab-able) | `workspaceViewUrl("projects", "/", { project: id })` | `components/bots/BotDetailView.tsx:492` |
| Selection (not navigation) uses `replaceState` | run inspector hash | `components/sections/RunInspectorSection.tsx:1617` |
| One-shot cross-view requests use a `{value, nonce}` pair + explicit ack | project open, room open, company open | `components/ChatView.tsx` |

The important consequence: in Alpha a link to a project, a company panel, or a
room is a **real URL**. It can be shared, refreshed, bookmarked, and opened in a
new tab, and it survives a reload — because the page derives the initial view
from the URL, not from a transient React state.

### 1.3 Alpha component reuse

Alpha has **one** `ChatView`, **one** set of `sections/*`, and **one** set of
primitives (`ui.tsx`, `Honest.tsx`, `detail-primitives.tsx`). Sections receive
navigation callbacks (`onOpenView`, `onOpenProjectDetails`, `onOpenRoom`, …)
instead of importing each other. That is why the whole workspace stays
consistent: a project renders the same card, badge, empty state, and error box
whether you reached it from Companies, Bots, or Kanban.

---

## 2. Phoenix current state (verified inventory)

### 2.1 Backend crates — already present and substantial

| Crate | Role today | Lines (src) |
|---|---|---|
| `phoenix-company` | company aggregate, charter, departments, roles, employments | ~1.1k |
| `phoenix-company-workspace` | tenant spine, provisioning, workspace views, group sessions | ~4.7k (28 tests) |
| `phoenix-kanban` | canonical cards, columns, lifecycle, metrics | ~2.3k |
| `phoenix-projects` | canonical projects, crew, decisions, locks, handoffs | ~1.5k |
| `phoenix-messages` | canonical rooms, messages, threads, presence, activity | ~1.4k |
| `phoenix-groupchat` | group chat runner | ~0.7k |
| `phoenix-bot` | bot profiles, capabilities, comms, health, soul, kill switch | ~2.7k |
| `phoenix-workforce` | roster, councils, war room | — |
| `phoenix-fleet` | batches, supervision | — |

`phoenix-company-workspace` already documents the intended tenant spine in
`docs/COMPANY_WORKSPACE.md`: every board, card, room, message, project and bot
keyed by `company_id`, cross-tenant access fails with a typed error, and it
**composes** `phoenix-company` / `phoenix-kanban` / `phoenix-messages` rather
than duplicating them. That is the correct target design and it already exists.

### 2.2 Backend routes — Alpha-parity surface is largely wired

- `/api/companies/*` — Company OS aggregate, overview, workforce, work, groups,
  schedules, budget, loop, approvals (`routes/enterprise/companies.rs`).
- `/api/company/*` — parity org lifecycle, production line, board sync,
  attendance, channel messages (`routes/parity/company_ops.rs`).
- `/api/groups/*` — full Alpha parity: tree, nested groups (`parent_id`),
  members, roster, mentions preview, messages, threads, pins, receipts, typing,
  activity, attendance, roll call, claims, rules, links, goals, project-link,
  events (`routes/collaboration/groups.rs`, ~120 routes).
- `/api/bots/*` — companies, projects, groups, DM schema, inbox, dm, handoff,
  match, route-task, record-task, workflow, chat, mode, working, performance
  (`routes/enterprise/workforce.rs` + `workforce.rs`).
- `/api/teams/*`, `/api/swarms*`, `/api/workers`.

### 2.3 Frontend — near-identical copy of Alpha

A component-by-component diff shows Phoenix's `src/components` is Alpha's with
almost no omissions:

- In Alpha but not Phoenix: `SEO.tsx` only.
- In Phoenix but not Alpha: `BrowserSessionGate.tsx`, `Link.tsx`,
  `BotSubagentPresetControl.tsx`, `ProactiveSection.tsx`, `UtilitiesSection.tsx`,
  `SwarmOpsStrip.tsx`, `workspace/CompanyWorkspacePanel.tsx`.
- Shared files differ by single-digit bytes (usually a header comment), except
  `GroupCoordinationPanel.tsx` (−1094 bytes) and `BrandLogo.tsx` (−163 bytes).

All major company surfaces exist: `CompanySection`, `CompanyWorkspacePanel`,
`KanbanSection`, `MessagesSection`, `ProjectsSection`, `WorkforceSection`,
`GroupTree`, `GroupActivityPanel`, `GroupCoordinationPanel`,
`GroupProfilePanel`, bots components, `NavTabs`, `ChatView`, `Composer`,
`MessageItem`, `ui.tsx`.

Navigation is already the Alpha model: `workspace-view.ts` mirrors Alpha's id
list and adds `proactive` / `utilities`; `Link.tsx` shims `next/link` over
React Router; `App.tsx` declares `/` and `/bots/:name`.

### 2.4 Where it actually breaks

These are the real gaps. Each is a wiring/consolidation defect, not a missing
feature.

| # | Gap | Evidence |
|---|---|---|
| G1 | `phoenix-company-workspace` plugin is **not mounted in the CLI server**. Only `phoenix-company`, `phoenix-kanban`, `phoenix-projects`, `phoenix-messages` are mounted. | `crates/hosts/phoenix-cli/src/server/serve.rs:300-311`; the only mount is `crates/hosts/phoenix-host-composition/src/lib.rs:770`. |
| G2 | `CompanyWorkspacePanel` calls `/api/plugins/phoenix.company.workspace/v1`, so in a CLI `serve` it 404s. | `apps/frontend/src/lib/workspace-api.ts:9`. |
| G3 | Two parallel company UIs: `CompanySection` has `directory = "workspaces" \| "company-os"`; the workspace panel uses plugin snapshots, the Company OS panels use `/api/companies`. | `components/sections/CompanySection.tsx:170-205, 290-310`. |
| G4 | Multiple board models: enterprise `/api/companies/{slug}/work` (real `task`/`goal` rows), parity `company_board` ledger, workspace in-memory `KanbanBoard`, canonical `phoenix-kanban` cards. | `routes/enterprise/companies.rs:1014+`, `routes/parity/company_ops.rs:35-44`, `phoenix-company-workspace/src/lib.rs`. |
| G5 | Multiple message stores: `/api/groups` (`GroupRow`/`GroupMessageRow`), `phoenix-messages` canonical rooms, parity `company_channel_message`, `phoenix-groupchat`. | `records/groups.rs`, `phoenix-messages/src/domain/*`, `parity/company_ops.rs:44`. |
| G6 | Canonical `ProjectRow` and `GroupRow` have **no `company_id`**; company↔project/room links live only inside `CompanyDoc.projects/groups/work_items`. | `records/projects.rs:6-17`, `records/groups.rs:4-16`, `contracts/company_os.rs:617+`. |
| G7 | `/api/companies/{slug}/groups` has POST only — no company group **listing**. | `routes/enterprise/companies.rs:79`. |
| G8 | Group message POST stores a message but does **not** dispatch to agents; no agent-to-agent turn loop from a room. | `routes/collaboration/groups.rs` `post_message`. |
| G9 | No SSE stream for group messages; `/api/groups/{name}/events` is a read-only list, unlike Alpha's stream. | `routes/collaboration/groups.rs:168, 2238`. |
| G10 | **View switching does not update the URL.** `handleViewChange` only calls `setView`; `window.history` is never touched on navigation. URL is read once on mount for `?view=`, `?project=`, `?company=`, `?panel=`. | `components/ChatView.tsx:3375-3378`, `:815-823`. |
| G11 | `?room=` deep link is not handled in the `ChatView` mount effect. `?project=` and `?company=` are; `?panel=` only maps `workforce`, every other panel value is dropped. | `ChatView.tsx:949-960`. |
| G12 | `NavTabs` selection never produces a shareable link, so back/forward, refresh, and copy-link do not restore the current section. | `components/NavTabs.tsx:382` (`onClick={() => props.onChange(t.id)}`). |
| G13 | Company workforce reads scope the bot repository by the company doc's `owner_id` (`local-user`), but the bot rows answer to the shared store's owner (`local`). Every bot therefore looks "missing" and none look unassigned in the company overview, and hiring an existing bot refuses with "No existing bot profile has this handle" — while `/api/bots` lists all of them. | `routes/enterprise/companies.rs` `workforce_drift`, `existing_bot_profile`, employee-profile route (all use `state.bots().scoped_to(&doc.owner_id)`). |

---

## 3. Target model

### 3.1 Ownership (one owner per concept)

| Concept | Owner crate | Storage |
|---|---|---|
| Company tenant, charter, departments, roles | `phoenix-company` | `CompanyDoc` (SurrealDB) |
| Employment: bot ↔ company | `phoenix-company` (employment) + `phoenix-bot` (profile) | employment rows + `bot` |
| Project | `phoenix-projects` | `project` (+ `company_id` column, G6) |
| Board and cards | `phoenix-kanban` | kanban card rows (+ `company_id`, `project_id`) |
| Room / group / DM thread | `phoenix-messages` | room + message (+ `company_id`, `parent_id`) |
| Group membership, policy, claims | `phoenix-messages` (rooms) + `phoenix-groupchat` (runner) | membership rows |
| Scoped workspace reads / provisioning / group sessions | `phoenix-company-workspace` | snapshot store (durable via KV) |
| War room / council / swarm | `phoenix-workforce`, `phoenix-fleet` | own repos |
| Tick ledger / audit | Company OS append-only | `CompanyDoc` + capability ledger |

Everything else in that table is a **link**, never a second model. `CompanyDoc`
keeps `projects` / `groups` / `work_items` as **indexes** of the owner's ids.

### 3.2 Tenancy spine

Add `company_id` (nullable, `#[serde(default)]`) to:

- `ProjectRow`
- `GroupRow`
- kanban card row
- room/message row in `phoenix-messages`

Nullable because existing rows must remain readable; a `NULL` company is
"unassigned", never "belongs to everyone". Every scoped query filters
`company_id = $company`, and a cross-tenant read returns a typed
`UnknownCompany`/`Forbidden`, never an empty list (rule already implemented in
`phoenix-company-workspace`).

### 3.3 Bot allocation

Bots are employees only. Allocation is three orthogonal edges, all indexed:

- `bot ↔ company` — an employment (`CompanyDoc.employments`).
- `bot ↔ project` — `project_crew` / `ProjectMember` (already exists).
- `bot ↔ board` — a card assignee plus a board-scoped membership row.

A bot is visible in Bot mode only when it holds at least one employment. The
bot detail page must therefore show: companies, projects, groups, active cards —
which `GET /api/bots/{id}/{companies,projects,groups}` already return.

---

## 4. Phased plan

Each phase is independently shippable and reversible. No phase deletes a
working surface; duplicates are retired only after the replacement is proven by
tests and reachable in the UI.

### Phase 0 — Architecture decision and duplicate freeze

**Goal:** stop the divergence before touching behaviour.

1. Write `docs/adr/00XX-company-os-ownership.md` adopting §3.1 verbatim, citing
   Alpha's three rules.
2. Freeze new writes to duplicate stores:
   - `parity/company_ops.rs::company_board` → mark deprecated, reads only.
   - `company_channel_message` → mark deprecated, reads only.
   - `phoenix-company-workspace` in-memory board → keep as a **view/snapshot**
     over `phoenix-kanban`, not a write owner.
3. Add the ownership table to `AGENTS.md` project notes so future changes have
   a single reference.

**Exit gate:** ADR merged; a grep for `company_board` / `company_channel_message`
route writes returns only the deprecated modules.

### Phase 1 — Tenant spine and the workspace plugin

**Goal:** one company model reachable from the CLI server.

1. Mount `phoenix_company_workspace::WorkspacePlugin` in
   `crates/hosts/phoenix-cli/src/server/serve.rs` alongside the existing
   company/kanban/projects/messages plugins (the composition root already does
   it at `phoenix-host-composition/src/lib.rs:770`).
2. Add `company_id` columns + migrations in
   `phoenix-storage-surrealdb/src/schema/mod.rs` (see §3.2), all
   `#[serde(default)]`.
3. Add `GET /api/companies/{slug}/groups` (listing) next to the existing POST.
4. Make company provisioning (`POST /api/companies`) write the employment
   index, the project index, the board index and the room index together in one
   transaction — no half-provisioned company.

**Exit gate:** `cargo test -p phoenix-company-workspace -p phoenix-storage-surrealdb`;
an integration test that bootstraps a company, lists its groups/projects/board
through `/api/companies/*`, and proves a second tenant cannot read them.

### Phase 2 — Bot allocation company / project / board

**Goal:** "bots are employees" is true in data, not just in the UI.

1. Extend employment writes so hiring a bot writes `company_id` + optional
   `project_id` + optional `board_id`.
2. Enforce: a card cannot be assigned to a bot with no employment on the card's
   company (`403` with a typed reason).
3. Add `GET /api/companies/{slug}/workforce` filtering by project/board
   (the route exists; add the filters).
4. Bot mode DMs and A2A: route `POST /api/bots/{id}/dm` through
   `phoenix-messages` rooms so DM and group messages share one store (G5).
5. **One roster, one answer (G13):** company workforce reads (drift, hire,
   employee profile) resolve bots against the same store `/api/bots` uses
   instead of scoping by the company document's `owner_id`. An employee row
   links to `/bots/<handle>` (the full profile route) when the profile exists;
   without it the row renders plain text with the reason.

**Exit gate:** test that an unassigned bot is refused a card; test that a DM
appears in the same room store as a group message; test that the company
overview reports a hired bot as employed (not missing) and as assigned (not
unassigned) when `/api/bots` lists it.

### Phase 3 — Canonical project + board

**Goal:** one board, company-scoped.

1. Make `phoenix-kanban` the only board write owner. Enterprise
   `/api/companies/{slug}/work` and workspace snapshots read/write through it.
2. Add company/project filters, WIP limits per column, and card dependencies
   (`blocks` / `blocked_by`) to the canonical card.
3. Add board → room bridge: moving a card to `review`/`done` posts a system
   message into the company room (the existing "Kanban to Messages bridge"
   in `companies.rs:374` becomes the canonical path, not a seed demo).
4. Add `my-cards` (by assignee) and handoff-to-bot on the board.

**Exit gate:** moving a card on `/api/companies/{slug}/work` is visible via the
workspace snapshot and produces exactly one room message; no write reaches
`company_board`.

### Phase 4 — Canonical messaging and community

**Goal:** WhatsApp-community-style messaging that agents actually participate in.

1. One store: `phoenix-messages` rooms + messages; `GroupRow.parent_id` is the
   nested-group edge. Migrate `/api/groups` reads onto it (keep the route shape
   for compatibility).
2. Support: DM, group, nested group (N layers), subgroup broadcast, threads,
   mentions, pins, receipts, search, presence, typing.
3. Add the missing **company group listing** and **company-scoped tree**.
4. Add **SSE**: `GET /api/groups/{name}/events` becomes a stream
   (`axum::response::sse::Sse`), plus
   `GET /api/companies/{slug}/events` for company-wide activity. Keep the
   existing read-only list under a different name for compatibility.
5. Notifications: unread counts per room + per nested subtree.

**Exit gate:** an integration test opens two SSE clients, posts one message, and
both receive it; a nested-group test proves a message in a child room reaches a
member of the parent room exactly once.

### Phase 5 — Multi-agent collaboration

**Goal:** multiple agents work the same project and board, and talk about it.

1. **Card → agent run:** assigning (or moving to `in_progress`) a card with an
   assignee dispatches an agent run through the existing agent runner; the run's
   result posts to the card and to the linked room.
2. **Room → agent turn:** a message in a room with `auto_trigger` enabled
   dispatches to mentioned/rostered agents, bounded by a turn budget and a
   loop breaker (Alpha's `loop_safety` equivalent). Never auto-trigger on the
   agent's own message.
3. **Group session:** `phoenix-company-workspace` group sessions become the
   backing for multi-agent deliberation; war room and swarm keep owning their
   own execution.
4. **Handoff:** bot A hands a card to bot B; both the card activity and the room
   show the handoff event.

**Exit gate:** a test where two bots collaborate on one card through one room,
with a hard assertion that the exchange terminates (loop breaker) and that both
the card and the room carry the same correlation id.

### Phase 6 — UI unification and real deep links (the ask)

**Goal:** "proper redirection and proper reusing of things", matching Alpha.

This is the highest-visibility phase and depends on Phase 1 (routes must exist
first).

1. **One company surface.** Remove the `directory = "workspaces" | "company-os"`
   split. `CompanySection` renders one company list; every panel (charter,
   workforce, work, projects, groups, budget, loop, approvals) reads the same
   company id. Retire `CompanyWorkspacePanel`'s parallel snapshot UI once its
   data comes from canonical routes — or keep it as a thin view over the same
   client (G3).
2. **URL-synced navigation.** Replace the bare `setView` with a navigation
   helper:
   ```ts
   function navigate(view: WorkspaceView, query: Record<string, string> = {}, replace = false) {
     const url = workspaceViewUrl(view, window.location.pathname, query);
     (replace ? window.history.replaceState : window.history.pushState)(null, "", url);
     setView(view);
   }
   ```
   Every `setView` call site becomes `navigate(...)` with the relevant params.
   Selection-only changes (a hover, an expanded row) use `replaceState`; a real
   section change uses `pushState`.
3. **`popstate` listener.** On mount, subscribe to `popstate` and re-derive the
   view *and* the section params (`?view=`, `?project=`, `?company=`, `?panel=`,
   `?room=`). Back/forward now work; refresh restores; copy-link shares.
4. **`?room=` deep link.** Add room handling to the mount effect (G11), so a
   room link opens `Messages` on that room.
5. **`NavTabs` becomes real links.** Each tab renders `workspaceViewUrl(id)` as
   an `<a>`; `onChange` only intercepts for in-app navigation. Ctrl-click/new
   tab works.
6. **Cross-section links use `workspaceViewUrl` everywhere.** Convert the
   one-shot `{value, nonce}` request chains to URLs where a URL is enough
   (project, company panel, room). Keep the nonce pattern only for genuinely
   transient UI (focus a field, open a dialog).
7. **Component reuse.** Replace ad-hoc panels with `ui.tsx` primitives, `Honest`
   empty/error states, and `detail-primitives` rows. One card renderer, one
   badge renderer, one bot chip, used by Companies, Projects, Boards, Messages
   and Bots.
8. **Lint against drift.** Extend the existing `workspace-nav.test.mjs` so
   `WORKSPACE_VIEW_IDS`, `NavTabs` ids, and the `ChatView` switch cannot drift
   (the comment in `workspace-view.ts:44-49` records a real past bug of exactly
   this kind).

**Exit gate:**
- `apps/frontend` `pnpm typecheck` and `pnpm test` pass.
- New test: `navigate("kanban", { project })` produces
  `/?view=kanban&project=<id>`, and a simulated `popstate` restores it.
- Manual: open `/?view=messages&room=<room>`, hard refresh — the room is open.
- Manual: change section 5 times, then browser Back 5 times — each view
  returns, no full reload.

### Phase 7 — Durability, audit, and honesty

1. Every durable fact (card move, employment, room message, handoff) goes
   through the owning repository — no process-local event substitutes for
   history.
2. Every company health/spend figure carries its `basis`; unmeasured is `null`,
   never `0` (mirror `lib/company.ts` honesty comments).
3. Every cross-tenant refusal is typed and logged without secret payloads.
4. Frontend unavailable/disabled states match backend activation and readiness
   (a plugin registry entry alone is not proof of wiring).

**Exit gate:** restart the server; company, board, rooms and messages survive;
`cargo clippy -p <touched> --all-targets`; arch guard crate passes.

---

## 5. Acceptance gates (commands)

Shared target dir:

```powershell
$env:CARGO_TARGET_DIR = 'C:\Users\PREM KUMAR\Videos\phoenix\target'
```

Per touched crate:

```powershell
cargo check -p phoenix-company-workspace
cargo test  -p phoenix-company-workspace
cargo test  -p phoenix-kanban
cargo test  -p phoenix-messages
cargo test  -p phoenix-projects
cargo test  -p phoenix-storage-surrealdb
cargo clippy -p phoenix-company-workspace --all-targets
```

Architecture guard:

```powershell
cargo test -p phoenix-arch-tests
```

Frontend:

```powershell
cd apps/frontend
pnpm typecheck
pnpm test
pnpm build
```

Do not claim migration or restore safety without exercising the SurrealDB
repository and schema paths.

---

## 6. First sprint (concrete task list)

Ordered, smallest-first, each independently reviewable.

| # | Task | Files |
|---|---|---|
| 1 | ADR for §3.1 ownership + three rules | `docs/adr/00XX-company-os-ownership.md` (new) |
| 2 | Mount `WorkspacePlugin` in the CLI server | `crates/hosts/phoenix-cli/src/server/serve.rs` |
| 3 | Add `company_id` to `ProjectRow`, `GroupRow`, card, room + schema migrations, all `#[serde(default)]` | `records/projects.rs`, `records/groups.rs`, `schema/mod.rs` |
| 4 | Add `GET /api/companies/{slug}/groups` | `routes/enterprise/companies.rs` |
| 5 | Provision employment/project/board/room index atomically on company create | `routes/enterprise/companies.rs`, `phoenix-company` |
| 6 | `navigate()` helper + `popstate` listener + `?room=` deep link | `apps/frontend/src/components/ChatView.tsx`, `lib/workspace-view.ts` |
| 7 | `NavTabs` renders real `workspaceViewUrl` links | `components/NavTabs.tsx` |
| 8 | Collapse the `directory` split to one company surface | `components/sections/CompanySection.tsx`, `components/workspace/CompanyWorkspacePanel.tsx` |
| 9 | Extend `workspace-nav.test.mjs` for URL + view-id parity | `apps/frontend/src/lib/workspace-nav.test.mjs` |

Sprint exit gate: tasks 2, 3, 4, 6, 7, 9 merged; `cargo check -p
phoenix-company-workspace` and `pnpm typecheck` clean; the workspace panel
reaches a real route in a running `phoenix serve`.

---

## 7. Open questions for the user

1. **Company workspace plugin vs. Company OS routes:** keep both surfaces as
   two views of one model (recommended), or retire the plugin snapshot UI in
   favour of `/api/companies/*` only?
2. **Board write owner:** confirm `phoenix-kanban` as the single write owner and
   the enterprise `/work` + parity `company_board` endpoints become read/adapt
   views.
3. **Agent auto-trigger scope:** should a room auto-trigger agents by default,
   or only when a room explicitly enables it? (Recommendation: opt-in per room,
   with a turn budget and loop breaker.)
4. **Migration of existing rows:** do we backfill `company_id` to a default
   company, or leave historical rows unassigned (`NULL`) and surface them as
   "unassigned"?
