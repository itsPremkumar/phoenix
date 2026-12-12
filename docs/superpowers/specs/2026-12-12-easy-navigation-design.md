# Easy navigation — design

Date: 2026-12-12
Status: approved by user (plan presented in chat, "YES")
Scope: frontend shell + Messages list layout. No backend/Rust changes.

## Intent

The app is hard to navigate: primary views wrap onto a second row and the
rest hide behind "More Views"; two vitals strips eat the top of every page;
in Messages the conversation list disappears when a chat opens at common
window widths; three chip rows (scope, lens, legacy "More") duplicate each
other with three different "All" chips.

## What exists today (recon)

- A grouped left rail already exists (`components/shell/AppRail.tsx`,
  `railGroups()` in `lib/workspace-view.ts`: 8 groups, 42 views) — but it is
  **off by default** behind the `ui.shell_v2` server preference, renders
  views behind per-group popover menus, and even when on, the old top
  `NavTabs` row and vitals strips stay mounted beside it.
- `WorkspaceNavHeader` renders NavTabs (primary tabs + More Views finder)
  over a vitals row (`WorkspaceVitals` clusters + FreeCatalogMenu +
  Settings) on every non-chat view.
- Messages layout (`components/messages/layout.ts`): below 1024px the
  inbox becomes a left sheet over the open conversation, so at typical
  window widths opening a chat hides the list behind an icon-only button.
- Messages filter UI is three rows over two state dimensions (scope +
  lens) plus a legacy filter row behind "More".

## Design

### Shell: rail-first, flat, always on

- `ui.shell_v2` inverts its default: the rail is **on unless the stored
  preference explicitly disables it** (`enabled === false`). A failed read
  keeps the classic shell (honest fallback, unchanged).
- `AppRail` becomes a **flat grouped list**: group headings (Home, Agents,
  Work, Collaborate, Knowledge, Company, Platform, Settings) with every
  view visible in a scrollable column — no popover menus to hunt through.
  Narrow/collapsed form keeps icons with accessible names + tooltips.
  Badges (bots/projects counts) ride on their items, as NavTabs showed.
- The rail footer carries a **compact vitals line** (gateway state +
  version + subsystem readiness, still labelled) via a new `compact` mode
  on `WorkspaceVitals`; clicking opens the Vitals page.
- When the rail is on, `WorkspaceNavHeader` drops the NavTabs row and the
  full vitals row, leaving one slim row (free-catalog menu + Settings).
  `NavTabs` itself is unchanged and still renders in classic mode.

### Messages: list stays, one filter row

- Two-pane from **768px** up: list + conversation side by side (context
  rail stays a sheet until 1280px, as today). Below 768px one pane at a
  time with a labelled "Chats" back button. Breakpoint change lives in
  `layout.ts` (`rail: 1024 -> 768`); the `list-sheet` layout remains in
  the union but is no longer produced.
- One primary chip row: **All · Unread · Groups · Direct** (presets over
  the existing scope+lens state, counts from the existing count maps).
  Everything else — Needs you, A→U, Decisions, Blockers, Projects,
  Companies, Archived — moves into a single "More" disclosure. No state
  model changes: same `filter`/`scope`/`inboxFilter` derivations, same
  hidden/unsearched/A→U notes.

### Non-goals

- No view registry/routing changes; every view id, URL and loader stays.
- No backend, preference-schema, or API changes (`ui.shell_v2` payload
  shape unchanged; only the missing-key default flips).
- Pinned chats and `is:` search syntax (phase 3 polish) are not in this
  change.

## Verification

- `bun run typecheck`; targeted suites (`app-shell-rail`,
  `shell-responsive`, `ui-cleanup-batch`, `chat-roster`,
  `workspace-view-registry`, `messages-navigation-a11y`,
  `messages-inbox-attention`, `messages-section`, `messages-final-integration`,
  `ui-legibility` for vitals) updated to the new canonical behavior, then
  full `bun run test` with counts.
- Browser screenshots at desktop width: shell (rail visible, no top tab
  wrap, one vitals line), Messages with a chat open (list still visible),
  Messages list (single chip row).
