# Multi-company workspace

Phase 0 (tenant spine) and Phase 1 (blueprint provisioning) of the multi-company
plan, implemented as `crates/plugins/work/phoenix-company-workspace`
(`phoenix.company.workspace`) on branch `feat/multi-company-os`.

## What it is

One scoped model for the five surfaces in the app navigation: Companies, Bots,
Projects, Board and Messages. A company owns its roster, projects, board and
rooms; every read and every mutation is checked against that ownership.

It composes the existing canonical models instead of duplicating them:

| Concern | Owner |
|---|---|
| Company aggregate, charter, departments, roles, employments | `phoenix-company` |
| Board, card lifecycle, columns, metrics | `phoenix-kanban` |
| Rooms and chat messages | `phoenix-messages` |
| Tenant scope, provisioning, workspace views, group sessions | this crate |

## Tenant spine

Every board, card, room, message, project and bot is keyed by `company_id`.
Cross-tenant access fails with a typed error rather than returning an empty list:

- `UnknownCompany` - no company answers to that id or slug.
- `UnknownCard` / `UnknownRoom` / `UnknownBot` / `UnknownProject` - the id exists
  nowhere, or exists only in another company.
- `ForeignResource` - the resource exists but belongs to a different company.

The integration test `two_companies_cannot_see_each_other` is the isolation gate:
it provisions two companies and asserts every cross-tenant read, move, assign,
card-create and message is refused.

## Provisioning

`provision(ProvisionRequest)` takes a name, a blueprint key and an optional
tagline, and builds the whole company in one call:

1. departments and roles from the blueprint,
2. one employment per role with a deterministic bot name,
3. a company board with three cards per seeded project,
4. blueprint rooms plus one room per project, each with an opening message,
5. seed projects with a lead bot and a first milestone.

Blueprints are data (`src/blueprint.rs`): four ship today - `software_agency`,
`research_lab`, `design_studio`, `growth_team`. Adding a company kind is a new
blueprint entry, not a new code path.

Seeding (`src/seed.rs`) is idempotent: `seed_demo` provisions Northwind Robotics,
Helios Studio and Lumen Labs only when their slug is absent, then decorates each
with cards, messages, a concluded group session and an extra project.

## API

The router is contributed through the host route seam and owns no listener:

```
GET      /companies
POST     /companies                       {name, blueprint, tagline?, autonomy_tier?}
POST     /companies/seed
GET      /companies/{company}
GET      /companies/{company}/workspace
GET      /companies/{company}/bots
GET      /companies/{company}/projects
POST     /companies/{company}/projects
GET      /companies/{company}/board?project=
POST     /companies/{company}/cards
POST     /companies/{company}/cards/{card}/move
GET      /companies/{company}/rooms
GET      /companies/{company}/rooms/{room}
POST     /companies/{company}/rooms/{room}/messages
```

Errors map to 404 (unknown), 409 (duplicate), 403 (foreign), 400 (invalid),
500 (storage).

The same operations are exposed to agents as the `workspace_ops` tool.

## Group sessions

`start_group_session` plans an ordered round-table over one room: each
participant gets one turn with a role-aware prompt. `record_turn` appends the
next response and posts it to the room; `conclude_session` refuses until every
turn is recorded, then posts the decision. This keeps decisions traceable
instead of simulated.

## Decisions taken

- **Persistence:** the crate ships `InMemoryCompanyRepository` for demo and test
  use. Durable wiring reuses the existing `CompanyPluginRepository` trait, so the
  SurrealDB implementation can be supplied without changing this crate.
- **Board model:** one board per company; project views are filters of it, so a
  card is never duplicated across boards.
- **UI:** backend and HTTP contract only in this phase.

## Verification

`cargo test -p phoenix-company-workspace` covers provisioning, duplicate and
unknown blueprints, isolation, card moves and metrics, project filtering, bot
workload, message senders, group-session ordering, idempotent seeding and every
blueprint.

## Next phases

2. Bots, projects and board depth: capability matching, handoff, WIP limits,
   card dependencies, "my cards" view.
3. Automation rules as data, per-company policy, templates and cloning,
   multi-company dashboard.
4. RBAC, per-company audit, analytics, import/export bundles.

## Phase 2 - depth on every surface

