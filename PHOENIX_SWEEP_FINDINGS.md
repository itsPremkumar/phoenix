# Sweep findings - hunter lanes (2026-12-17, revision 77a4b87e + uncommitted fixes)

Read-only hunts against the live gateway on 127.0.0.1:8181 plus source review. Full evidence for each item is in the lane reports; this is the durable index. Status: `open` until a fix lane closes it.

## Bot mode (hunter: bot lifecycle)

| ID | Sev | Title | Owner |
|---|---|---|---|
| BOT-1 | S2 | `/api/bots/{bot}/groups` always claims no room (`rooms: []` wins over `data` with 2 memberships) | frontend/src/lib/bot-detail.ts normalizeGroups (or route) |
| BOT-2 | S2 | Saving a capability scope always renders as a refusal even on 200 (client requires a `bot` envelope, server sends `bot_id`) | frontend/src/lib/bot-capabilities.ts |
| BOT-3 | S2 | Saving a capability scope erases toolsets and skills (handler patches `Some([])` for undeclared fields) | company_workforce.rs handler |
| BOT-4 | S2 | Bot editor offers ten fields the PATCH route rejects with 422 (avatar, reports_to, succession_fallback, responsibilities, routines, status, reputation_score, task_stats, heartbeat, last_active) | frontend/src/components/chat-shell/BotDetailPanel.tsx |
| BOT-5 | S2 | Evolution ledger empty when the page opens by bot name (handlers query with the raw name, rows keyed by id) | workforce.rs profile handlers |
| BOT-6 | S2 | Model-config preview/save report `valid:true` for anything (unknown model, unknown field, credential-shaped sampling keys) | company_workforce.rs model-config handlers |
| BOT-7 | S3 | Stored model-config keys invisible and dropped by the next save | frontend/src/lib/bot-model-config.ts |
| BOT-8 | S3 | `?activity=true` ignored; activity fields never arrive | workforce.rs + frontend/src/lib/bots.ts |
| BOT-9 | S3 | Profile unread count read from `unread_count`, API sends `unread_messages` | frontend/src/lib/bots.ts |
| BOT-10 | S3 | Chat-history endpoint always reports zero unread and no messages (literals) | company_workforce.rs |
| BOT-11 | S3 | Direct-messages section can only show unread mail (`unread_only` defaults true, never passed false) | workforce.rs + BotDetailView |
| BOT-12 | S3 | Liveness "idle" unclassified; Healthy count (13) disagrees with rows | phoenix-bot storage + frontend/src/lib/bot-working-status.ts |
| BOT-13 | S3 | Per-bot pause never reaches the UI (`paused_bots` literal `{}`) | workforce.rs + bot-working-status.ts |
| BOT-14 | S3 | UI-created interval routines can never be due; cron compared by calendar day only | company_workforce.rs routines/due |
| BOT-15 | S3 | Routines table can never show task state; delete answer empty (204) | company_workforce.rs + BotRoutinesPanel |
| BOT-16 | S3 | Failed company read presented as "no employment" | company_workforce.rs + BotDetailView |
| BOT-17 | S3 | Per-bot reads accept unknown bots; model-config fabricates a plan for `not-a-bot` | company_workforce.rs |
| BOT-18 | S3 | Malformed/declared query params handled inconsistently (`limit=abc`, `target` filter) | workforce.rs |
| BOT-19 | S3 | Create-bot template silently ignored | bot_service.rs |
| BOT-20 | S3 | DM schema advertises `content`, DM route expects `message` | company_workforce.rs / workforce.rs |
| BOT-21 | S3 | Auto-forge claims a smoke test it never ran | workforce.rs forge/auto |
| BOT-22 | S3 | Bot card "Project" button performs the same action as the card click | BotProfileCard.tsx |

## Projects (hunter: projects)

