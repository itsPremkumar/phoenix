# External Phoenix linking lives only in External Phoenix — design

Date: 2026-12-12
Status: awaiting approval
Scope: frontend only (`frontend/`). No Rust, API, or config changes.

## Intent

External/Phoenix-Link things must exist in exactly one place: the
**External Phoenix** view (`external-alpha`, `ExternalAlphaSection`). The
Messages workspace keeps only local conversations (group rooms, local A2A
direct threads, A→U mail). The user reported the link card showing under the
A2A filter (screenshot) and said external-linking details also appear in
"many other things"; they picked full consolidation over removing only the
card and over keeping read-only external rows in Messages.

## Why (what exists today)

- The home already exists: `ExternalAlphaSection.tsx:550` mounts
  `PhoenixLinkPanel`, which owns identity (create/show), contacts, send, and
  the untrusted-remote trust note.
- But Messages also carries external linking in many places:
  - `ConversationList.tsx:998-1023` — "External · Phoenix Link / Open
    External Phoenix →" card in the fixed list header, visible under every
    filter including A2A; plus the `external` filter chip
    (`FILTER_LABELS`, more-filters row).
  - `useMessagesWorkspace.ts` — loads link messages/contacts/identity,
    merges remote agents into the conversation list as `link:*` dm rows,
    includes them in search and unread totals, marks them read on open,
    sends replies through Phoenix Link, and exports dead
    `initLinkIdentity`/`startExternal`/`linkContacts` seams that no Messages
    panel renders.
  - `RoomHeader.tsx:341-350` / `room-header.ts:172-182` — external badge,
    "Phoenix Link · end-to-end encrypted" meta, untrusted banner.
  - `search.ts` / `SearchResults.tsx` — Phoenix Link search mode and
    link-failure disclosure; `inbox.ts` — `origin: "phoenix-link"` lens
    special-cases; `types.ts` — `Filter "external"`, `Selection | link`,
    `Conv.origin/remoteName`.
- One gap the consolidation must close: `PhoenixLinkPanel` can send but
  cannot read. Today threaded reading of remote DMs happens only in
  Messages. Removing link rows from Messages without adding an inbox list
  to the panel would make remote DM history unreadable in the UI.

## Approaches considered

1. **Card-only removal** — delete the ConversationList card; keep link rows,
   External chip, search, composer, mark-read in Messages.
   Rejected: directly contradicts "in there only"; details remain in
   A2A/Direct/All counts, search, and the room header.
2. **Full consolidation + panel inbox (chosen)** — remove every Phoenix Link
   surface from Messages; External Phoenix (panel) is the only home, and the
   panel gains a message list so remote DMs stay readable there.
   Trade-off: threaded reply-from-transcript in Messages goes away; replying
   uses the panel's existing send box (address prefilled from a contact or
   message click).
3. **Read-only external rows in Messages** — no linking actions in Messages,
   but external conversations stay listed under the External filter.
   Rejected: keeps external details/counts outside External Phoenix, which
   is the user's complaint; also the most entangled variant (counts, lenses,
   header, search all still origin-aware).

## Design

### Remove from Messages (all of these)

- `ConversationList`: the external card block (`data-external-panel` in the
  list header) and its trust note; the `external` entry in `FILTER_LABELS`
  and in the more-filters chip list.
- `useMessagesWorkspace`: `lib/phoenix-link` imports; `linkMessages`,
  `linkContacts`(+error), `linkIdentity`, `newRemote`, init busy/note state;
  the identity/contacts/messages loads (Messages must no longer call
  Phoenix Link endpoints — no 503/500 noise in the inbox when the link is
  disabled); the `linkConvs` merge into `allConvs`; link branch in
  `inboxItem`, `searchableMessages`, `matchesFilter`, chip counts, and
  `totalUnread`; `openLink`, `startExternal`, `initLinkIdentity`; mark-read
  on open; the composer's `sel.kind === "link"` send branch; selection
  fallbacks that only exist for link rows. Remove the now-unused exports
  from the model object.
- `types.ts`: `Filter` loses `"external"`; `Selection` loses the `link`
  variant; `Conv` loses `origin`/`remoteName` (all rows are local).
- `inbox.ts`: drop `InboxItem.origin` and its two lens special-cases
  (`a2u` exclusion, attention input) once no row can be non-local.
- `room-header.ts` / `RoomHeader.tsx`: drop the `link`/`external` header
  contract branch and the `sel.kind === "link"` untrusted banner (the trust
  note survives in its one home, the panel).
