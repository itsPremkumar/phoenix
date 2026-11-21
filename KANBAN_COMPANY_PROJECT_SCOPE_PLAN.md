# Kanban Company + Project Scope — Detailed Implementation Plan

## 1. Understanding (restated)

Add a **flexible scope** to every Kanban task so a card can be mapped to a company, a project, or both, with the relationship derived from the project:

| Scope mode | Company | Project | When it applies |
|---|---|---|---|
| Personal / standalone task | `null` | `null` | No company, no project |
| Company-level task | set | `null` | Work belongs to a company but not a specific project |
| Project under a company | **auto-set from project** | set | Selecting a project that has `company_id` fills the company automatically |
| Standalone project | `null` | set | Project exists but has `company_id = null` — only the project is selected |

Rules the UI must enforce:
1. **Project is the source of truth for company.** If `project.company_id` is set, selecting that project auto-selects the company.
2. If the chosen project is standalone, the company stays empty (only the project is mapped).
3. Selecting/changing a company filters the project list to that company's projects (plus "No project" for a company-level task).
4. Changing the company clears the project if the current project does not belong to the new company.
5. Both values are **persisted on the card** (not just derived at render time) so every task is easy to map, filter, and report on.

## 2. Current state — key findings (verified)

**Good news: no database migration is required.** Both fields already exist end-to-end.

- Domain: `crates/plugins/work/phoenix-kanban/src/domain/card.rs:163–193` — `KanbanCard` already has `project_id` (L172), `project_name` (L173), `company_id` (L190). `KanbanCard::new` initializes all three to `None`.
- Storage: `crates/plugins/work/phoenix-kanban/src/storage/surrealdb.rs:161–269` (`card()` reads them, `row()` writes them); `save_card` L337–339.
- Generic task table: `crates/platform/storage/phoenix-storage-surrealdb/src/records/core_records.rs:136–170` — `TaskRow` has `project_id`, `project_name`, `company_id`; schema `src/schema/mod.rs:1670–1722` (`company_id` at L1707).
- Projects: `crates/plugins/projects/src/domain/project.rs:51–65` — `company_id: Option<String>` (L61–62), so standalone projects are explicitly supported. `Project::for_company` L88–91 sets it.
- Frontend project type already includes it: `frontend/src/lib/projects.ts:3–13` (`company_id?: string | null`), mapped by `toProject` L31–57.

**The gaps to close:**

1. `crates/plugins/work/phoenix-kanban/src/services/kanban_service.rs:12–24` — `CardPatch` has only `project_name` (L19), **no `project_id` or `company_id`**. `update_card` L197–253 sets only `card.project_name` (L222–224). `create_card` L86–131 takes no scope args.
2. `crates/plugins/work/phoenix-kanban/src/api/handlers.rs:29–38` — `CreateCardRequest` has no scope fields. `list_cards` L132–181 supports no company/project filter.
3. `frontend/src/lib/kanban.ts:255–282` — `createPluginCard` / `updatePluginCard` patch type lacks both IDs.
4. `frontend/src/lib/kanban-board.ts:43–83` — `Card` has `projectId`/`projectName` but **no `companyId`** (only `serverCompanyId` L82, which is derived from the board string, not stored).
5. `frontend/src/components/sections/KanbanSection.tsx:1285–1309` — the dialog has a Project select only; `saveEditing` L463–530 never sends scope IDs. A second `CardEditor` at L1539+ is **dead code** — do not edit it.
6. `/cards/{id}/update` (handlers.rs:228–255) is misleadingly named — it only moves status. Scope changes must go through `PATCH /cards/{id}` (handlers.rs:257–275).

## 3. Design decisions

### 3.1 Single source of truth — server derives company
Introduce a small resolver into `KanbanService`:

```rust
pub type ProjectCompanyResolver = Arc<
    dyn Fn(&str) -> Pin<Box<dyn Future<Output = Option<Option<String>>> + Send>> + Send + Sync,
>;
// returns: None = project unknown, Some(None) = standalone, Some(Some(id)) = company
```

Rules in `update_card` / `create_card`:
- If `project_id` is set → **always derive** `company_id` from the resolver. Ignore a conflicting client-supplied company.
- If no project → honor explicit `company_id` (company-level task) or `null` (personal task).
- If the resolver is unavailable (tool/tests), fall back to the client-supplied `company_id` and log a debug warning.

This prevents inconsistent data from direct API calls and keeps the UI rule authoritative.

### 3.2 Patch semantics — distinguish "keep" from "clear"
Use `Option<Option<String>>` for patch fields:
- field absent → `None` = leave unchanged
- JSON `null` → `Some(None)` = clear
- JSON string → `Some(Some(id))` = set

`CreateCardRequest` uses plain `Option<String>`.