| ID | Sev | Title | Owner |
|---|---|---|---|
| PRJ-1 | S2 | `/instructions` and `/instruction-threads` answer 500 for every project (typed repository not exposed) | project_instructions.rs |
| PRJ-2 | S2 | Decisions and activity feeds always empty in the UI (client reads `record.decisions`/`record.events`, server sends `data`; row fields disagree) | frontend/src/lib/project-inspector.ts + project-detail.ts |
| PRJ-3 | S2 | Pending-work counts always zero (client reads named keys, server sends `data`; lock rows use different fields; lock requests live at `/lock-requests`) | frontend/src/lib/project-detail.ts |
| PRJ-4 | S2 | Constitution panel can claim none exists (server `{constitution}`, client reads `present/markdown/sha16`) | frontend/src/lib/project-inspector.ts |
| PRJ-5 | S2 | War-room aggregate cannot feed the autonomy/governance/cost panels (server sends 6 fields, client expects 13) | projects.rs war-room + project-inspector.ts |
| PRJ-6 | S2 | Saving coordination settings reports failure after a successful save (`toCrewView` throws on the success body) | frontend/src/lib/projects.ts |
| PRJ-7 | S2 | Project rooms list members while crew says zero agents (Customer portal: room 3 members, presence/crew 0) | store-level consistency |
| PRJ-8 | S2 | Company list unreadable - the same 503 as D-40 (fix gated, pending restart) | company_os.rs (D-40) |
| PRJ-9 | S2 | Delete project does not delete: archives only, list has no archived filter, UI says "Deleted." | projects.rs delete + list |
| PRJ-10 | S3 | Lifecycle state panel "never verified"/"none recorded": 11 of 13 read fields never sent | projects.rs state + project-inspector.ts |
| PRJ-11 | S3 | "as role" context input is a dead control (query never extracted; client reads unsent fields) | projects.rs context |
| PRJ-12 | S3 | Active locks render "scope:unknown - by unknown" (server sends strings, client reads object fields) | ProjectCrewPanel + projects.rs crew |
| PRJ-13 | S3 | Self-configuration and meta-compiler panels read field names the routes never emit | project-inspector.ts |
| PRJ-14 | S3 | Several project subroutes answer 200 for a nonexistent project and initialize state on GET, while siblings 404 | parity-rest projects.rs |

## UI/UX audit (read-only, working copy)

| ID | Sev | Surface | Title | Owner |
|---|---|---|---|---|
| UX-1 | S2 | Projects | 15s auto-refresh repaints known crews as "unknown" and empties a filtered list | ProjectsSection.tsx |
| UX-2 | S2 | Messages | Live room event resets the transcript to "Reading #room…" and loses scroll | useMessagesWorkspace.ts |
| UX-3 | S2 | Board | Bulk move swallows per-card failures and clears the error banner | KanbanSection.tsx |
| UX-4 | S2 | Messages | "Open direct chat" only registers the agent; no DM opens | ConversationList.tsx |
| UX-5 | S2 | Project hub | Failed conversations read renders "No conversations yet" | ProjectDetailPanel.tsx |
| UX-6 | S2 | Chat shell | "Bot's conversations" menu item is a no-op | ProjectContextHeader.tsx |
| UX-7 | S2 | Messages | Per-message actions are hover-only with no touch override | RoomTranscript.tsx |
| UX-8 | S2 | Board | Failed preference write is swallowed; optimistic card stays | kanban-board.ts |
| UX-9 | S2 | Board | Failed hydrate looks like an empty board | kanban-board.ts |
| UX-10 | S2 | Messages | "Make this a kanban card" always targets the default board and confirms nothing | RoomTranscript.tsx |
| UX-11 | S2 | Settings | Name field says "stored only in this browser" but it persists to SurrealDB | SettingsSection.tsx |
| UX-12 | S2 | Board | A card stored as `ready` is counted but appears in no column | KanbanSection.tsx / kanban-board.ts |
| UX-13 | S3 | Messages | DM details rail says "Members in this group" and offers a dead add-member picker | MembersPanel.tsx |
| UX-14 | S3 | Board | Deadline printed twice on one card | KanbanSection.tsx |
| UX-15 | S3 | Board | Card editor renders the same history twice with different fallbacks | KanbanSection.tsx |
| UX-16 | S3 | Board | Two different "Depends on" controls with two save models | KanbanSection.tsx |
| UX-17 | S3 | Messages | "Leave room" only closes the view; membership unchanged | RoomHeader.tsx |
| UX-18 | S3 | Messages | "More room actions" menu has no outside-click/Escape dismissal | RoomHeader.tsx |
| UX-19 | S3 | Messages | Composer menus never close on Escape/outside click | MessageComposer.tsx |
| UX-20 | S3 | Messages | Forward dialog lists rooms as inert text | MessageComposer.tsx |
| UX-21 | S3 | Messages | @ button appends at the end instead of the caret | MessageComposer.tsx |
| UX-22 | S3 | Project hub | Empty crew text points at an "Add bots" control that is not there | ProjectCrewPanel.tsx |
| UX-23 | S3 | Project hub | "Add Files" quick action just opens the global Files view | ProjectDetailPanel.tsx |
| UX-24 | S3 | Shared UI | SubTabs lacks tablist/tab/aria-selected semantics | ui.tsx |
| UX-25 | S3 | Board | Card is `role="button"` containing real buttons (invalid ARIA) | KanbanSection.tsx |