- **Board:** per-column WIP limits (`set_wip_limit`), enforced on create and move;
  card dependencies (`link_cards`) refuse a move while a blocker is unfinished;
  `cards_for_bot` is the "my cards" view.
- **Bots:** `handoff` moves a card between bots with a history entry, and
  `best_match` scores the roster by capability overlap, breaking ties on the
  least-loaded bot.
- **Projects:** unchanged from Phase 1 (one board, project filters) plus the
  project room created with each project.

## Phase 3 - policy, automation, templates

- **Policy:** each company carries `CompanyPolicy` (autonomy tier, daily budget,
  approval threshold, allowed tools, review-before-done). `set_policy` validates
  the envelope and refuses an impossible one.
- **Automation:** rules are data (`src/automation.rs`) with shipped defaults:
  review handoff posts to the delivery room, a concluded session creates a
  follow-up card, and a done card is announced in general. Rules can be added,
  disabled and removed per company; every applied action is audited.
- **Templates:** `export` produces a portable `CompanyBundle`, `import` restores
  it under a fresh slug with re-keyed card, bot and project ids, and
  `clone_company` re-provisions a company from its archetype and copies policy.
- **Dashboard:** `dashboard` returns one row per company plus cross-company totals.

## Phase 4 - access, audit, analytics

- **Roles:** `Owner`, `Admin`, `Manager`, `Member`, `Viewer` with a capability
  matrix (`View`, `ManageCompany`, `ManageBoard`, `PostMessage`, `RunSession`).
  `authorize` returns the member or a typed denial.
- **Audit:** every provisioning, move, handoff, message, policy change, rule
  change and automation run appends an `AuditEntry`; `audit_log` returns the
  newest records.
- **Analytics:** `analytics` reports board metrics, done count, average cycle
  hours, WIP breaches, automation runs, per-bot workload and a 0..1 load balance.

## API additions

```
GET  /dashboard
POST /companies/import                     (CompanyBundle)
POST /companies/{company}/clone           {name}
GET  /companies/{company}/analytics
GET  /companies/{company}/audit
GET  /companies/{company}/policy
PUT  /companies/{company}/policy
GET  /companies/{company}/members
POST /companies/{company}/members
GET  /companies/{company}/rules
POST /companies/{company}/rules
POST /companies/{company}/rules/{rule}/enabled
GET  /companies/{company}/export
PUT  /companies/{company}/wip             {column, limit}
```

Error mapping covers the new refusals: 403 for a denied capability or a foreign
resource, 409 for a WIP limit or a blocked card, 404 for an unknown member or
rule.

## Verification

`cargo test -p phoenix-company-workspace` runs 28 integration tests across
`tests/workspace.rs` (provisioning and isolation) and `tests/advanced.rs` (WIP,
dependencies, handoff, capability matching, roles, automation on and off,
analytics, policy validation, export/import re-keying, cloning, dashboard,
audit). All 28 pass.


## Durability

Snapshots live in the primary datastore's key/value area - the same area the
cognitive plan mode uses, so no new table and no second store:

- `company.workspace:index` holds the newline-separated company ids.
- `company.workspace:<company-id>` holds one `WorkspaceSnapshot` document
  (company aggregate, roster, projects, board, rooms, policy, rules, members,
  WIP limits).

`save_now` writes one snapshot; every audited mutation also triggers a
best-effort asynchronous `autosave`, so a failed save is logged and retried by
the next mutation rather than turning a completed board change into an error.
`restore` reads the index and installs each document back into the live state
and the company repository.

`SnapshotStore` is the seam: `KvSnapshotStore` wraps `Store::kv_get`/`kv_set`,
and `MemorySnapshotStore` backs tests. The restart test provisions a company,
saves it, restores it into a fresh workspace, and asserts the roster, board,
rooms and policy come back.

## Mounting

`WorkspacePlugin::with_store(store)` is wired into `phoenix-host-composition`,
which mounts the plugin with the host store, grants its requested permissions,
and lets it contribute:

- service `company.workspace`
- tool `workspace_ops`
- the required route surface `/api/plugins/phoenix.company.workspace/v1`

On activation the plugin restores its snapshots; a host without an HTTP surface
fails activation instead of reporting a healthy plugin with no API.

