# ADR: Company OS ownership — index, never duplicate

Status: accepted
Date: 2026-11-08
Supersedes: none
Related: `docs/COMPANY_OS_INTEGRATION_PLAN.md`

## Context

Phoenix has the pieces of a multi-company workspace — companies, bot employees,
projects, a Kanban board, and nested-group messaging — spread across several
crates and several API surfaces. The same concept is currently modelled more
than once:

- **Board:** enterprise `/api/companies/{slug}/work` (real `task`/`goal` rows),
  the parity `company_board` ledger (`routes/parity/company_ops.rs`), the
  workspace snapshot board, and canonical `phoenix-kanban` cards.
- **Messages:** `/api/groups` (`GroupRow`/`GroupMessageRow`), the canonical
  `phoenix-messages` rooms, the parity `company_channel_message` ledger, and
  `phoenix-groupchat`.
- **Company UI:** `CompanySection`'s `workspaces` vs `company-os` directory
  split, one backed by plugin snapshots and one by `/api/companies`.

Two models of one concept drift. A card moved on one surface is invisible on the
other; a message written to one store is not read by the other; a company
deleted in one becomes an orphan in the other. The Alpha reference project
already solved this and its `company_os/AGENTS.md` states the rule we are
adopting.

## Decision

Company OS is an **index and governance layer over the real subsystems**. It
owns the organisation; every concept it manages has exactly one owner crate.

| Concept | Owner | Storage |
|---|---|---|
| Company tenant, charter, departments, roles | `phoenix-company` | `CompanyDoc` (SurrealDB) |
| Employment: bot ↔ company | `phoenix-company` employment + `phoenix-bot` profile | employment rows + `bot` |
| Project | `phoenix-projects` | `project` (+ `company_id`) |
| Board and cards | `phoenix-kanban` | kanban card rows (+ `company_id`, `project_id`) |
| Room / group / DM thread | `phoenix-messages` | room + message (+ `company_id`, `parent_id`) |
| Group membership, policy, claims | `phoenix-messages` rooms + `phoenix-groupchat` runner | membership rows |
| Scoped workspace reads, provisioning, group sessions | `phoenix-company-workspace` | snapshot store (durable KV) |
| War room / council / swarm | `phoenix-workforce`, `phoenix-fleet` | own repositories |
| Tick / capability ledger | Company OS append-only capability ledger | ledger |

Everything else is a **link**: `CompanyDoc.projects`, `.groups`, `.work_items`
hold the owner's ids, never a second copy of the owner's data.

### The three rules

1. **Index, never duplicate.** A second project or board model in the company
   layer is the duplication this decision exists to remove.
2. **Measured or `None`.** Every figure that needs provenance carries its
   `basis`. An unmeasured number is `None`/`null`, never `0`.
3. **A proposal is never an action.** An approval request, a suggested card, or
   a draft plan is a record until the owning subsystem performs the work.

### Consequences

- New writes to `company_board` and `company_channel_message` are deprecated;
  those modules stay readable for compatibility until a migration proves the
  canonical store covers every reader.
- The workspace plugin is a **view/provisioning** surface over
  `phoenix-kanban` and `phoenix-messages`, not a write owner of either.
- Every scoped table gains a nullable `company_id` with `#[serde(default)]`, so
  existing rows stay readable. `NULL` means "unassigned", never "belongs to
  everyone". A cross-tenant read returns a typed `UnknownCompany`/`Forbidden`,
  never an empty list.
- A route or plugin-registry entry does **not** prove end-to-end wiring; the
  mount point and the frontend call have to be verified together.

## Alternatives considered

- **Keep the duplicates and add sync jobs.** Rejected: two writers to one
  concept is the drift already observed; a sync job makes the drift eventual
  rather than absent.
- **Collapse everything into `phoenix-company`.** Rejected: it would move board
  and messaging behaviour into the aggregate and break the plugin boundary the
  architecture plan requires.
- **Retire the workspace plugin outright.** Rejected for now: it owns a working
  API surface and 28 tests. It is demoted to a view layer instead, and retired
  only after the canonical routes cover its readers.
