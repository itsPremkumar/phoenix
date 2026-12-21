# Messages filter bar: one line, one source

Date: 2026-12-21
Status: approved by the operator ("OKAY DO YOUR RECOMMENDATION")

## Intent

The Messages inbox filter bar is confusing: two rows (`Where` / `Focus`) each
start with their own **All**, and the same idea is spelled several times
(`Direct` in one row is `A2A` in the other). The operator asked for every filter
on one line and for the code to stop duplicating the same lists and counts.

## What is duplicated today

- Chip lists are hand-written in `INBOX_SCOPES`, `INBOX_FILTERS`,
  `MessagesFilterBar.FOCUS`, and again inside `chipCounts` and `filterBarCounts`.
- Four count memos overlap: `chipCounts`, `filterBarCounts`, `scopeCounts`
  (identical to `filterBarCounts.where`), `inboxFilterCounts`.
- Three vocabularies (`Filter`, `InboxFilter`, `InboxScope`) bridged by
  `INBOX_TO_FILTER` / `FILTER_TO_INBOX`.
- "All" appears twice, and "Direct" / "A2A" name the same mailbox.

## Design (chosen approach B)

- One registry, `INBOX_CHIPS` in `inbox.ts`: ordered chips, each with an id, a
  facet (`scope` / `focus`) and an optional `shared` flag for the single All.
  Labels stay in `SCOPE_LABELS` / `FILTER_LABELS`.
- `MessagesFilterBar` renders one horizontally scrollable line from the
  registry: `All`, the scope chips, a separator, then the focus chips. One
  chip per concept; the A2A chip is the scope `direct`.
- One count memo in `use-room-list.ts`, keyed by chip id, applying the other
  facet's selection. The other three count memos are deleted.
- The `InboxFilter` bridge (`INBOX_TO_FILTER`, `FILTER_TO_INBOX`,
  `inboxFilter`, `setInboxFilter`) is removed; `inboxEmptyState` takes the
  active `Filter` directly, and the list calls `setFilter`.

## Non-goals

- No change to `matchesScope` / `matchesInboxFilter` semantics.
- No change to the inbox sections, the attention model or the room list.
- No new persisted state: `scope` and `filter` stay local as they are.

## Honesty rules kept

- A chip's count is what pressing it would show, never what is on screen.
- A zero count is a measurement and still renders; unreported stays absent.