## Kanban (hunter: kanban)

| ID | Sev | Title | Owner |
|---|---|---|---|
| KAN-1 | S2 | Save task silently drops Deadline/Progress/Evidence/Tests/Files/Depends-on edits on server cards (PATCH body carries none of them; they stay local) | KanbanSection.tsx saveEditing |
| KAN-2 | S2 | Clearing Agent or Estimate never persists: JSON null maps to "unchanged" for Option<Option<..>>, old value returns on reload | phoenix-kanban service DTOs |
| KAN-3 | S2 | Server-cleared Dependencies and a stopped timer are resurrected by the merge (empty list/null treated as "keep local") | kanban-board.ts merge |
| KAN-4 | S2 | Bulk move hides every failure and clears the error a failed move raised (move() never throws) | KanbanSection.tsx |
| KAN-5 | S2 | Server card fields Progress/Deadline/Evidence/Tests/Files/Acceptance dropped when mirroring; editor claims the server does not track progress | kanban.ts + kanban-board.ts |
| KAN-6 | S3 | Blank board_id treated as a real board exposing unrelated task rows as cards; unknown board fabricates a name | phoenix-kanban handlers/storage |
| KAN-7 | S3 | `/cards/{id}` addresses any task row in the store; DELETE answers 204 for a missing id | phoenix-kanban storage |
| KAN-8 | S3 | `limit` accepted but ignored on /cards and /board; board hard-capped at 500 with no pagination | phoenix-kanban handlers |
| KAN-9 | S3 | Stage filter rejects spellings (doing, verifying) that create/move accept | phoenix-kanban handlers/storage |
| KAN-10 | S3 | Live board stream and event log ignore board_id (global publish) | phoenix-kanban handlers/events |
| KAN-11 | S3 | `createRecurringCard` returns the `{definition}` envelope typed as `RecurringCardDef` | frontend/src/lib/kanban.ts |
| KAN-12 | S3 | A move with no target stage silently moves the card to in_progress | phoenix-kanban handlers |
| KAN-13 | S3 | Company aggregate coerces unmodelled stages (blocked/todo/ready) to backlog and answers 200 | parity-rest office.rs |

Kanban count cross-check: plugin store 31 cards vs company aggregate 4 - explained source difference (separate stores), not a bug.

## Messages (hunter: messages/rooms)

| ID | Sev | Title | Owner |
|---|---|---|---|
| MSG-1 | S2 | `/activity` invents `idle`/`healthy` for every member, ignores `bot`/`limit` filters, contradicts `/coordination` which reports `unknown` with no evidence | phoenix-api-collaboration groups.rs |
| MSG-2 | S2 | Open-room transcript silently capped at the 100 OLDEST messages; `message_count` repeats the truncated length; read cursor points at message #100 | groups.rs + storage ordering |
| MSG-3 | S2 | Group reads turn storage failures into HTTP 200 with empty/zero data (`unwrap_or_default`/`unwrap_or(0)`) | groups.rs, threads.rs |
| MSG-4 | S2 | SSE re-subscribes forever: stream open re-opens the room, replaces `sel`, re-subscribes (also re-issues 5 reads + read-mark per cycle) | useMessagesWorkspace.ts + sse-channel.ts |
| MSG-5 | S2 | Subgroups vanish from the Messages workspace: tree nodes carry no `scope`, client drops `children` | groups.rs node_json + groups-tree.ts |
| MSG-6 | S2 | Companies 503 read by the Messages workspace (duplicate of D-40) | company_os.rs (D-40) |
| MSG-7 | S3 | Bot-groups read contradicts itself (`rooms: []`, `rooms_checked: 0`, `data` populated); client fallback can never fire; unknown bot 200 (duplicates BOT-1/17) | company_workforce.rs + bot-detail.ts |
| MSG-8 | S3 | Escalation messages stored double-encoded (mojibake "⛔ ESCALATION" text) | groups.rs |
| MSG-9 | S3 | Pipeline room-template description double-encoded ("coder â†' reviewer â†' QA") | groups.rs |
| MSG-10 | S3 | "Leave room" performs no server action; reopens on the next list refresh (duplicates UX-17) | RoomHeader.tsx |
| MSG-11 | S3 | Invalid thread ids silently coerced to the nil thread on agent-message routes | threads.rs |
| MSG-12 | S3 | A failed DM mailbox read renders as "no direct threads" | inbox.ts |

