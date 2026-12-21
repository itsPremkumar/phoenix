# Implementation plan: Projects list page + full project page

Date: 2026-12-21
Design: `docs/superpowers/specs/2026-12-21-project-detail-page-design.md`

## Steps

1. **URL helpers** (`frontend/src/lib/workspace-view.ts`)
   - Add `projectPageUrl(projectId)`: the `/projects/<encoded>` alias route.
   - Keep `projectViewUrl(id)` as the canonical `?view=projects&project=` URL.

2. **Alias routes** (`frontend/src/App.tsx`)
   - `/projects` → redirect to `?view=projects`.
   - `/projects/:projectId` → redirect to `projectViewUrl(decoded id)`.
   - Empty/blank id → the Projects list, never a blank document.

3. **ProjectsSection layout** (`frontend/src/components/sections/ProjectsSection.tsx`)
   - Drop `MasterDetail`; render one page at a time.
   - List page: existing header, notices, summary, create form, search/filters,
     cards, plus a per-card "View more" affordance.
   - Project page: "Back to projects" control + the existing detail body
     (moved verbatim, still guarded by `{open === p.id && (`).
   - Keep `PageTabs`, `ProjectDetailPanel` and `ProjectInspectorSection` wiring
     unchanged.
   - `openInspector` becomes the single entry: selection + hub expansion +
     URL write (`push` for user actions, `replace` for deep-link requests).
   - Back clears selection/hub and pushes the list URL.
   - A `popstate` listener re-derives `open` and the panel from the URL.
   - The detail body shows a loading state while the list is still being read,
     and disappears to the list when the project is not found (existing
     `load()` reconciliation).

4. **Tests**
   - Update the stale premises that pinned master-detail:
     `projects-navigation.test.mjs`, `projects-design.test.mjs`,
     `project-inspector-view.test.mjs`.
   - Add `project-detail-page.test.mjs` pinning: list-only default, card
     "View more" opens the page, page URL push/replace rules, back clears,
     popstate sync, `?panel=` deep link preserved, detail JSX still mounted
     from the same source, alias route exists.

5. **Verification** (frontend gates)
   - `npm run typecheck`
   - `npm run lint`
   - `npm test`
   - `npm run test:render` (if the touched components have render coverage)
   - `npm run build` (bundle budget check) when the above pass.

## Risks

- Many static source tests pin exact strings in `ProjectsSection.tsx`; the
  move must keep the meaningful pins (staffing order, confirmed membership,
  per-project file state) by keeping the detail JSX intact.
- URL writes must not fight `ChatView`'s own `popstate` resolver: both derive
  from the same URL, and the request path uses `replaceState` so Back cannot
  loop.
- The 15s poll must not clear the open page for a project that still exists.

## Acceptance

- Opening a project hides the list and shows every detail section.
- Back shows the list again; Forward shows the project again.
- `?view=projects&project=<id>&panel=memory` opens Memory on the project page.
- `/projects/<id>` lands on the same page.
- No project detail is ever rendered beside the list.