- `search.ts` / `SearchResults.tsx`: drop the Phoenix Link search mode,
  its failure disclosure, and the `target.kind === "link"` open path.
- `MessagesSection`: drop `onOpenExternal` prop and the header copy
  "…and external conversations in one inbox"; `WorkspaceSections`: drop the
  `onOpenExternal={() => handleViewChange("external-alpha")}` wiring.
- `link.ts`: its only consumer is the Messages workspace. Counterparty
  helpers (`linkCounterparty`, `linkBelongsTo`) move to/be reused by the
  panel if the panel grouping needs them; the `ChatMsg` mapper dies with
  the Messages transcript path if nothing else uses it. No orphan file.
- Incidental comments naming link threads in Messages files
  (e.g. `ContextRail.tsx`) updated to match.

Local behavior is otherwise unchanged: groups, A2A (`direct`), A→U (`a2u`),
decisions/blockers/needs-you/unread lenses and counts recompute over local
rows only.

### Add to the one home: `PhoenixLinkPanel` message list

- On load (same effect cycle as identity/contacts), call the existing
  `listPhoenixLinkMessages()` from `lib/phoenix-link.ts` (client unchanged).
- Render messages grouped by counterparty, newest first: counterparty
  (truncated like contacts), direction (in/out), text, time, unread state.
  Bounded like contacts (e.g. latest ~20 rows) — builder settles the exact
  cap against existing panel density.
- Clicking a message or contact sets the send box's address (existing
  contact-chip behavior, extended to messages) so replies stay one click.
- Unavailable backend stays honest: surface the inbox `note` the way
  contacts already do (`available: false`), never an empty-success list and
  never a crash when the link is disabled (the current installed backend
  returns 500/503 here — the panel must degrade to its note, as today).
- No auto mark-read in the panel (non-goal for this change); read state is
  displayed, not mutated, beyond what send already does.
- The trust note remains verbatim in the panel — the single place remote
  text is read.

### Tests (update pins to the new canonical behavior, never weaken)

- `messages-section.test.mjs`, `messages-inbox-attention.test.mjs`: remove
  the retained-block pins for the card ("External · Phoenix Link", "Open
  External Phoenix →", its trust note) from the Messages list; assert
  Messages sources contain no `phoenix-link`/`data-external`/`onOpenExternal`
  and no `"external"` filter.
- `messages-final-integration.test.mjs`: the "link thread is external, not
  A2A" pin becomes "Messages has no link origin; A2A/A→U classify local rows
  only".
- `messages-search-mode.test.mjs`, `messages-room-header-composer.test.mjs`:
  drop/replace link-mode pins with local-mode equivalents; header contract
  has no `external` kind.
- Panel coverage (extend `phoenix-link.test.mjs` or the external-alpha
  view test): panel loads messages via `listPhoenixLinkMessages`, groups by
  counterparty, shows the unavailable note instead of an empty list. Keep
  the existing endpoint-registration pins (backend unchanged).

### Verification

- `bun run typecheck` in `frontend/` (tsc --noEmit) — zero errors.
- `bun run test` (unit suite) plus the touched test files explicitly, with
  counts asserted (a filter matching nothing is a failure).
- Runtime probe on the already-running Vite dev server: reload Messages —
  no external card, no External chip, no `link:` rows, no Phoenix Link
  requests from Messages; open External Phoenix — panel identity/contacts/
  send plus the new message list render (or its honest unavailable note if
  the installed backend still 500s).
- No `#[allow]`/lint suppressions, no disabled tests; strict gates in
  `AGENTS.md` unchanged (this change touches no Rust).

## Non-goals

- Backend Phoenix Link API/plugin/relay and `[phoenix_link]` config.
- `ExternalAlphaSection` peer-network transcripts, analytics, search,
  timeline, forensics tabs — unchanged. The unused `chatOnly` seam is left
  alone (separate cleanup, already noted in the 2026-12-10 redesign plan).
- Merge/reply threading for remote DMs beyond address-and-send from the
  panel; no new navigation (External Phoenix view already exists in
  `workspace-view.ts`).

## Builder latitude

Exact panel list cap/layout, whether counterparty helpers stay in
`messages/link.ts` renamed/reused or move beside the panel, and any
`FILTER_TO_INBOX` leftovers are builder calls, provided: (1) no
`phoenix-link` reference remains under `components/messages/` or in
`MessagesSection`/`WorkspaceSections` wiring, (2) local Messages behavior is
byte-for-byte the same minus external rows, (3) panel reading never fakes an
empty inbox when the link is unavailable.
