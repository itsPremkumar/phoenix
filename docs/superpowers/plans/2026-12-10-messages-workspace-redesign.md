# Messages Workspace 2.0 - Master Plan

**Goal:** Turn the Messages page into an operations-grade conversation workspace: rooms on the left, the conversation in the middle, one context rail on the right, with the A2A / A→U / groups / unread / projects / companies vocabulary preserved and a keyboard-first navigation model.

**Design:** One primary object (the conversation); one inbox with scope + filter views; attention first; honest states; no feature removed; one owner per fact.

## Feature coverage (2026-12-10 inventory)

Every messaging-adjacent surface is placed, not dropped:

| Surface | Home in Messages |
|---|---|
| Phoenix Link messaging (external DMs) | **External filter** (already live); identity/contacts stay a link-out |
| External Phoenix transcripts, search, forensics, timeline | **Link-out**; optional rail tab for the selected external conversation (the unused `chatOnly` seam exists) |
| Phoenix Network peers: pairing, discovery, Agent Card | **Link-out**; peer conversations become a scope only after an adapter |
| Channels (platform connections) | **Link-out only** (no message-reading model) |
| Protocols: agent messages / inbox | **Filter or rail tab** for the open thread, reusing `inbox.ts` |
| Protocols: A2A registry, deliveries, blueprints, incidents, MoA | **Link-out** (global ops); a Deliveries tab only when a task id is in context |
| Files / artifacts | **Files rail tab** in the open conversation + link-out to the Files view; artifact chips stay in the transcript |
| Notifications / bell | Bell stays global; a **room-scoped mentions lens** in Messages |
| Runs / Run inspector | **Runs rail tab** (thread-scoped) + link-out to the full inspector |
| Group coordination (War Room) | **Rail tab** in group rooms (`GroupCoordinationPanel` takes a `room` prop) |
| Company group rooms | **Link-out** (already `onOpenRoom`) |
| Team Ops group rooms | Same `/groups` rooms as Messages - a duplicate shell to merge, not a second feature |
| Team Ops swarms / blackboard | **Link-out**; blackboard only with a room↔swarm anchor |
| Proactive signal inbox | **Link-out** |
| Chat shell (agent conversation) | Separate surface; shares the transcript, composer, mentions, files and notification plumbing |

Duplication findings to clean up in the phases: Messages still reads Phoenix Link contacts/identity and defines `initLinkIdentity`/`startExternal` but renders neither; `ExternalAlphaSection.chatOnly` has no caller; three inbox implementations exist over different models (thread agent-messages, bot DM queue, Protocols); the Agents rail's `inbox` destination is a placeholder.

**Phases**
- **M0** Extract modules from `MessagesSection.tsx` (move-only). Exit: the shell holds state + composition, panels live in `frontend/src/components/messages/`, existing suites green.
- **M1** Search as a mode (results replace the body, select jumps, Esc clears, explicit no-match).
- **M2** Context rail: Members / Activity / Polls / Files / Details tabs, per-tab states, overlay below 1024.
- **M3** Inbox scope + filter + attention sections (A2A collapsed, A→U filter, unread model).
- **M4** Room header contract + A2A/A→U flow labelling + composer diet (core row + Attach context).
- **M5** Polls/files/details depth (poll cards in transcript and tab, create sheet, vote/close).
- **M6** One identity/presence/unread resolver across list, header and rail.
- **M7** Keyboard (`Ctrl/Cmd+K` switcher, `Alt+↑/↓`, `/`, `Esc`), responsive 1280/1024/768/390, ARIA tabs, focus return, 44px coarse.
- **M8** Verification: retention test, house rules, screenshot matrix, final review.

Each phase is one task with tests and one revertible commit. No backend change: the existing clients (`roomRoster`, `roomActivity`, `listRoomPolls`, `createRoomPoll`, `voteRoomPoll`, `closeRoomPoll`, `fetchRoster`, `ensureRosterAgent`, `rosterBuckets`, `rosterHandles`, `fetchBots`, `listProjects`, `listCompanies`, room send/reply/stop) stay authoritative.

**House rules for every phase:** no `window.confirm`, `@ts-ignore`, `as any`, non-null `!`, lint suppression, raw palette or `text-[10px]`; a failed read is an error with its reason, never an empty success; `unreadCount: null` stays null; no read/action/panel deleted; tests are never weakened.

**Mockup:** `docs/design/messages-workspace.html` (verified in the browser).