## Contract hunter (round 2 variety hunt)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR-1 | S2 | Runs page cursor ignored; client reads `status`/`has_more`/cursor fields the server never sends - "no earlier run" and re-appending the same page | frontend/src/lib/runs-inspector.ts + threads.rs |
| CTR-2 | S2 | Run usage panel all-null: server sends tokens_in/out/cost_micros, client reads total_input_tokens/by_model/calls/... | frontend/src/lib/runs.ts |
| CTR-3 | S2 | Run transcript page 1 is the newest 100 rows, client walks forward expecting the oldest; `complete:true` on a partial transcript | runs-inspector.ts + threads.rs |
| CTR-4 | S2 | Thread token usage: server `{runs,...}`, client `total_runs` + context_usage block - tile "not reported", pressure never renders | runs-inspector.ts + threads-ext.ts |
| CTR-5 | S2 | Branch button always 422: client posts `{message_id,title}` to `/branches`; server requires `name` and the copy route is `/fork` | threads-ext.ts |
| CTR-6 | S2 | Workspace-changes: server `{run_id, changes:<number>}`, client expects a files list | runs-inspector.ts + runs.ts |
| CTR-7 | S3 | Thread runs list: client reads assistant_id/updated_at/total_tokens/message_count - agent and tokens render "not reported" | runs.ts |
| CTR-8 | S3 | Verification: server `{evidence, verified, reason}`, client expects status/report.criteria/history | runs-inspector.ts |
| CTR-9 | S3 | Compact: server `compacted:<count>`, client reads it as a boolean and prints "0 older" always | threads-ext.ts + ChatView.tsx |
| CTR-10 | S3 | Rename thread: PATCH reads top-level `title`, client sends `{metadata:{title}}` - success without renaming | threads-ext.ts |
| CTR-11 | S3 | Goal strip expects continuation-budget fields no server code emits | threads-ext.ts + ConversationGoalPanel.tsx |

## Realtime hunter (round 2 variety hunt)

| ID | Sev | Title | Owner |
|---|---|---|---|
| RT-1 | S2 | Chat-stream reconnect synthesizes frames with colliding ids: answers lost, or a truncated answer declared complete while the run continues | frontend/src/lib/phoenix/rules.ts, chat-stream.ts, sse-reducer.ts |
| RT-2 | S2 | Durable conversation watch forwards EVERY process-global doc/entry event - a watcher of one conversation receives other conversations' document contents | phoenix-durable-api routes.rs + watch |
| RT-3 | S2 | Room SSE never receives bot/agent replies (groupchat plugin writes straight to storage with no publish; ingress + coordination notices too) - main room content only arrives on the 10s poll | groups.rs + phoenix-groupchat |
| RT-4 | S2 | Durable SSE discards broadcast lag silently (no resync/error frame, unlike room/kanban streams) | phoenix-durable-api routes.rs |
| RT-5 | S3 | Named bot events go to a hub nobody subscribes to (room_id null, no bot stream) - routine-due/takeover/handback never delivered | live.rs + workforce publishers |
| RT-6 | S3 | Memory blackboard stream never sends follow=true; server closes after one snapshot and EventSource reopens forever | frontend/src/lib/memory.ts |
| RT-7 | S3 | `/api/runs/{run}/events/stream` skips the Runs/Read policy its siblings enforce | phoenix-api lib.rs |
| RT-8 | S3 | Board load has no stale guard; three triggers can overlap and an older response overwrites newer cards; background refresh clears the error banner | KanbanSection.tsx |
| RT-9 | S3 | Run stream cursor is a bare integer not bound to the run - a stale cursor from another run silently skips events | runs_surface.rs + lib.rs |
| RT-10 | S3 | Swarm stream always starts at 0, ignores Last-Event-ID, replays up to 500 frames per reconnect; client folds the server error frame into a refresh | company_workforce.rs + swarm-events.ts |
| RT-11 | S3 | Typing retraction (`is_typing:false`) still shows the actor typing for 3s | useMessagesWorkspace.ts + groups.rs |