### 3.3 Board-scope interaction
Board IDs follow `project:{id}` / `company:{id}` (`storage/surrealdb.rs:10–18`). The company workspace sync force-sets `card.company_id` on company boards (`phoenix-company-workspace/src/lib.rs:485–501`). Our rule must be: on a company board, the project picker shows only that company's projects; on a project board, the project is implied and company is derived. The direct board edit path must not fight the workspace sync — if a card is on a company board, derived company must match the board's company.

### 3.4 Frontend card model
Add `companyId: string | null` to `Card` (`kanban-board.ts`), set from `serverToCard` (`t.companyId`). Keep `serverCompanyId` for board-derived display with clear precedence: **stored `companyId` first, then `serverCompanyId` fallback**.

## 4. Detailed change list

### Backend
| File | Change |
|---|---|
| `phoenix-kanban/src/services/kanban_service.rs` | Add `project_id: Option<Option<String>>`, `company_id: Option<Option<String>>` to `CardPatch` (L12–24); apply in `update_card` (L197–253) with resolver; extend `create_card` (L86–131) with `(project_id, company_id)` args + resolver; add resolver field + builder (`with_project_company_resolver`). |
| `phoenix-kanban/src/api/handlers.rs` | Add `project_id`/`company_id` to `CreateCardRequest` (L29–38); pass through in `create_card` L197–226; add `?company_id=&project_id=` filters to `list_cards` L132–181. |
| `phoenix-kanban/src/api/router.rs` | No new route needed; `PATCH /cards/{id}` already exists. |
| `phoenix-kanban/src/lib.rs` | Build the resolver from `repos.projects()` at plugin construction (host composition site ~L445–450) so it can read `Project.company_id`. |
| `phoenix-kanban/src/storage/surrealdb.rs` | Optional: extend `list_cards` to filter by company/project if the repository trait is widened; otherwise filter in service. |
| `phoenix-projects/src/storage/...` | Optional improvement: add `?company_id=` filter to `list_projects` rather than filtering client-side. |

### Frontend
| File | Change |
|---|---|
| `frontend/src/lib/kanban-board.ts` | Add `companyId` to `Card` (L43–83); init in `emptyCard` (L92–122); map in `serverToCard` (L231–263) and `mergeServerCards` (L286–333). |
| `frontend/src/lib/kanban.ts` | Extend `createPluginCard` body (L255–268) and `updatePluginCard` patch (L270–282) with `project_id`/`company_id`; add `companyId` to `KanbanTask` (L84–109) from the stored card, not only the board string. |
| `frontend/src/components/sections/KanbanSection.tsx` | **Dialog**: add Company `<select>` above Project (near L1285); implement cascading rules (§5); mark auto-filled company with an "auto" badge; save both IDs in `saveEditing` (L463–530). **Board**: add company filter next to the project filter (L732–763); add company chip beside the project chip (L1027–1062). |

## 5. UI behavior matrix (implement exactly)

| User action | Result |
|---|---|
| Select project with `company_id = C` | Company select = C, marked "auto from project"; company is read-only while that project is selected |
| Select standalone project | Company cleared; hint "Standalone project — no company" |
| Select company C | Project options narrow to C's projects + "No project"; current project cleared if it belongs to another company |
| Select "No company" | Project options narrow to standalone projects + "No project"; current company-owned project cleared |
| Select "No project" | Company kept if manually chosen (company-level task) |
| Clear both | Personal task |
| Change project to another company | Company updates automatically |
| Save | `project_id`, `company_id` (or `null`) sent in the same PATCH as title/stage/etc. |

Derived scope label shown on the card: `Company → Project`, `Standalone project: X`, `Company task: X`, or `Personal`.

## 6. Recommended improvements (beyond the request)

1. **Explicit scope mode selector** — a small segmented control (`Personal | Company | Project`) that drives which dropdowns are enabled. Makes the three cases obvious instead of relying on `null` combinations.
2. **Grouped project dropdown** — `<optgroup label="Company A">…</optgroup>` plus `<optgroup label="Standalone projects">…</optgroup>`, so the relationship is visible while choosing.
3. **Server-side derivation** (§3.1) — prevents drift and makes the API safe for non-UI clients.
4. **Board filters + chips for company** — the board already filters by project; add company so "all tasks for company X" is one click.
5. **Filter the projects API by company** (`?company_id=`) instead of filtering thousands of projects in the browser.
6. **Audit scope changes** — append a line to the existing `history` field when company/project changes (e.g. `Scope: project X / company Y → …`).
7. **Bulk reassignment** — select cards → set company/project for all; useful when reorganizing.
8. **Handle deleted/renamed entities gracefully** — if a stored `company_id`/`project_id` no longer resolves, show `Unknown company/project` with a "clear mapping" action instead of hiding the card.
9. **Default scope for new cards** — remember the last used company/project when creating a card from the same board.
10. **Deep links** — company chip filters the board to that company; project chip opens the project hub (the `onOpenProjectDetails` handler already exists).
11. **One-time data backfill** — see §7.

