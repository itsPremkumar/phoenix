# Projects: list page + full project page

Date: 2026-12-21
Status: approved by the operator ("YES IMPLEMENT IT")

## Intent

The Projects tab is currently a master-detail hub: the project list sits on
the left and the selected project's detail renders in a 360px-adjacent right
pane. The operator wants the Projects tab to be **only the project list**, and
every project's full detail to open as **its own page** instead of a
side-by-side pane.

## Goals

- `?view=projects` shows the project list and nothing else (search, filters,
  summary, create form, cards).
- Every card carries an explicit "View more" affordance; opening a project
  replaces the list with the project page.
- The project page contains everything the old right pane had, full width:
  header, relations, quick actions, detail tabs and the deep read-only hub.
- Opening and closing the page are real history steps: Back returns to the
  list, Forward reopens the page, and the URL is shareable.
- A `/projects/:projectId` alias route resolves to the same page.

## Non-goals

- No change to which Gateway reads or mutations exist.
- No change to the detail tabs, the deep inspector panels or their honesty
  rules.
- No second project-detail implementation: the existing detail JSX moves, it
  is not rewritten.

## Constraints

- The app's pages are query-param views under `ChatView`, so the project page
  keeps `?view=projects&project=<id>&panel=<panel>` as its canonical URL. The
  `/projects/:id` route redirects to it (the app has no separate shell for it).
- A browser refresh or a pasted link must land on the same project page.
- The list keeps its 15s poll and its filter state while a project page is
  open (the section stays mounted).

## Approaches considered

1. **Standalone route reusing the bot-detail pattern** (`/projects/:id` with
   its own data loading). Clean URL, but the project detail's mutations
   (rename, crew attach/detach, folder, share) and the shell handlers would
   have to be re-implemented or moved, and `ChatView`'s query-param navigation
   breaks under a non-root pathname. Rejected: large rewrite, duplicate detail.
2. **In-view page state (chosen).** Keep one `ProjectsSection`, render either
   the list or the project page, and push the project into the URL with
   `history.pushState`. Every deep link (`?project=`, `?panel=`) keeps working,
   the detail JSX is moved once, and Back/Forward are handled by a `popstate`
   listener. The `/projects/:id` route is a thin redirect to the same URL.
3. **Keep master-detail and hide the list with `MasterDetail collapsed`.**
   Smallest diff, but keeps the two-pane machinery and a toggle that can bring
   the pane back; it is not the page the operator asked for. Rejected.

## Design (approach 2)

- `ProjectsSection` owns two render states:
  - `open === null` → list page (existing list markup, no `MasterDetail`).
  - `open !== null` → project page: a "Back to projects" control, then the
    existing detail body (header, relation row, deep-read chips, detail tabs,
    `ProjectDetailPanel`, `ProjectInspectorSection`).
- Opening a project (card click or "View more") calls `openInspector`, which
  sets the selection, expands the deep-read hub on the requested panel, and
  pushes `?project=<id>&panel=<panel>`.
- The back control clears the selection and pushes `?view=projects`.
- `popstate` re-derives the selection and panel from the URL.
- `?project=` deep links still open the page through the existing one-shot
  request; the request is acknowledged once and opens with `replaceState`
  (the URL already names the project, so it is not a new history step).
- `/projects/:projectId` (and `/projects`) are redirect routes to the
  canonical query URLs.

## Honesty rules kept

- An unread roster is still "not reported", never zero.
- A project whose record is missing from the list still falls back to the
  list rather than fabricating a page.
- No new reads: the page renders the same data the right pane rendered.