## Fix lanes dispatched from this register

- Rust bot backend: BOT-3, BOT-5, BOT-6, BOT-13, BOT-16, BOT-17
- Rust project backend: PRJ-1, PRJ-7 (diagnose), PRJ-9, PRJ-14
- Frontend projects: PRJ-2, PRJ-3, PRJ-4, PRJ-6, PRJ-10, PRJ-12, PRJ-13
- Messages UX: UX-2, UX-4, UX-7, UX-10, UX-13, UX-17..21
- Global/projects UX: UX-1, UX-11, UX-22, UX-24
- Queued behind their file owners: BOT-1, BOT-2, BOT-4, BOT-7, BOT-9, BOT-22 (bots/chat UX lanes), UX-5, UX-6, UX-23 (chat-shell UX lane), UX-3, UX-8, UX-9, UX-12, UX-14..16, UX-25 (kanban lane after D-41)

## Queue state (single writer: the lead / round queue-writer)

The inventory tables above are the record of what exists; this table is the record of what happened to each row. A row absent here is `open`.

States: `open -> claimed -> fixing -> gated -> verifying -> closed`, or `regressed` (back to fixing), `escalated` (two failed attempts), `blocked` (reason), `deferred` (operator), `dup-of <ID>`.

`ID | state | claimed by | attempt | details | verify evidence | updated`

| ID | State | Claimed by | Attempt | Details | Verify evidence | Updated |
|---|---|---|---|---|---|---|
| BOT-3, BOT-5, BOT-6, BOT-13, BOT-16, BOT-17 | fixing | rust-bot lane | 1 | see the findings table | pending | 2026-12-17 |
| PRJ-1, PRJ-7, PRJ-9, PRJ-14 | fixing | rust-project lane | 1 | see the findings table | pending | 2026-12-17 |
| PRJ-2, PRJ-3, PRJ-4, PRJ-6, PRJ-10, PRJ-12, PRJ-13 | fixing | project-frontend lane | 1 | see the findings table | pending | 2026-12-17 |
| MSG-1, MSG-2, MSG-3, MSG-5, MSG-8, MSG-9, MSG-11 | fixing | messages-backend lane | 1 | see the findings table | pending | 2026-12-17 |
| UX-2, UX-4, UX-7, UX-10, UX-13, UX-17..21 | fixing | messages-ux lane | 1 | see the findings table | pending | 2026-12-17 |
| UX-1, UX-11, UX-22, UX-24 | gated | global-ux lane | 1 | 4 fixes; 284 matching tests pass | typecheck blocked by the project-frontend lane's files; 0 diagnostics in the lane's files | 2026-12-17 |
| bots/agents UX batch (8 fixes: evolution ledger, roster retention, card keys, hidden gallery, hub menu, sections, not-found landing, unread summary) | gated | bots-ux lane | 1 | bot/agent tests 554/554 pass | typecheck blocked by other lanes | 2026-12-17 |
| chat-shell UX batch (8 fixes: palette roster honesty, conversation claims, icon a11y, operator menu, palette semantics, plural counts, tablist pattern, runnable filter undo) | gated | chat-ux lane | 1 | 253 matching tests pass | typecheck blocked by other lanes | 2026-12-17 |
| KAN-2, KAN-6, KAN-7, KAN-8, KAN-9, KAN-10, KAN-12, KAN-13 | fixing | kanban-backend lane | 1 | see the findings table | pending | 2026-12-17 |
| D-41 | gated | kanban lane | 1 | kanban tests 60/60; typecheck blocked by the roster lane | pending final typecheck | 2026-12-17 |

New rows are added by the queue writer only, one line per row or row group, never rewriting the inventory tables.