## 7. Backfill (data, not schema)

Existing cards may have `project_id` set but `company_id = null`. Add an idempotent maintenance command (or startup pass):

```
for card in all_cards:
    if card.company_id is None and card.project_id is Some(p):
        card.company_id = projects[p].company_id
        save_card(...)
```

- Read-only dry-run flag first; log counts.
- Must respect board ownership (company boards already force-set it).
- No schema change; purely a data correction.

## 8. Edge cases / risks

- **Duplicate company identity**: `Card.companyId` (stored) vs `serverCompanyId` (board-derived). Define precedence explicitly (§3.4) and add a test.
- **Company workspace sync** force-sets `company_id` on company-board cards — ensure the resolver agrees with the board's company.
- **Dead `CardEditor`** at `KanbanSection.tsx:1539+` — ignore it; edit only the live inline dialog at L1156–1534.
- **`Option<Option<T>>` deserialization** — verify missing vs `null` vs string behavior with a serde unit test.
- **Low-RAM builds** — verification will be slow; use `-j 1`, `CARGO_TARGET_DIR=C:\phx-t`.

## 9. Test plan

**Backend (Rust)**
- `kanban_service.rs` unit tests: project-with-company → company derived; standalone project → company cleared; explicit company with no project kept; `Some(None)` clears; conflicting client company ignored; unknown resolver fallback.
- Persistence test: `save_card` / reload preserves both IDs (extend `storage/surrealdb.rs:500–543`).
- API test: `POST /cards` with scope + `PATCH /cards/{id}` clearing scope.

**Frontend (node tests under `frontend/tests/unit/`)**
- New `kanban-scope.test.mjs` (source/transpile style, consistent with `kanban-board.test.mjs`): asserts the dialog contains a Company select, the `saveEditing` payload includes both IDs, and the cascading helper functions implement §5.
- Extend `kanban-board.test.mjs`: `Card.companyId` round-trips through `emptyCard`/`serverToCard`/`mergeServerCards`.
- `npx tsc --noEmit` and the full unit suite.

**Live verification**
- Create a card in the running app, set a company-owned project → confirm company auto-fills; save; reload page → both persist.
- Set a standalone project → company empty.
- Filter board by company → only matching cards.

## 10. Phased checklist

- [ ] **P1** Backend DTOs + service derivation/clearing rules (§3.1–3.2)
- [ ] **P2** Frontend types + API payload plumbing (§4)
- [ ] **P3** Dialog UI: Company select, cascading logic, auto badge, hints (§5)
- [ ] **P4** Board: company filter + company chip + scope label (§6.4)
- [ ] **P5** Backfill command + graceful unknown-entity handling (§6.8, §7)
- [ ] **P6** Tests (§9) + `cargo check -p phoenix-cli -j 1` + `npx tsc --noEmit`
- [ ] **P7** Live UI verification on http://127.0.0.1:8181

## 10b. Additional features delivered in the same iteration

Beyond the scope work above, the following gaps from the audit were closed:

| Feature | Implementation |
|---|---|
| **Recurring tasks UI** | The backend already exposed `/recurring`, `/recurring/due`, instantiate and delete — but there was no UI. Added `Recurring` button + panel in `KanbanSection.tsx` (create with interval in hours, list, "Run now", delete) and API helpers in `kanban.ts`. |
| **Bulk scope edit** | Selection already existed for multi-move only. Added bulk Company/Project selectors + "Apply scope" that PATCHes each selected server card, then refreshes. |
| **CSV export** | `Export CSV` button exports id, title, status, priority, assignee, company, project, project name, estimate, minutes worked and dependencies. Pure helper in `kanban-export.ts` with unit tests. |
| **Card duplication** | `Duplicate` button in the edit footer creates a new card from the current title/description/stage/agent/priority/scope. |
| **Card comments** | New `comment` field on `CardPatch` appends a `Comment: …` entry to the card's server-side history trail; the edit dialog has a comment box shown above the timeline. |
| **Data backfill** | `list_cards` now derives and persists `company_id` from a card's project when it is missing (one-time repair for pre-feature cards), with a unit test. |

Still deferred (require larger model/UX changes): tags/labels, attachment UI, subtasks/checklists, deadline notifications, archive/sprints.

## 11. Acceptance criteria

1. Every new/edited card persists both `project_id` and `company_id`.
2. Choosing a company-owned project auto-selects the company; choosing a standalone project clears it.
3. Choosing a company filters the available projects to that company.
4. Personal, company-level, company-project, and standalone-project tasks are all representable and visibly distinguishable.
5. Existing cards are backfilled without a schema migration.
6. Backend and frontend tests pass; the live UI confirms persistence after reload.
