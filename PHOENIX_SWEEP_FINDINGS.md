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

## Lifecycle hunter (round 2 variety hunt)

| ID | Sev | Title | Owner |
|---|---|---|---|
| LIF-1 | S2 | Schedule-field PATCH removes and recreates the job as active with its old next_run_at (a finished job fires again); state-only PATCH skips the terminal guard; schedule text never parsed; null cannot clear fields | parity-rest scheduled.rs + scheduled_repository |
| LIF-2 | S2 | Recurring cron jobs with raw-text `schedule_cron` silently become terminal on claim (`next_occurrence` none -> state completed), and pause/resume refuse finished jobs - three live jobs stuck since 2026-11-26 | phoenix-scheduler + scheduled_repository |
| LIF-3 | S2 | The editor's timezone is silently dropped on create; the scheduler evaluates cron in UTC, so the preview and the execution disagree | scheduled.rs + frontend/src/lib/scheduled.ts |
| LIF-4 | S2 | `POST /groups` is an upsert: a duplicate create rewrites status (reactivating archived rooms) and removes every member not listed; the host route answers 409 | phoenix-messages handlers/service/storage |
| LIF-5 | S2 | Project rows use `configured_owner()` while members/decisions/events/locks use the compile-time store scope - a project can exist while its crew lives under another owner | phoenix-projects storage |
| LIF-6 | S2 | `acquire_lock` silently deletes a held lock and grants it to the second holder (201); the first is never told | phoenix-projects storage/handlers |
| LIF-7 | S2 | Group lifecycle pause/archive is cosmetic: archived rooms stay listed, resolve and accept messages | groups.rs + group_graph_repository |
| LIF-8 | S3 | Thread DELETE removes only the thread row - messages, runs, uploads, goals left behind; no active-run check | threads.rs + conversation/core repos |
| LIF-9 | S3 | Scheduled subresources (`/runs`, `/deliveries`, `/incidents`) answer 200 for unknown and deleted jobs while the job itself is 404 | scheduled.rs |
| LIF-10 | S3 | Recurring card definitions are one JSON blob per board: concurrent edits clobber, instantiate can mint duplicates, delete of a missing id answers 200, cron due check only compares the calendar day | phoenix-kanban recurring |
| LIF-11 | S3 | `PATCH /api/projects/{id}` returns two different shapes depending on fields; the client throws on a successful name/instructions-only save | projects.rs + frontend/src/lib/projects.ts |
| LIF-12 | S3 | Two parallel schedule APIs; `/scheduled-jobs` create answers HTTP 200 with `{"error":...}` and defaults missing fields to "" | phoenix-api lib.rs |
| LIF-13 | S3 | Deleting a bot section leaves roster rows pointing at it; the UI renders the raw section id | bot_roster_repository + bot_service |

## Boundary hunter (round 2 variety hunt)

| ID | Sev | Title | Owner |
|---|---|---|---|
| BND-1 | S2 | Thread/run pair mismatch not checked on `{usage,verification,feedback/stats,workspace-changes,events/summary}` - run B's data is served under thread A (siblings 404) | crates/hosts/phoenix-api-core/src/core/threads.rs |
| BND-2 | S3 | `/api/runs/{id}/delegations`, `/artifacts?path=x`, `/deliveries` answer 200 for `not-a-run` and the nil run | runs routes |
| BND-3 | S3 | Thread subroutes (`mode`, `name`, `network-waits`, `runs/page`, `mcp-tasks`) answer 200 for nil and malformed thread ids while `/state` and `/token-usage` 404 | threads.rs |
| BND-4 | S3 | Messages plugin `groups/{name}/{messages,activity,presence}` answer 200 for an unknown room while `/groups/{name}` is 404 | phoenix-messages handlers |
| BND-5 | S3 | `/api/notifications?min_priority=bogus` returns all rows (unknown enum silently ignored) while `types=bogus` filters to 0 | phoenix-api notifications |

Extensions: PRJ-14 also reproduces on the plugin surface (`/projects/not-a-project/events` 200); BOT-17 also covers the nil UUID.

## Truth hunter (round 2 variety hunt)

| ID | Sev | Title | Owner |
|---|---|---|---|
| TRU-1 | S2 | War-room analytics taint/unreadable/strategy are literals - "Tainted runs 0" while no taint screening exists | war_rooms.rs + WarRoomRunsSection |
| TRU-2 | S2 | War-room receipts render invented status "succeeded", 0 ms, empty model, taint "clean" - the injection warning can never render | frontend/src/lib/war-room.ts |
| TRU-3 | S2 | Subagents "Running now (10)" - all rows stale since 2026-11-20 (27 days), status derived only from stored state | company_workforce.rs (+ UI) |
| TRU-4 | S2 | Validation/reliability page reads a workload matrix the route never sends; failed run read swallowed; 0 runs -> success_rate 1.0 | operations.rs + reliability.ts |
| TRU-5 | S2 | Fleet health strip: Healthy 13, score 1.00, all responsive - while all 13 have null heartbeats and `/api/workers` says liveness_unknown:13 | phoenix-bot storage + BotLivenessStrip |
| TRU-6 | S3 | Bot plugin API turns a failed inbox/performance read into 0 unread / zero usage (the host route propagates) | phoenix-bot handlers |
| TRU-7 | S3 | Memory status: tiers (42) vs local_items (33) unreconciled; plugin status "active" is a literal and breakdown hides a failed read | memory.rs + memory-support router |
| TRU-8 | S3 | Fleet slash commands print storage failures as empty fleet / 0 unread / 0 routines / bot not found | command_handlers_fleet.rs |
| TRU-9 | S3 | Project join reports success while discarding the presence write error; leave maps a storage error to "was not a member" | projects.rs |
| TRU-10 | S3 | Workflow system durability/executors/registries: literals plus counts swallowed to 0 | workflows.rs |
| TRU-11 | S3 | Skills library shows 10 `missing:true` skills as installed/enabled green switches | skills.rs + SkillsSection |
| TRU-12 | S3 | Group tree unread badges render not-measured as 0 | useMessagesWorkspace + GroupTreeSidebar |
| TRU-13 | S3 | Composer delegation/swarm preference writes are fire-and-forget: rejection leaves the optimistic choice, silently lost on reload | delegation-preference.ts + swarm-preference.ts |

## Verifier residuals (independent verification, 2026-12-17)

All named fixes (D-1, D-33, D-35, D-36, D-39, D-41, bot-evolution-read, agent-roster-state, bot-gallery-hidden, bot-gallery-sections, bot-unread-summary, projects-section-refresh, settings-identity-copy, ui-subtabs-semantics) were re-tested and judged **holding**. Follow-ups the verifier raised (ticket, not blocking):

| ID | Sev | Title | Owner |
|---|---|---|---|
| V-1 | S3 | `thread-reads.read()` single-flight key has no generation: a reload issued while an older history read is in flight can apply the older response | frontend/src/lib/thread-reads.ts |
| V-2 | S3 | `SubTabs` lacks `aria-controls` and keyboard navigation, and both production call sites omit `ariaLabel` | frontend/src/components/ui.tsx + call sites |
| V-3 | S3 | A blocked reason cleared on the server never reaches an existing local mirror (documented deliberate, PATCH cannot clear it) | kanban.ts |
| V-4 | S3 | `moveOnServer` falls back to the pre-patch version when a PATCH response carries no version - a 409 edge remains | KanbanSection.tsx |
| V-5 | S3 | `mergeServerCards` still ignores server clears for `files` (empty array) and `deadline`/`evidence`/`tests` (null); only dependencies and the timer honour canonical-row clears | kanban-board.ts |
| V-6 | S3 | The board read generation guard does not cover answers arriving during the 350ms debounce delay | ProtocolsSection.tsx |
| V-7 | S3 | A `success_rate` sent without any run count is still displayed as measured | frontend/src/lib/reliability.ts |
| V-8 | S3 | The preference-wrapper heuristic can mis-unwrap a genuine object payload shaped exactly `{value: <non-object>}` (the host never wraps objects, but such a payload is indistinguishable) | frontend/src/lib/preferences.ts |
| V-9 | S3 | A retry closure resubmits the failed write's captured form values, not the user's later edits | WorkflowsSection.tsx retry paths |

Verifier round 2 (independent, temp-dir per commit): 13/14 commits HOLD with adversarial counterexamples attempted; `7131fc24` was flagged for a self-failing workshop pin that the current tree has already superseded (workshop.test.mjs EXIT=0 now).

Verifier note: the checkout was being edited concurrently during verification; nothing named was red at the final snapshot, but `tsc` must be green on a stable revision before treating the tree as whole.

## Contract hunter round 2 (workflows, ops, settings, memory)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR2-1 | S2 | Dynamic perceive: server `{observed, proposal}`, client reads `perception/goal/resources` - Perceive crashes | frontend/src/lib/workflows.ts |
| CTR2-2 | S2 | Dynamic execute: server persists a workflow and returns `workflow_json`; client reads `metadata.acceptance_passed` - nothing executed | workflows.ts |
| CTR2-3 | S2 | /workflows/turns requires `run_id` in the body; client never sends it - every turn 404s | workflows.ts |
| CTR2-4 | S2 | Signal result: server `{id, signals}`, client expects `{run, event, matched_nodes...}` - empty run written into the map, always "Released no node" | workflows.ts |
| CTR2-5 | S2 | Fork: server returns the new run keyed `id`; client reads `run_id` and discards its request options - "Forked into run ," | workflows.ts |
| CTR2-6 | S2 | Replay: server `{replayable, events, history}`, client `ReplayReport` - always renders MISMATCH | workflows.ts |
| CTR2-7 | S2 | Run events: server `{data:[...]}`, client reads `d.events` - always empty | workflows.ts |
| CTR2-8 | S2 | Run report: server `{id, workflow_id, state, nodes_completed, results, error}`, client expects status/observability/durability/provenance - blank panel | workflows.ts |
| CTR2-9 | S2 | Integration health: server `{data:[{plugin, state, category...}]}`, client expects manifest/coverage/autonomy - every panel empty | frontend/src/lib/integration.ts |
| CTR2-10 | S2 | Context windows: server `{data:[{id, provider, context_window, max_output_tokens}]}`, client expects `{reported, models:[...]}` - "no context-window policy" while 200+ rows were sent | frontend/src/lib/context-window.ts |
| CTR2-11 | S2 | Compensate: server `{id, compensated, nodes}` + event, client expects `{run_id, executed...}` - "Compensation not executed" after it ran | workflows.ts |
| CTR2-12 | S2 | Admin config: server sends `sections` as an ARRAY (+count), client expects a MAP keyed by section id - all sections "not reported" | frontend/src/lib/runtime-config.ts |
| CTR2-13 | S3 | Run patch: server merges into results, client expects `{status, new_graph_version}` - "Patch unknown" | workflows.ts |
| CTR2-14 | S3 | Hydrate: server requires a JSON body with workflow_id; client posts none - 400 | workflows.ts |
| CTR2-15 | S3 | Memory lifecycle watermark: client sends `?owner=`, server reads only `workspace` - typed owner ignored | frontend/src/lib/memory.ts |

## Lifecycle hunter round 2 (uploads, companies, channels, DMs, skills, MCP, memory)

| ID | Sev | Title | Owner |
|---|---|---|---|
| LIF2-1 | S2 | Thread uploads store metadata only - content is never written, no download route, advertised limits never enforced, delete by filename removes all, listed size is always 0 | threads.rs + conversation repo |
| LIF2-2 | S2 | `DELETE /api/companies/{slug}` deletes only the Company OS document; the legacy row remains and the next GET re-imports it - a deleted company comes back | companies.rs + company_os.rs |
| LIF2-3 | S2 | Channel binding redemption: connection created first, one-time code consumed with a discarded write - racing redemptions can both mint connections | channels_ext.rs |
| LIF2-4 | S2 | Thread agent inbox parses `mark_as_read` but never uses it; nothing updates status/read_at/acked_at, so DMs stay unread forever (the bot inbox has read/ack, the thread inbox does not) | threads.rs + conversation repo |
| LIF2-5 | S3 | Skills listed as installed/missing cannot be disabled: update_skill only accepts discovered names, so the toggle 404s | skills.rs |
| LIF2-6 | S3 | Skill removal deletes only the skill row - tiers, revisions, history and exports still list it | skills.rs + skill_repository |
| LIF2-7 | S3 | MCP config CRUD writes ledger rows only; the runtime registry has no unregister, so a deleted server keeps its tools until restart | mcp_ext.rs + serve.rs |
| LIF2-8 | S3 | Channel disconnect flips a ledger row; the live adapter is never unregistered - delivery continues until restart | channels_ext.rs + manager |
| LIF2-9 | S3 | Notifications apply the SQL limit before the in-memory filters, so filtered pages silently lose matches (`types=info&limit=5` -> 0 while 8 exist) | operations.rs |
| LIF2-10 | S3 | `GET /api/notifications/test` mutates (inserts a row); no DELETE exists; mark-read on an already-read row 404s (not idempotent) | operations.rs |
| LIF2-11 | S3 | `DELETE /api/memory` clears only workspace items - every other tier and scope survives despite the "full clear" name | memory.rs |
| LIF2-12 | S3 | `/api/memory/facts` ignores `limit` and mixes refuted/superseded rows into live facts | memory.rs |
| LIF2-13 | S3 | Skills reload re-enables every disabled skill (disable removes the row; reload re-registers with enabled=true) | skills.rs |
| LIF2-14 | S3 | Custom skill edit discards row/doc write errors - a 201 can hide a skill that was never created | skills.rs |
| LIF2-15 | S3 | Memory lifecycle pass swallows a failed proactive-candidate upsert | memory.rs |

## Plugin truth hunter (round 2)

| ID | Sev | Title | Owner |
|---|---|---|---|
| TRU2-1 | S2 | phoenix.bot.core `/{id}/inbox` answers 500 "bot not found" for a name that `/{id}` resolves, and 500 (not 404) for unknown bots - the repo queries only by id | phoenix-bot api/handlers + service |
| TRU2-2 | S2 | phoenix.bot.core performance: with runs, success_rate is literal 100.0, completed=total, failed=0, avg 0.0; "reputation" is min(tokens,100) and the tier derives from token volume | phoenix-bot storage |
| TRU2-3 | S3 | phoenix.memory.core recall ignores the declared `memory_type`, swallows the substrate error to `hits: []`, and `count` can exceed both lists | memory-support router |
| TRU2-4 | S3 | phoenix.messages.core presence fabricates `status:"active"` and `last_seen_at = request time` for every active member; others are omitted | phoenix-messages storage |
| TRU2-5 | S3 | Messages are created unread and nothing ever marks them read (no read route); every message stays "unread" forever | phoenix-messages |
| TRU2-6 | S3 | phoenix.bot.core capabilities: requested/effective/capabilities are three clones, denials and effect are literals, the known catalog shares no names with real capabilities | phoenix-bot service |
| TRU2-7 | S3 | phoenix.kanban.core /board /metrics /events accept column/status/assignee/company/project filters but ignore them | phoenix-kanban handlers |
| TRU2-8 | S3 | phoenix.proactive.core status: 579 ticks but 0 emitted beside 6 pending cards; "Autonomous Acts" is fed from trust_changes; client hardcodes fields the server never sends | proactive router + ProactiveSection |
| TRU2-9 | S3 | phoenix.bot.core kill-switch reports `engaged_at` while `engaged:false` (the host calls it changed_at) | phoenix-bot storage |

Extensions: TRU-7 (plugin status/overview hardcode default scope and disagree in shape/key spelling), BOT-7 (plugin model-config drops the model and plan), MSG-3 (get_group embeds a defaulted message list), MSG-2 (plugin messages ignore limit/cursor).

## Boundary hunter round 2 (auth surfaces, /v1, durable, company GETs)

| ID | Sev | Title | Owner |
|---|---|---|---|
| BND2-1 | S2 | `/v1/**` (OpenAI-compat assistants/threads/messages/runs) enforces no credential - a bogus cookie/bearer gets 200 while `/api/*` 401s; anonymous runs in the installation scope | assistants.rs + auth middleware |
| BND2-2 | S2 | `/api/durable/**` is merged after the auth layer with no Principal check - anonymous create/read/submit (submit starts an agent run with coding tools) | phoenix-api lib.rs + durable routes.rs |
| BND2-3 | S2 | Durable POSTs (`submit`, `reset`, `configure`, `compact`) accept a never-created conversation id, write state and answer 200 - a phantom conversation becomes readable | phoenix-durable-api routes + conversation |
| BND2-4 | S3 | Durable reads answer 200 with an error body for unknown ids; abort on unknown answers 200; watch/events open forever |
| BND2-5 | S3 | Credential handling is non-uniform: with auth disabled an invalid cookie/bearer is still 401 while no credential is 200 |
| BND2-6 | S3 | The client claims CSRF double-submit but the backend has no CSRF reader (Origin check only) |
| BND2-7 | S3 | Company kanban list filter is exact-string (doing/Doing/bogus -> 0) while create canonicalizes and rejects; `limit` ignored |
| BND2-8 | S3 | Company GETs initialize durable state via load_or_create (a GET writes) |
| BND2-9 | S3 | `POST /api/runs/stream` accepts an arbitrary thread_id with no validation and persists a dangling request row |

Extensions: BND-3 (uploads/limits accepts nil/malformed), LIF2-1 (upload stores the name verbatim, ignores limits and MIME), RT-9 (same unbound cursor on chat/thread run streams).

Non-findings verified: `/api/companies/{slug}` 404s consistently, company state routes do not double-create, uploads/list validates the thread, chat stream validates permission/visibility/cursor range.

## Build / tooling defects

| ID | Sev | Title | Owner |
|---|---|---|---|
| BLD-1 | S2 | `phoenix-tools` declares `default = []` but references its `multimodal`/`computer` modules unconditionally, so `cargo check -p phoenix-api-execution` or `-p phoenix-api-company-enterprise` without those features fails at HEAD (a pre-existing feature-gating break, confirmed independently by three lanes) | **fix applied** `phoenix-tools` src/lib.rs + handlers.rs cfg-gated at every use site; all four feature combinations and both consumers now `cargo check` EXIT=0; tests identical in both configs (23 pre-existing environmental failures: no external store, C:\workspace missing). Residual: `phoenix-host-composition` still reads COMPUTER_FAMILY unconditionally; CLI `--no-default-features` unverified |
| BLD-2 | S2 | With `computer` enabled, `ComputerObserve`/`ComputerAct` are advertised in the tool specs but never added to `handlers::all()` - the computer tools cannot be dispatched (pre-existing; dead-code warnings are the symptom) | crates/plugins/tools/phoenix-tools handlers |

## UI/UX hunter round 3 (runs, war room, workflows, settings, channels, skills, scheduled, shared primitives)

| ID | Sev | Title | Owner |
|---|---|---|---|
| UX3-1 | S2 | Run inspector shows the previous run's prompt/tools/tokens after selecting another run (selection effect ignores runId) | RunInspectorSection.tsx |
| UX3-2 | S2 | War Room run evidence races: quickly clicking A then B can leave B highlighted while A's transcript shows | WarRoomRunsSection.tsx |
| UX3-3 | S2 | Enter/Space on a focused "Stop this run" is intercepted by the card's key handler - the stop never fires | RunsSection.tsx |
| UX3-4 | S2 | A failed run-list read in Workflows renders "No runs yet" with no reason | WorkflowsSection.tsx |
| UX3-5 | S3 | "Try again" in workflow ErrorBox only clears the message | WorkflowsSection.tsx |
| UX3-6 | S3 | Embedded inspector renders two h1 page headers and a nested scroll container | RunInspectorSection.tsx |
| UX3-7 | S3 | Failed model-catalog read shows "empty model catalog" + 0 badge | SettingsSection.tsx |
| UX3-8 | S3 | Integration Refresh flashes "Refreshed." before the re-read resolves | IntegrationSection.tsx |
| UX3-9 | S3 | Failed transcript read renders as "No transcript available" | WarRoomRunsSection.tsx |
| UX3-10 | S3 | "Errors only" filter keeps failure-bearing types, not failures; copy/tooltip overclaim | RunReplayControls.tsx |
| UX3-11 | S3 | One substrate tab's error makes the Records tab claim the whole substrate is unavailable | MemorySection.tsx |
| UX3-12 | S3 | "Capabilities 0/0 enabled" printed when no catalog was reported | IntegrationSection.tsx |
| UX3-13 | S3 | Instance card reads "vunknown · commit unknown · update unknown" | SettingsSection.tsx |
| UX3-14 | S3 | Greeting preview claims the typed draft is the saved identity | SettingsSection.tsx |
| UX3-15 | S3 | Feature flags render "unreachable" with Retry while the read is still in flight | SettingsSection.tsx |
| UX3-16 | S3 | Any action disables every channel control (busy key ignored) | ChannelsSection.tsx |
| UX3-17 | S3 | Proposals header says "Review requested (0)" beside a failed read | SkillsSection.tsx |
| UX3-18 | S3 | Commands card counts all shortcuts but renders 40 with no note | SystemSection.tsx |
| UX3-19 | S3 | Cron preview stays after the expression/timezone is edited | ScheduledSection.tsx |
| UX3-20 | S3 | Context-windows header keeps "Reading..." beside the error | ContextWindowsPanel.tsx |
| UX3-21 | S3 | Feishu/Lark tab is a raw JSON blob truncated at 2000 chars | ChannelsSection.tsx |
| UX3-22 | S3 | PageTabs tabs have no id/aria-controls; panels named only by aria-label | PageTabs.tsx |
| UX3-23 | S3 | SelectableGroup uses radio roles with no roving tabindex or arrow keys | ui.tsx |
| UX3-24 | S3 | Quorum policy and Stance are bare wire tokens with no explanation | WarRoomRunsSection.tsx |
| UX3-25 | S3 | RFC title/proposal fields have placeholders only - unlabelled for screen readers | WarRoomSection.tsx |

## Truth hunter round 3 (views honesty)

| ID | Sev | Title | Owner |
|---|---|---|---|
| TRU3-1 | S2 | Workflows runs panel claims "no list-runs endpoint" while `/api/workflows/runs` answers 200 and `listWorkflowRuns()` exists but is never called - persisted runs unreachable | WorkflowsSection.tsx |
| TRU3-2 | S3 | Run history hard-capped at 100 with no total/cursor; "Active runs" filters that capped page instead of the active-runs route | phoenix-api lib.rs + RunsSection |
| TRU3-3 | S3 | War-room transcript reads 10,000 contributions but shows only `limit` (500) with `count` = shown and no truncation field; gap_free computed over all rows | war_rooms.rs |
| TRU3-4 | S3 | Failed war-room transcript read renders "No transcript available" (duplicate of UX3-9) | WarRoomRunsSection.tsx |
| TRU3-5 | S3 | "Duration p95 0ms" tiles claim a measured zero when no room was closed (count 0 never shown) | WarRoomRunsSection + war_rooms.rs |
| TRU3-6 | S3 | Run evidence header "0/1 agreed (any)": required_votes hardcoded 1, eligible_voters = votes cast, agreement = room state | frontend/src/lib/war-room.ts |
| TRU3-7 | S3 | Run usage: "cost unavailable" from a 0 cost, "partial walk" from a walk that never ran - pricing_configured/calls_complete are client-derived | runs.ts + RunUsagePanel |
| TRU3-8 | S3 | Terminal badge says completed (green) but no "Recheck evidence" control: isTerminalSuccess accepts only "success" | runs-inspector.ts + RunInspectorSection |
| TRU3-9 | S3 | Delivery/artifacts "none" sentences when the bounded walk may have been partial | RunInspectorSection + runs-inspector.ts |
| TRU3-10 | S3 | Integration manifest coverage "(0)" and "Capabilities 0/0" measured zeros while the endpoint reports neither | IntegrationSection.tsx |
| TRU3-11 | S3 | Per-model "escalates to none larger declared" asserts a comparison that never ran (escalationCandidate always null on the ops payload) | context-window.ts |
| TRU3-12 | S3 | Watermark read swallows every error: a 503 renders as "No durable lifecycle watermark recorded yet" | memory.ts |
| TRU3-13 | S3 | Skills proposals: server maps a failed read to `[]`, client catch does the same - failure indistinguishable from zero | skills.rs + skills.ts |
| TRU3-14 | S3 | Notification sound checkbox renders checked though no sound preference row exists (absence mapped as on) | notifications.ts |
| TRU3-15 | S3 | Channels: Connect button offered on providers that are `connectable:false` with an `unavailable_reason` the client drops | channels.ts + ChannelsSection |
| TRU3-16 | S3 | Scheduled rows label a stale past `next_run_at` as "next" on completed/paused jobs | ScheduledSection.tsx |

## Contract hunter round 3 (views)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR3-1 | S2 | Workforce Insights: server `{data:[{severity,advice}]}`, client reads `{recommendation,max_workers,reasons}` and `.map`s undefined - TypeError, view falls to the ErrorBoundary | frontend/src/lib/workforce.ts |
| CTR3-2 | S2 | Skills workshop Propose: server requires `skill_name`+`title` and stores `body`; client sends `{skill_name,candidate_markdown,evidence}` - always 422 | workshop.ts |
| CTR3-3 | S2 | Skills workshop Distill: server reads `sources[]` and answers `proposal_json`; client sends `{name,description,steps}` - always 400 | workshop.ts |
| CTR3-4 | S2 | Skills workshop Publish: server reads `skill_name/title/body/rationale`; client sends `{name,description,markdown_content}` - always 400 | workshop.ts |
| CTR3-5 | S2 | Channels roster: server rows `{id,state,enabled,respond_to,allowed_users}`, client reads `name/channel/connected/running` - blank labels, duplicate keys, "0 running" for a healthy adapter, Restart posts `/channels//restart` | channels.ts |
| CTR3-6 | S2 | Curator run: server ignores `dry_run`, performs real tier writes and answers `{observed,promoted}`; client prints "Dry run: stale 0, archive 0, merge groups 0" | workforce.ts |
| CTR3-7 | S3 | Curator panel: server `{tiers,recent}`, client `{states,last_summary,run_count}` - always "No run yet." | workforce.ts |
| CTR3-8 | S3 | Skill usage: envelope `{data}` vs `d.usage`; row keys `skill_name/count/last_used_at` vs `name/uses/created_by` | workforce.ts |
| CTR3-9 | S3 | Workshop evaluate: server `{id,skill_name,verdict}`, client parses a full proposal; the evaluated row then disappears from the list |
| CTR3-10 | S3 | Artifact archive: server `{state, archive}` (200 even when not archived), client reads `file_count` and a 409 that never happens | runs-inspector.ts |
| CTR3-11 | S3 | Scheduled list ignores `next_cursor` - tasks beyond the first 100 are unreachable | scheduled.ts |
| CTR3-12 | S3 | Incident resolve sends no JSON body; server requires `{resolution}` - always 400 | protocols.ts |
| CTR3-13 | S3 | Deliveries rows are ledger envelopes `{body:{occurrence_id,...}}`; client reads them flat - Occurrence "-", Status "pending" | protocols.ts |
| CTR3-14 | S3 | War-room tally computed from a 1000-contribution slice, presented as the room's complete vote counts | war_rooms.rs + war-room.ts |
| CTR3-15 | S3 | Ops status: client reads uptime/server_time/docs_enabled (never sent) and hardcodes version "" while ignoring the real one | frontend/src/lib/workspace.ts |

Extensions: TRU-1 (AnalyticsPanel prints literal "null unreadable"/"null"), TRU3-14 (`enabled` also defaults true), TRU2-3 (host recall count > hits).

## UI/UX hunter round 4 (settings depth and platform views)

| ID | Sev | Title | Owner |
|---|---|---|---|
| UX4-1 | S2 | Workspace Profile claims "Runtime Architecture: LangGraph + FastAPI Super-Agent" | SettingsSection.tsx |
| UX4-2 | S2 | One failed model-catalog read rejects a single Promise.all: header "Offline", flags "unreachable", subsystems "unavailable" - while the model grid still lists builtin models | SettingsSection.tsx |
| UX4-3 | S2 | Provider keys: after loading A's keys, editing the provider field to B makes Remove delete B's key (dialog names only the key ref) | RuntimeConfigSection.tsx |
| UX4-4 | S2 | Sentinel overview/pass result read fields the route never sends - "no passes recorded", scanned 0, no summary | SentinelSection.tsx + lib/sentinel.ts |
| UX4-5 | S2 | Sentinel handoffs/pass history: blank ids, duplicate keys, "nobody yet", no Decide buttons, newest pass last while the caption says newest first | SentinelSection.tsx |
| UX4-6 | S2 | Sentinel fault kinds: "Repair strategy: none" and "not reported" while the server's own detail text never appears | SentinelSection.tsx |
| UX4-7 | S2 | Resolve handoff: pressing Cancel in the prompt still records a resolution | SentinelSection.tsx |
| UX4-8 | S3 | Protocols: every keystroke in an id field fires a server read, no debounce, no stale guard | ProtocolsSection.tsx |
| UX4-9 | S3 | A failed Register replaces the successfully-read A2A registry with its error | ProtocolsSection.tsx |
| UX4-10 | S3 | Team Ops work board: column header count N but only 12 cards rendered, no disclosure | TeamOpsSection.tsx |
| UX4-11 | S3 | While one swarm verb is in flight, other swarms' buttons look enabled and do nothing | TeamOpsSection.tsx |
| UX4-12 | S3 | Peer search with no matches shows the "No peers reported" empty state | PeerNetworkSection.tsx |
| UX4-13 | S3 | Clipboard/mark-read failures land in the page error box whose Retry re-reads the whole network | PeerNetworkSection.tsx |
| UX4-14 | S3 | Utilities tools: a failed read still says "No toolsets are defined" and "0 visible" | UtilitiesSection.tsx |
| UX4-15 | S3 | Learning graph tiles print 0 for omitted counts | UtilitiesSection.tsx |
| UX4-16 | S3 | Effects: over-long reason still submits ("Record verdict" enabled) | EffectsSection.tsx |
| UX4-17 | S3 | Runtime config: invalid JSON textarea still says "In sync with the Gateway" | RuntimeConfigSection.tsx |
| UX4-18 | S3 | "Reload from disk" unmounts editors and loses unsaved section text with no confirmation | RuntimeConfigSection.tsx |
| UX4-19 | S3 | Mods held-action checkbox says approving releases the action, while the same panel says a decision never starts anything | ModsSection.tsx |
| UX4-20 | S3 | External Phoenix badge "Polling every 10s" while only the conversation index polls - events never update without Live | ExternalAlphaSection.tsx |
| UX4-21 | S3 | External Phoenix copy says "This Python build has no FTS5" | ExternalAlphaSection.tsx |
| UX4-22 | S3 | Appearance: "Autoplay replies" control whose own description says it is not wired | SettingsSection.tsx |
| UX4-23 | S3 | "Hard Reload Web App" performs a normal reload | SettingsSection.tsx |
| UX4-24 | S3 | Custom endpoint: Base URL marked required but blank silently uses the Ollama URL | SettingsSection.tsx |
| UX4-25 | S3 | Completion: reviewer recorded as "panel" when the name is empty; one reason field reused for cancel and block | CompletionSection.tsx |

## Contract hunter round 4 (plugin APIs)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR4-1 | S2 | proactive Tick: client omits required `occurred_at` and 4 of 5 select options are not SignalKind wire names - every tick 422s | frontend/src/lib/proactive.ts |
| CTR4-2 | S2 | proactive Attention: client offers focused/in_meeting/sleeping (server answers 400) and cannot show the server's `engaged` | proactive.ts |
| CTR4-3 | S3 | proactive trust: server `{levels, events}`, client reads `records` (always empty) | proactive.ts |
| CTR4-4 | S3 | proactive insights: server `{insights, count}`, client rows() rejects it; row fields differ | proactive.ts |
| CTR4-5 | S3 | proactive inbox: server sends description/priority/recommended_action, client reads body/priority_tier/verdict | proactive.ts |
| CTR4-6 | S3 | superagent overview needs_person rows: server ticket_id/short_slug/... vs client id/slug/domain/updated_at | proactive.ts |
| CTR4-7 | S3 | proactive config admission rows `{source_id, scope, explicit_cell...}` vs client `{cell, strength, kind}` - unchecked cast | proactive.ts |

## Lifecycle hunter round 3 (workflows, goals, agents, subagents, threads, war rooms, deliveries)

| ID | Sev | Title | Owner |
|---|---|---|---|
| LIF3-1 | S2 | No plan-approval route exists, so `start_run` without an explicit plan_version always 409s - the UI's Start never works | workflows.rs + workflow_admission.rs |
| LIF3-2 | S2 | PATCH goal `state:paused` (or failed) passes the transition table then 500s: the owner update whitelists only draft/planning/active/completed/cancelled; completing with open tasks answers 200 unchanged + integrity flag | phoenix-api lib.rs goals handler |
| LIF3-3 | S2 | Agent delete only archives: `check` still says unavailable:false, recreating the name 500s on the unique index, no unarchive route - the name is unusable forever | agents_ext.rs |
| LIF3-4 | S3 | `POST /api/bots/{id}/state` calls an inherent `unavailable(...)` implementation - the route can never change state, and an archived bot can never be restored | workforce.rs + facade |
| LIF3-5 | S3 | Terminal-run guard lets `/resume` and `/recover` restart completed/cancelled runs; patch/signals have no terminal check at all | workflows.rs |
| LIF3-6 | S3 | `DELETE /api/subagents/{name}` only cancels (state=cancelled); the row stays listed everywhere | company_workforce.rs |
| LIF3-7 | S3 | Bot delete leaves bot_settings (unique by name), profile revisions/proposals, inbox and thread roster rows - a new bot with the same name inherits them | bot_repository.rs |
| LIF3-8 | S3 | Quarantine replay discards the resolve result and always answers replayed; a discarded record can be flipped to replayed | workflows.rs |
| LIF3-9 | S3 | Thread fork with an unknown `at_message_id` answers 200 with an empty forked thread | threads.rs + conversation repo |
| LIF3-10 | S3 | Artifact PUT creates a new row per call for the same path (second write unreadable), stores only content length, no delete | threads.rs + conversation repo |
| LIF3-11 | S3 | Thread undo appends a marker and reverts nothing; with >500 history rows it points at the 500th | threads.rs |
| LIF3-12 | S3 | `?room=` is echoed in war-room analytics but never used; the room list ignores it | war_rooms.rs + war-room.ts |
| LIF3-13 | S3 | Delivery receipt id derives from (owner,run,kind) only - a second delivery drops its target/detail and reports existing |
| LIF3-14 | S3 | Completing a running subagent batch with pending tasks is accepted; pending tasks are stranded and the batch cannot be reopened | batch_repository.rs |
| LIF3-15 | S3 | `sweep-waits` reports `swept:N` while changing nothing | workflows.rs |

Extensions: LIF-8 (thread DELETE leaves ~12 dependent tables behind), BND2-4 (durable by-id reads 200 with error body), CTR3-10 (artifact archive writes a marker only).

## Documentation accuracy hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| DOC-1 | S2 | frontend/src/content/en/harness/*.mdx describe a Python/LangChain/FastAPI product (config.yaml, APIRouter, app/gateway); no code imports .mdx | frontend/src/content/en/harness |
| DOC-2 | S2 | docs/user/CONFIGURATION.md says connection tuning is "not yet exposed in phoenix.toml" while `[database.surreal.tuning]` is documented and parsed | docs/user/CONFIGURATION.md |
| DOC-3 | S3 | phoenix.toml.example claims every section is reloadable, contradicting its own restart-bound note | phoenix.toml.example |
| DOC-4 | S3 | AGENT_RUNTIME.md cites a nonexistent MAX_GOAL_LOOP_TURNS and stale line anchors | docs/architecture/AGENT_RUNTIME.md |
| DOC-5 | S3 | Docs name a run state `ApprovalRequired`; the real state is `AwaitingApproval` | 6 docs |
| DOC-6 | S3 | CORE_ENGINE.md claims an old SurrealDB fallback (4.0.1); it is 4.1.0 | docs/architecture/CORE_ENGINE.md |
| DOC-7 | S3 | SURREALDB_ARCHITECTURE.md claims stale 4.0.1 pins and a Letta surrealkv mapping that do not exist | docs/architecture/SURREALDB_ARCHITECTURE.md |
| DOC-8 | S3 | PROJECT_FACTS.json stale: 46/116/1341 vs generated 47/117/1346 (its own checker fails) | docs/PROJECT_FACTS.json |
| DOC-9 | S3 | "1,341 unique host paths" stale (1,346 today; manifest 1,351) | docs/user/API_REFERENCE.md |
| DOC-10 | S3 | Migration counts/tables/indexes stale in SURREALDB_ARCHITECTURE.md | docs/architecture/SURREALDB_ARCHITECTURE.md |
| DOC-11 | S3 | "116 migration versions" stale (117) | docs/FEATURES.md |
| DOC-12 | S3 | "24 [[test]] targets" in storage-surrealdb; it declares 26 | docs/development/TESTING.md |
| DOC-13 | S3 | TOOLS_AND_MCP points at the wrong phoenix.toml.example line range | docs/user/TOOLS_AND_MCP.md |
| DOC-14 | S3 | MEMORY_MANAGEMENT describes `[memory.embedding_provider]` as a table; it is a scalar key | docs/user/MEMORY_MANAGEMENT.md |
| DOC-15 | S3 | Fixture README says 8,875 canonical model entries; the cache has 9,049 | tests/integration/phoenix-models/fixtures/README.md |
| DOC-16 | S3 | AGENT_RUNTIME test-attribute counts stale (309/122 vs 338/132) | docs/architecture/AGENT_RUNTIME.md |
| DOC-17 | S3 | Middleware order documented reversed (CORS vs catch-panic) | docs/user/API_REFERENCE.md |
| DOC-18 | S3 | MODEL_PROVIDERS says README/llms counts are stale; they are current | docs/user/MODEL_PROVIDERS.md |
| DOC-19 | S3 | "phoenix.toml.example is 1,184 annotated lines" - it is 1,216 | docs/user/CONFIGURATION.md |
| DOC-20 | S3 | `FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md` has a malformed link (`?:react|react-dom|...`) that fails `check-docs.mjs` for the whole repo | FRONTEND_OPTIMIZATION_PLAN_ADVANCED.md |

## Contract hunter round 5 (supervisor, external phoenix, protocols, files, sentinel)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR5-1 | S2 | Supervisor: `/api/autonomy/status` sends `{sentinel,last_run,signals_total,escalations_total,escalations_open}`, client reads `supervisor/config/notes` - every panel "not reported" | frontend/src/lib/supervisor.ts |
| CTR5-2 | S2 | Supervisor history/signals: server ledger records with `body`, client reads flat report fields - blanks and zeros, amber badge always | supervisor.ts |
| CTR5-3 | S2 | "Run repair pass" sends `{auto_heal}` which the server never reads; the UI promises repair/verify/revert that never happen | supervisor.ts + sentinel UI |
| CTR5-4 | S2 | External Phoenix transcript search: server `{query,hits,count,scan}`, client reads `entries`; scope/direction params ignored; empty q 400s though the client sends it deliberately | external-alpha.ts |
| CTR5-5 | S2 | Turn forensics: server sends `turn` as a message ARRAY, client maps it as one object - every field null/0 | external-alpha.ts |
| CTR5-6 | S2 | Live events: server answers a JSON snapshot, client parses it as an SSE stream - no event ever delivered | external-alpha.ts |
| CTR5-7 | S3 | Transcript index rows: server conversation_id/peer_id/state/messages vs client title/mode/status/participants/counts | external-alpha.ts |
| CTR5-8 | S3 | Turn trace: server `{trace,count,note}`, client reads `traces/scanned/has_more/after_seq` | external-alpha.ts |
| CTR5-9 | S3 | Peer detail and PATCH returns: server has no `peer` wrapper; client reads `response.peer` - blank peer | peer-network.ts |
| CTR5-10 | S3 | A2A cards: `skill_filter` sent and documented, server reads no query params | protocols.ts + a2a.rs |
| CTR5-11 | S3 | Artifacts GET returns metadata JSON (never content), single-segment path only; client treats it as file content | files.ts + threads.rs |
| CTR5-12 | S3 | Sentinel escalations/reports ignore `limit`/`status`; client reads `total/returned/truncated` | sentinel.ts + autonomy.rs |
| CTR5-13 | S3 | Escalation resolve note is validated in the browser and then dropped (`let _ = body` on the server) | sentinel.ts + autonomy.rs |

## Boundary hunter round 3 (authorization, tenancy, ownership)

Instance state: `[auth] enabled = false`, single owner (`local-user`), so foreign-owner rows cannot be constructed over HTTP; rows below are source-reasoned for the auth-enabled case.

| ID | Sev | Title | Owner |
|---|---|---|---|
| BND3-1 | S2 | Only the exact `/api/bots/{id}` path is ownership-checked - list/create and every per-bot subroute (state, performance, groups, working, smoke, model-config, routines, chat, evolve, screen, handoff…) resolve through install-scope repositories, most taking no Principal; the guarded route also matches names, so `/api/bots/<name>` skips the guard (live: `/api/bots/copywriter` and `/api/bots/COPYWRITER` both 200) | architecture decision needed - ownership middleware targets + per-route principals |
| BND3-2 | S2 | Plugin routers (bot, projects, kanban, memory) are built once around one install-scope service and never read Principal, while sibling plugins (messages, workforce, fleet) scope per request | architecture decision needed |
| BND3-3 | S2 | `auth init` claims only `NONE`/`__legacy__` rows, but this instance owns everything as `local-user`; after enabling auth the new owner gets 403/empty lists while the docs promise it "becomes the owner of any resources that already exist". No migration command exists | architecture decision needed - migration or documented machine-credential ownership |
| BND3-4 | S3 | `GET /threads/{t}/runs/{r}/join` (JSON branch) returns run state/output with no Runs:Read check (the SSE branch checks); get_run and run messages never call require_permission | phoenix-api lib.rs join region |
| BND3-5 | S3 | `PUT /threads/{t}/artifacts/{path}` stores a body-supplied `run_id` verbatim with no parse/existence/owner/thread check (live probe: a run of another thread was accepted, 201) | threads.rs (queued behind its owner) |
| BND3-6 | S3 | `/api/sessions/**` is install-level: any tenant can list every session message (contents, working dirs) and unregister another tenant's peer | architecture decision needed |
| BND3-7 | S3 | War rooms take no Principal: shared by every account, and a contribution's author is a free string | architecture decision needed |
| BND3-8 | S3 | `POST /api/groups` accepts another tenant's project id and bot names without ownership validation | groups.rs (queued) |

Extensions: BND-3 (more 200s for unknown/malformed thread ids), BND-1 (still live on the running binary; fix present in the tree), KAN-7 (whole plugin surface unscoped), RT-7 (fix present in the tree, not in the running binary).

Non-findings verified: malformed ids on projects, groups, cards, memory, notifications, war-rooms, durable, threads and runs all return typed 400/404/405; notification repository is principal-scoped; goal-task subroutes validate both ids; thread/run pair routes validate the pair; `/v1` assistants scope by principal; group handlers scope by principal owner.

Probe residue: one artifact row `probe-bnd3.txt` (`tart_01a2873c-943b-76ff-977a-8a6a98b58ac5`) in thread `thr_01a2848a-...` was created by the BND3-5 probe; there is no delete-artifact route to remove it (itself part of LIF3-10).

## Primitives UX hunter round 5 (shared component layer)

| ID | Sev | Title | Owner |
|---|---|---|---|
| UX5-1 | S2 | Keyboard focus never enters portalled menus (focus stays on the trigger) - every row/field in model picker, attach menu, free catalog unreachable without a mouse despite role=dialog | frontend/src/lib/use-floating-menu.ts |
| UX5-2 | S2 | ConfirmDialog stays dismissible while the destructive action is in flight, the action keeps running, and reopening allows a second confirm | primitives/overlays/ConfirmDialog.tsx |
| UX5-3 | S3 | Dialog autofocus lands on the header Close (✕), so typing does nothing and Enter dismisses | lib/a11y.ts |
| UX5-4 | S3 | ErrorBox has no role=alert/aria-live - late failures are never announced | ui.tsx |
| UX5-5 | S3 | Notice defaults to `success`, so omitted-tone errors render green | ui.tsx |
| UX5-6 | S3 | PageTabs emits aria-controls to panel ids no consumer renders (dangling references) | PageTabs.tsx |
| UX5-7 | S3 | Field wraps hint and composite children in one label - hint becomes part of the name, composites mislabel | ui.tsx |
| UX5-8 | S3 | Button `loading` disables the focused control, dropping focus to body | primitives/Button.tsx |
| UX5-9 | S3 | NavTabs dropdown Escape drops focus to body | NavTabs.tsx |
| UX5-10 | S3 | role="menu" panels implement no menu keyboard model and contain non-menuitem rows | BotDropdownMenu.tsx + siblings |
| UX5-11 | S3 | Four tab strips disagree (disabled/count/focus/variant) and duplicate pill markup | primitives/Tabs.tsx |
| UX5-12 | S3 | Three page shells disagree on headings; ViewPage is unused | ui.tsx |
| UX5-13 | S3 | SkeletonList is silent to screen readers | ui.tsx |
| UX5-14 | S3 | Three status renderers disagree on the unknown state | primitives/StatusBadge.tsx |

## Contract hunter round 6 (settings/runtime/admin)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR6-1 | S2 | Ops readiness auth row lies: `ok = !auth.enabled || allow_registration` prints "enabled and registration is closed" while auth is disabled (and fails when auth is enabled+closed) | operations.rs + capabilities.rs |
| CTR6-2 | S2 | Update control reads flat fields from a ledger envelope (`body.*`) - only the word "checked" survives; Apply is never offered, versions never shown | frontend/src/lib/evolution.ts |
| CTR6-3 | S2 | Forge candidate actions send bodies the routes reject (missing `kind`, `score`, `verdict`; rollback reason in the query instead of body) | evolution.ts |
| CTR6-4 | S2 | Evolution ledger reads `events/data`, server sends `{entries, count}` - panel always empty | evolution.ts |
| CTR6-5 | S2 | Runtime config page can never create its first row: nothing seeds sections, reload has no hook (`applied:false`), client catalog lists sections the server rejects | runtime-config.ts + RuntimeConfigSection |
| CTR6-6 | S2 | Redaction destroys benign config: any key containing "token" (max_tokens, token_budget, tokenizer) is stored as `[REDACTED]` and the client's secret regex doesn't warn - a save persists the placeholder over the real number | admin_config.rs |
| CTR6-7 | S3 | Save discards the server's `applied:false` + note and keeps claiming "In sync" | runtime-config.ts |
| CTR6-8 | S3 | Reload shows a generic sentence instead of the server's own reason | runtime-config.ts |
| CTR6-9 | S3 | Provider keys routes answer 501 (no ProviderKeyRepository); client expects 200 key lists - every load/add/remove errors | runtime-config.ts |
| CTR6-10 | S3 | Commands palette drops `has_handler`/`executable`/`enabled`, so "0 runnable" always and the filter can never hide | frontend/src/lib/api.ts |
| CTR6-11 | S3 | Model catalog drops the server's `default_model` and per-row `default` | api.ts |
| CTR6-12 | S3 | `/api/ops/advice` ignores `current_workers` | operations.rs |
| CTR6-13 | S3 | UI locale/page-size "overrides" have no writer anywhere | runtime-config.ts |
| CTR6-14 | S3 | Preference write round-trip wraps scalars/arrays as `{value: T}` | preferences.ts |

## Contract hunter round 7 (voice, harness, subagents, skills, teams, company workspace)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR7-1 | S2 | Voice wake word: server replies an `engine` frame (status ready) and later `wake_transcript`/`wake_error`; client treats every `engine` frame as a terminal miss and has no wake cases - wake mode tears down the mic and never delivers | frontend/src/lib/voice.ts |
| CTR7-2 | S2 | Harness Lab run list/detail 501: the evolution router shadows the parity router that serves POST /runs, events, resume, cancel | phoenix-api-evolution harness.rs + parity harness.rs |
| CTR7-3 | S2 | `/api/subagents/plan` ignores prompt/config/budget and answers `{planned, spawned, roles}`; the client expects scenario/dispatch/admitted/considered/degradations - the preview renders nothing |
| CTR7-4 | S3 | Harness status/promotions/bundles/diff: server sends minimal envelopes, client reads a dozen other fields - every tile "not reported", empty ladder | frontend/src/lib/harness-lab.ts |
| CTR7-5 | S3 | Benchmark suites: client reads `d.suites`, server sends `{data:[...]}` - always "No eval suites" | frontend/src/lib/workforce.ts |
| CTR7-6 | S3 | Subagents catalog: rows carry objective/contract/state, client maps display_name/description/system_prompt/tools/... - all rows collapse into "source not reported" and selection keys can collide | frontend/src/lib/subagents.ts |
| CTR7-7 | S3 | Skills reload/install: client shows a fixed success sentence and hides the server counts (`discovered/registered`) and flags (`doc_indexed:false`) - partial failures look successful | frontend/src/lib/skills.ts |
| CTR7-8 | S3 | Skills rows never carry `version`, but the card promises and renders it | frontend/src/lib/skills.ts |
| CTR7-9 | S3 | `/api/teams/**` has no client at all - a second team projection unreachable from the app while `/api/swarms` covers the domain with other names | products/routes |
| CTR7-10 | S3 | `seedDemo` posts `/companies/seed`, which matches `/companies/{company}` with the wrong method - 405, never a seeded workspace (and no caller today) | frontend/src/lib/workspace-api.ts |
| HAR-1 | S2 | Starting a harness run from the Harness Lab UI still 400s: `create_run` requires `bundle_id` while the client payload sends task/outcome (found adjacent to CTR7-2) | parity harness.rs + harness-lab.ts |

## UI/UX hunter round 6 (companies/APEX, team ops, network, external, war room, chat inspector)

| ID | Sev | Title | Owner |
|---|---|---|---|
| UX6-1 | S2 | "Copy address only" never copies - it mints a new invite and swaps the display; the clipboard may still hold the full invite with the pairing code | PeerConnectPanel.tsx |
| UX6-2 | S2 | Switching projects keeps the previous project's conversations (Overview, Conversations tab, badge) until the new read resolves; no generation guard | ProjectDetailPanel.tsx |
| UX6-3 | S2 | Company "Terminate" fires on one click with no confirmation and an unhandled rejection on refusal; Promote the same | CompanySection.tsx |
| UX6-4 | S3 | Company announcements share one draft across every room | CompanyMessagesPanel.tsx |
| UX6-5 | S3 | Team Ops inbox: failed/loading roster renders "(0)" and "Nobody registered yet"; failed inbox "No messages" | TeamOpsSection.tsx |
| UX6-6 | S3 | Peer sessions: a failed thread read renders "No messages yet" and the page Retry re-reads the network | PeerNetworkSection.tsx |
| UX6-7 | S3 | Team Ops group chat stuck on error after one failure (null treated as loaded, no Retry) | TeamOpsSection.tsx |
| UX6-8 | S3 | APEX "Profile to enable" is editable while ON but writes nothing, and the note then claims it is in use | ApexSection.tsx |
| UX6-9 | S3 | APEX header verbs share one busy flag - each claims the other's work | ApexSection.tsx |
| UX6-10 | S3 | War Room hierarchy: failed read shows the error box AND "No hierarchy published" | WarRoomSection.tsx |
| UX6-11 | S3 | Project inspector Conversations badge renders 0 while loading or failed | ProjectDetailPanel.tsx |
| UX6-12 | S3 | Project inspector task counters read fields `/state` never sends (extends PRJ-10) | ProjectDetailPanel.tsx |
| UX6-13 | S3 | After linking a project the list and picker don't update until manual Refresh | CompanySection.tsx |
| UX6-14 | S3 | Clearing the daily spend ceiling sends no budget field - old ceiling stays while the form shows blank | CompanySettingsPanel.tsx |
| UX6-15 | S3 | Board: while one card move saves, other cards' arrows look enabled but are dropped | TeamOpsSection.tsx |
| UX6-16 | S3 | External search keeps the previous query's hits while running and on failure; no generation guard | ExternalAlphaSection.tsx |
| UX6-17 | S3 | War Room preview tab errors render a page ErrorBox whose Retry re-reads instead of retrying the action | WarRoomSection.tsx |
| UX6-18 | S3 | APEX mode read failure Retry does a full page reload, discarding every draft | ApexSection.tsx |
| UX6-19 | S3 | Channels: one failed read blanks all four tabs through one Promise.all (extends UX4-2) | ChannelsSection.tsx |
| UX6-20 | S3 | "Close room" uses a native blocking confirm while the app standard is ConfirmDialog | WarRoomRunsSection.tsx |

## Lifecycle hunter round 4 (goals, batches, scheduled, workflow runs/triggers, war rooms, threads, durable)

| ID | Sev | Title | Owner |
|---|---|---|---|
| LIF4-1 | S2 | Goal integrity marks a criterion met on a case-insensitive substring of any task result (quoting passes, a real differently-phrased result never does); an empty goal reports complete; a failed task with no result blocks forever; contracts have no delete route | goal_contract_repository.rs |
| LIF4-2 | S3 | Cancelling a finished batch relabels an all-succeeded batch "cancelled" and blocks resume; the cancel persists before the run check | subagent_batches.rs |
| LIF4-3 | S3 | Retrying a failed item clears `cancel_requested`/`paused` - an operator-cancelled batch resurrects and dispatches children | subagent_batches.rs |
| LIF4-4 | S3 | GET /{batch}, /items, /results.jsonl spawn a batch worker for non-terminal batches - a read starts execution | subagent_batches.rs |
| LIF4-5 | S3 | Governance PATCH "cancelled" is stored as failed+error, increments the failed counter and completes the batch on the last open task | governance/batches.rs + batch_repository.rs |
| LIF4-6 | S3 | Deliveries/incidents list the newest 500 ledger rows across ALL jobs, filter in memory, and present the shown subset as the complete count | scheduled.rs |
| LIF4-7 | S3 | Scheduled DELETE leaves run/delivery/incident rows; claim/mark never validate the job; create accepts a caller id so a recreated job inherits old history | scheduled.rs + scheduled_repository.rs |
| LIF4-8 | S3 | The agent tool pauses/resumes any job with no terminal guard and resume leaves next_run_at in the past - a completed job fires again | phoenix-tools + phoenix-scheduler |
| LIF4-9 | S3 | Workflow compensate has no terminal check and performs no compensation - it appends a "run.compensated" event claiming N nodes and answers compensated:N | workflows.rs |
| LIF4-10 | S3 | Workflow trigger kind/pattern stored but never evaluated: a re-armed cron trigger fires on the next poll regardless of its expression | workflows.rs + workflow_repository.rs |
| LIF4-11 | S3 | War-room contribution maps every repository error to 400 (unknown room 400 while GET is 404; storage failure also 400) | war_rooms.rs |
| LIF4-12 | S3 | War-room transcript gap_free computed on already-sorted rows - always true; `?room=` echoed but unused | war_rooms.rs |
| LIF4-13 | S3 | Thread branches are write-only: created rows with no list/delete route, parent_id unvalidated | threads.rs + facade |
| LIF4-14 | S3 | Deleting a goal task leaves dependency edges, route/event rows and run links; a running task can be deleted | lib.rs + core.rs |
| LIF4-15 | S3 | Durable reset discards every settle_submission error then overwrites the inbox doc - failed submissions stay Pending forever | phoenix-durable-core conversation.rs |

## Truth hunter round 4 (harness actions, swarm board, skills review, memory)

| ID | Sev | Title | Owner |
|---|---|---|---|
| TRU4-1 | S2 | Harness promotion: Approve posts a BUNDLE id to `/harness/candidates/{id}/approve` (404; no route creates candidates) and the handler promotes the bundle and rewrites the pointer while the UI says "recorded, not applied" | harness-lab.ts + harness.rs |
| TRU4-2 | S2 | Swarm blackboard composer always refused: client sends `{topic, sender, kind, content, task_id}`, route requires `{from, message}` and denies unknown fields; UI shows a success notice | teamops.ts + workforce.rs |
| TRU4-3 | S2 | Skills Approve/Reject POST an empty body to `Json<Value>` handlers - 400 before the handler runs | frontend/src/lib/skills.ts |
| TRU4-4 | S2 | Swarm blackboard rows: client reads sender/sequence/message_id/trust/task_id; server sends from_bot/to_bot/content/... - blank sender, "#undefined", undefined React keys | teamops.ts + TeamOpsSection |
| TRU4-5 | S3 | Swarm structure says "no leader election reported" though `/api/swarms/{id}/leader` answers 200 and no client calls it | swarm-structure-view.ts |
| TRU4-6 | S3 | Harness action receipts read nested `run.*`/wrapper keys the routes never send - Activate/Rollback/Reject/Resume/Cancel all "not reported" | harness-lab.ts |
| TRU4-7 | S3 | Harness budgets drops every key the route sends (`{configured, reason, runs, detail}`) - all "not reported" | harness-lab.ts |
| TRU4-8 | S3 | Memory substrate detail: failed trace/association/corroboration reads swallowed to 0/1 and printed as measured | memory.rs + memory.ts |
| TRU4-9 | S3 | Lifecycle pass toast omits the `proactive_candidates {dispatched, failed, failures}` block - failures read as clean | memory.ts + MemorySection |
| TRU4-10 | S3 | War-room round badges show the ROOM's state for every round (closed room stamps all rounds succeeded; open room stamps old rounds running) | war-room.ts |
| TRU4-11 | S3 | Delegate board silently slices batches to 3 with no count or "more" note | ThreadBatchRunBoard.tsx |
| TRU4-12 | S3 | Background jobs: blank kind line (server has no kind; title is in metadata) and failed/timed-out jobs render the same gray as queued | teamops.ts + TeamOpsSection |

## Unsafe and suppression audit (2026-12-18)

Counts match the AGENTS.md ratchet: 75 unsafe occurrences (74 genuine FFI boundaries, all with SAFETY comments, 0 replaceable, 1 suspicious), 96 suppression attributes (87 allow + 9 cfg_attr allow, 0 expect), no compiler bypasses in config/build/CI. Workspace lints are inherited by 1 of 169 crates.

| ID | Sev | Title | Owner |
|---|---|---|---|
| UNSAFE-1 | S3 | `env::remove_var` wrapped in an unnecessary unsafe block (safe in edition 2021) whose "before any other thread exists" contract is unenforced and false for its only caller (libtest child, multi-threaded) | crates/platform/security/phoenix-security/src/process_hardening/mod.rs:118 |
| SUPP-1 | S2 | Crate-wide blanket allow in phoenix-api-kernel (dead_code, unused_*, unreachable_patterns, deprecated...) | crates/hosts/phoenix-api-kernel/src/lib.rs:15 |
| SUPP-2 | S2 | Crate-wide blanket allow in phoenix-agent | crates/plugins/agents/phoenix-agent/src/lib.rs:2 |
| SUPP-3 | S2 | Crate-wide blanket allow in phoenix-api-integrations | crates/hosts/phoenix-api-integrations/src/lib.rs:3 |
| SUPP-4 | S2 | Crate-wide blanket allow in phoenix-models | crates/plugins/models/phoenix-models/src/lib.rs:2 |
| SUPP-5 | S3 | Crate-wide blanket allow in phoenix-superagent | crates/plugins/proactive/phoenix-superagent/src/lib.rs:1 |
| SUPP-6 | S3 | Unused imports kept alive by file-level allows (6 files in phoenix-ai-providers) | phoenix-ai-providers |
| SUPP-7 | S3 | 15 file-level dead_code allows | phoenix-ai-providers |
| SUPP-8 | S3 | 9 cfg_attr(not(unix), allow(dead_code)) sites | phoenix-tui-palette/src/palette/osc11.rs |
| SUPP-9 | S2 | Deprecated `get_group_by_name` allow hides the migration off the legacy lookup | crates/hosts/phoenix-api/src/lib.rs:1699 |
| SUPP-10 | S3 | Deprecated admin trait allowed in tests | phoenix-storage-memory-graph tests |
| SUPP-11 | S3 | 30 `clippy::too_many_lines` allows (thresholds belong in clippy.toml) | phoenix-ai-providers |
| SUPP-12 | S3 | `clippy::too_many_arguments` allows | phoenix-ai-providers, phoenix-superagent |
| SUPP-13 | S2 | 21 cast-family allows on lengths/millis/token budgets | phoenix-ai-providers |
| SUPP-14..18 | S3 | float_cmp, needless_pass_by_value, large_enum_variant, struct_excessive_bools, too_many_arguments | phoenix-ai-providers, phoenix-superagent |

## Backend error-handling hunter (round 1)

| ID | Sev | Title | Owner |
|---|---|---|---|
| ERR-1 | S2 | Bot control verbs (`escalate`, `screen/takeover`, `screen/handback`, `GET screen`) discard pause/resume/kv results and report success - the operator is told a runaway bot was stopped while it keeps running | company_workforce.rs |
| ERR-2 | S2 | Memory writes drop embedder failures with `.ok()` - the record stores no vector and can never be returned by semantic recall, invisibly | phoenix-memory-service |
| ERR-3 | S2 | Project lock-request grant discards the held-lock row write (`let _ = put_project_row`) - two agents can both be told they hold the same lock; a storage failure reads as "request not found" | projects.rs |
| ERR-4 | S2 | Kanban recurring-card create turns a failed read into an empty list and writes it back - one transient failure deletes every recurring definition except the new one (extends LIF-10) | phoenix-kanban lib.rs |
| ERR-5 | S2 | Recipe runs discard step/run-state persistence - a run stays "running" forever and resume re-executes succeeded steps with real side effects | phoenix-agent recipes.rs |
| ERR-6 | S3 | 54 project handlers collapse a storage error into "project not found" | projects.rs |
| ERR-7 | S3 | 22 bot handlers collapse a storage error into "bot not found" | company_workforce.rs |
| ERR-8 | S3 | 129 `let _ = journal(...)` sites: the mutation answers 201/200 while its audit event was never written | crates/hosts |
| ERR-9 | S3 | Evolve guidance presents failed usage/inbox reads as measured evidence ("no runs recorded yet") | company_workforce.rs |
| ERR-10 | S3 | Room clone discards the member read and each member add, then announces 201 | groups.rs |
| ERR-11 | S3 | Skill graph read failure renders as an empty graph (200) | skills.rs |
| ERR-12 | S3 | Session peer registration swallows the thread-name write and reports full success | sessions.rs |
| ERR-13 | S3 | Auth role update reports "user not found" on a storage failure | auth.rs |
| ERR-14 | S3 | `Mutex::lock().unwrap()/expect(...)` in request handlers: one panic poisons the surface until restart | apex.rs, operator.rs, delegation.rs |
| ERR-15 | S3 | Memory backup import counts reconcile/link failures as "skipped" and treats failed existence checks as absent - a clean-looking import that lost rows | memory-support backup.rs |

## Backend performance hunter (round 1)

| ID | Sev | Title | Owner |
|---|---|---|---|
| PERF-1 | S2 | Room lookup has no get-by-id: every room request addressed by room_id falls through to a full owner listing capped at 10k rows (6-10 room reads per 10s poll cycle) | room_lookup.rs + group_graph_repository |
| PERF-2 | S2 | `GET /api/groups` reads limit*4 rows then runs one list_group_members query per room (N+1) every 10s | groups.rs |
| PERF-3 | S2 | `GET /api/bots/events` loads the whole fleet then queries each bot's events one at a time, every 10s from two pollers | company_workforce.rs |
| PERF-4 | S2 | `/api/console/stats` loads 4,000 full rows + usage aggregate to return `.len()` counts (measured 235 ms for a 160-byte answer), every 10s | operations.rs |
| PERF-5 | S2 | `/messages/page` reads 5000 full messages then skip/take in memory for a 50-message page; >5000 unreachable | threads.rs |
| PERF-6 | S2 | War-room analytics: up to 500 rooms x 10k contribution rows per page load | war_rooms.rs |
| PERF-7 | S2 | Thread content search walks every thread, 500 messages each, lowercasing in memory with no bound | threads.rs |
| PERF-8 | S2 | `/api/swarms` projects each swarm with 3-4 queries per row (8 concurrent), polled every 3s while active | workforce.rs |
| PERF-9 | S3 | Bot projects read: 10k-row project list then a crew scan per project (25 queries today, 20k at cap) | company_workforce.rs |
| PERF-10 | S3 | `/api/skills` re-walks skill directories synchronously (std::fs in async) and runs 4 list reads every 10s | skills.rs + phoenix-skills |
| PERF-11 | S3 | Project war-room: 4 project reads + 3 unbounded table scans, only counts and 20 events used | projects.rs + project_repository |
| PERF-12 | S3 | Announce BFS re-lists all owner groups on every popped node (O(V x G)) | companies.rs |
| PERF-13 | S3 | Tool receipts: one unbounded tool_invocation query per distinct run per page | phoenix-api-kernel + core.rs |
| PERF-14 | S3 | `/runs/page` reads 5000 runs then skip/take; total silently capped | threads.rs |
| PERF-15 | S3 | ast-grep search blocks a tokio worker with synchronous fs walks and read_to_string | experts.rs |

## Backend data-layer hunter (round 1)

| ID | Sev | Title | Owner |
|---|---|---|---|
| DATA-1 | S2 | plan_revision supersede+apply are two unguarded queries: interleaved applies leave TWO applied revisions for one goal (DAG rebuilt from both) or ZERO after a failed second query | plan_evolution.rs + schema |
| DATA-2 | S2 | plan_revision state updates have no owner predicate and no terminal guard: reject after apply silently removes it from replay; another owner's id is updatable | plan_evolution.rs |
| DATA-3 | S2 | Project domain rows (crew/presence/lock/decision/handoff) are read-modify-write upserts with no version: concurrent patches lose one silently | project_repository.rs |
| DATA-4 | S3 | plan revision_no allocation is read-then-insert with no unique index - concurrent proposals duplicate revision numbers | plan_evolution.rs + schema |
| DATA-5 | S3 | Artifact lineage looks up run/thread by record_id alone (owner-leading index unusable): two full scans per file write; a foreign run id makes the lineage row owned by another owner | artifacts.rs |
| DATA-6 | S3 | File-write intent does the same unscoped lookups per write-lock acquisition | file_intents.rs |
| DATA-7 | S3 | Reaction/read lookups constrain (domain,key1) but the only index is (domain,group_id,key1) - full document-table scan per lookup | group_graph_repository.rs |
| DATA-8 | S3 | Worktree and worktree_change lists have no usable index - full scans per list | worktree.rs + schema |
| DATA-9 | S3 | Approval lookup scans while approvals accumulate | core.rs |
| DATA-10 | S3 | Goal-event sequence query omits owner_id, so its unique index cannot serve it - full scan of an append-only table | proactive_repository.rs |
| DATA-11 | S3 | Company listing orders by `created_at`, a field the SCHEMAFULL table never defines - arbitrary unstable order | company_os.rs |
| DATA-12 | S3 | Active memory prune scans one (scope,type) partition with no owner/state/created_at index | memory.rs |
| DATA-13 | S3 | A `THROW` inside a SurrealDB transaction surfaces as a generic `Storage("...failed transaction...")`, so the `FILE_WRITE_INTENT_CONFLICT` -> `PermissionDenied` mapping never triggers in practice; three `audit_repository` DB tests also fail on the isolated store's `audit_event` schema (no `detail`) | file_intents.rs storage error mapping + audit schema |

## Logging-coverage hunter (silent failures)

| ID | Sev | Title | Owner |
|---|---|---|---|
| LOG-1 | S2 | Durable task terminal/sleep/wait/abort writes discarded (`let _ = commit_task_update`) - task stays Running, re-driven after restart, side effects twice | durable harness.rs |
| LOG-2 | S2 | Forgetter treats a failed reinforcement read as 0 recalls - a recently used memory is permanently forgotten, silently | memory-service forgetter.rs |
| LOG-3 | S2 | Swarm goal-state write discarded - swarm says completed/failed while its goal stays active forever | company_workforce.rs |
| LOG-4 | S2 | Synthesis task dependencies write discarded - synthesis can run before its inputs | company_workforce.rs |
| LOG-5 | S2 | Skill proposal evaluation write discarded - 200 with a verdict but the proposal stays un-evaluated; promote then 409s | skills.rs |
| LOG-6 | S2 | Bot model-config delete discarded - `cleared:true` while the old config keeps steering the bot | company_workforce.rs |
| LOG-7 | S2 | Company import discards employment writes - "imported" while employments are missing from the roster | phoenix-company-workspace lib.rs |
| LOG-8 | S2 | Mention dispatch collapses admission failure/timeout/provider error into a fabricated "Acknowledged" reply, nothing logged | serve.rs |
| LOG-9 | S2 | Cross-plugin notification: message save discarded, then logs "dispatched" unconditionally | serve.rs |
| LOG-10 | S2 | Restart recovery discards lease-recovery errors and reports `requeued: 0` as if nothing was stuck | workforce_restart_recovery.rs |
| LOG-11 | S2 | Routine outbound notice enqueue/flush discarded - response says delivered, the external message is lost | company_workforce.rs |
| LOG-12 | S2 | MCP transport reader breaks on error with no log, pending calls left to time out | phoenix-mcp lib.rs |
| LOG-13 | S2 | Correlation middleware never logs 5xx (or reasoned 4xx) - a handler without its own log is invisible | phoenix-api lib.rs |
| LOG-14 | S3 | Durable flush_progress discards write errors - streamed partial output lost | durable harness.rs |
| LOG-15 | S3 | Forgetter discards the refresh touch - the record keeps a stale access time and can be forgotten early | memory-service forgetter.rs |
| LOG-16 | S3 | Scheduler occurrence outcome discarded - job stays in-flight, later "interrupted" | serve.rs |
| LOG-17 | S3 | Logout token revocation discarded - cookie cleared while the token may remain valid | auth.rs |
| LOG-18 | S3 | Automation PATCH reports a storage failure as 404 | automations.rs |
| LOG-19 | S3 | Agent acknowledgement reply not stored, 201 still returned | threads.rs |
| LOG-20 | S3 | Durable close discards ownership release - another process can be locked out with no explanation | durable harness.rs |

## Memory matrix hunter (every store)

| ID | Sev | Title | Owner |
|---|---|---|---|
| MEMM-1 | S2 | Per-bot memory scope applies only the `bot` variant - `project:<id>` and `shared:<name>` fall back to `workspace`, so those bots share memory | phoenix-agent lib.rs + memory scope |
| MEMM-2 | S2 | `/api/memory/records?scope=` filters the `workspace` column, not `scope`; record counts disagree (74 active rows vs status 33) | cognitive memory.rs + substrate |
| MEMM-3 | S2 | Substrate record browse: 50-row page, no cursor, superseded rows included, `count` is the page size, newest record absent | cognitive memory.rs + MemorySection |
| MEMM-4 | S2 | Backup/import drops per-item scope/state/subject/predicate/superseded and collapses tiers into the record store; export silently truncated (500 episodic, 100 local) with no totals | cognitive memory.rs + memory-service |
| MEMM-5 | S3 | Memory plugin `/v1` defaults to scope "default" while the runtime stores under "workspace" - no-scope remember is invisible to no-scope recall | memory-support router |
| MEMM-6 | S3 | `memory_health` returns `missing_from_index: 0, orphaned_index: 0` as literals - the FTS repair path can never fire | storage memory-records + health |
| MEMM-7 | S3 | Procedural DELETE hardcodes "workspace" while create/list accept any scope | cognitive memory.rs |
| MEMM-8 | S3 | Expired working rows still listed as live until a manual reconcile | cognitive memory.rs + storage |
| MEMM-9 | S3 | Prospective list returns resolved intentions as if live | cognitive memory.rs + storage |
| MEMM-10 | S3 | Letta `put_block` treats a failed read as absent - version resets to 1 | letta.rs |
| MEMM-11 | S3 | Graph summary route answers literal zeros with no service access (and the router is never mounted) | memory-cognition-engine |

## Subagent/swarm hunter (round 1)

| ID | Sev | Title | Owner |
|---|---|---|---|
| SWM-1 | S2 | Managed-subagent upsert keyed by name unconditionally replaces the row: new id, cancelled/completed resurrected to active, checkpoint/result wiped, old created_at kept while 201 reports a new one | company_workforce.rs + managed_subagent_repository |
| SWM-2 | S2 | `PUT /api/delegation/backend` has no Principal and no permission check; mutates one process-global switch shared by every run; the rebuild flag ignores the filtered-out blank session | delegation.rs (api + agent) |
| SWM-3 | S3 | `{subagent_id}` control routes resolve ids inconsistently: `/control/{id}` 200 but `/{id}/result` 404 for the same id the server returns | company_workforce.rs |
| SWM-4 | S3 | `set_result` has no production caller and `/result` is GET-only - a managed subagent's result can never become non-empty | managed_subagent_repository |
| SWM-5 | S3 | `update_subagent` persists role/bot_name before validating state - a 422 still leaves the role written | company_workforce.rs |
| SWM-6 | S3 | Swarm `/leader` is "first active member" with no liveness join; bot delete leaves swarm_member/task_swarm/assigned_bot behind, so a deleted leader is still named and its tasks stay blocked | company_workforce.rs + swarm repo + bot_repository |
| SWM-7 | S3 | `/api/swarms` advertises member_limit 4096 while the repository enforces 32 | workforce.rs + swarm_repository |
| SWM-8 | S3 | Supervisor cancel of pending tasks always fails (Cancelled refused by the worker-owned transition) - tasks stranded after budget exhaustion | company_workforce.rs + core.rs |
| SWM-9 | S3 | Speculative requeue uses an illegal Running->Pending transition; the error is swallowed and the response claims the feature | company_workforce.rs + state.rs |
| SWM-10 | S3 | Finished-checkpoint passes swarm.id as task_id where a task_swarm edge is required - never records, error discarded | company_workforce.rs + swarm_repository |
| SWM-11 | S3 | Aggregation excludes `blocked` though it is terminal with no outgoing transitions - the swarm never settles | company_workforce.rs + state.rs |
| SWM-12 | S3 | Supervisor loop lists 32 running swarms with no pagination and reports swept = len as complete | company_workforce.rs |
| SWM-13 | S3 | Batch admission RateLimited (gateway capacity) is recorded as a permanent item failure instead of requeued with backoff | subagent_batches.rs + admission.rs |
| SWM-14 | S3 | Delegation batch output returns success when every child failed; the panics count is dropped from the rendered output | phoenix-agent lib.rs |
| SWM-15 | S3 | Batch summary omits `cancelling`, so counts no longer sum to total for a cancelling batch | subagent_batches.rs |

## Scheduler matrix hunter (round 1)

| ID | Sev | Title | Owner |
|---|---|---|---|
| SCHM-1 | S2 | `catch_up_missed=true` (crate default) filters a late occurrence before claiming - next_run_at never advances, the job stays overdue forever; with false it claims at any age | phoenix-scheduler lib.rs + dispatch_policy |
| SCHM-2 | S2 | Cron weekday grammars disagree: preview rejects `0 4 * * 0` (canonical 1=Sun) while create/execute accept it as Sunday (legacy 0=Sun); automations uses a third grammar | scheduled.rs + schedule.rs |
| SCHM-3 | S2 | Four enabled cron jobs have `next_run_at:null` (last failed under an estop that is now cleared) - `due_cron_jobs` requires a next_run_at, so they can never fire and nothing re-arms them | cron_repository + scheduler |
| SCHM-4 | S2 | Pausing through the SPA relay disables the automation and removes it from the default list; Resume is only offered for a "paused" status that can never appear - a paused job is unreachable from the UI | frontend/src/lib/phoenix/rules.ts + scheduled.ts + automations.rs |
| SCHM-5 | S2 | Automations by-id routes take no Principal and are not owner-scoped; list returns every owner's rows for non-owning principals; discarded `Ok(false)` reports success | automations.rs + automation repo |
| SCHM-6 | S2 | The automation executor runs foreign-owner jobs under the local owner scope, and `apply_outcome`'s owner-scoped update returning false is discarded - next_run_at/backoff/auto-disable never persisted | serve.rs + automations/service |
| SCHM-7 | S2 | Manual `/run` executes inline in the request; the SPA aborts at 60s while the turn can take 1800s - the receipt stays claimed and the occurrence can execute twice |
| SCHM-8 | S3 | Thread scheduled tasks are armed rows nothing ever reads, changes or deletes | threads.rs + conversation repo |
| SCHM-9 | S3 | Webhook delivery is accepted and persisted but never sent | automations runtime |
| SCHM-10 | S3 | `finish` errors discarded; stale running occurrences only swept at worker start - a stuck run blocks manual triggers forever | serve.rs + scheduled_repository |
| SCHM-11 | S3 | Deliveries/incidents have no scheduler producer - only the operator endpoints write them, yet the UI calls them the exactly-once audit ledger | serve.rs + scheduled.rs |
| SCHM-12 | S3 | Blueprint launch bypasses schedule validation and fires immediately | scheduled.rs |
| SCHM-13 | S3 | Create silently ignores contradictory schedule components and assistant_id (PATCH refuses them) | scheduled.rs |
| SCHM-14 | S3 | A one-shot is marked completed before its run executes; a failed one-shot is unrecoverable | scheduled_repository |
| SCHM-15 | S3 | Automation run history rows carry output/error but the panel renders detail/run_id - failures show no text | scheduled.ts + ScheduledSection |

Integrator notes (not rows): four independent job stores exist (`scheduled_job`, `automation`, `cron_job`, `thread_scheduled_task`) and the SPA talks to two at once; timezone is honoured only by `cron_job`; no event-driven trigger exists; webhook (the only notification mode) is unimplemented; dispatch is at-most-once.

## Realtime matrix hunter (all streams)

| ID | Sev | Title | Owner |
|---|---|---|---|
| RTM-1 | S2 | Proactive ticket LIVE SELECT covers the whole table and filters only `workspace` - a subscriber receives other owners'/projects' ticket events including title and attention prompt | phoenix-superagent realtime.rs |
| RTM-2 | S2 | `Idempotency-Key` is sent by the client but read by no Rust code - a transport retry is admitted as a second run (second user turn + answer) | phoenix-api lib.rs admission |
| RTM-3 | S2 | Durable watch subscribes AFTER the snapshot read - a commit in between is broadcast to no receiver and the client cannot notice | durable harness.rs + routes.rs |
| RTM-4 | S2 | Run event seq is read-then-create; a row committing later with a lower seq is never delivered after the cursor advances (chat journal works around it with a lag window + dedupe, this stream does not) | core.rs + runs_surface.rs |
| RTM-5 | S2 | Room stream offline fallback: the composer says "Polling", but nothing polls the open transcript (the 10s refresh covers the list/tree/DMs only and is off by default) | useMessagesWorkspace.ts + MessageComposer |
| RTM-6 | S3 | Board card-deletion event carries no board id - dropped by both the live stream and the event log | kanban_service.rs |
| RTM-7 | S3 | Swarm event stream reads newest-500 then skips everything below the cursor; no resync frame | swarm_repository + company_workforce |
| RTM-8 | S3 | Chat journal drops an event after five failed appends with no gap/error frame - truncated answer renders as complete | lib.rs |
| RTM-9 | S3 | Durable events stream emits no `id:` and ignores Last-Event-ID - reconnect loses the gap silently | durable routes.rs |
| RTM-10 | S3 | Durable watch live frames are Rust Debug strings while the snapshot is JSON | durable watch.rs |
| RTM-11 | S3 | Notifications bell has no live channel (20s poll only); read state does not propagate across tabs | NotificationsBell.tsx |
| RTM-12 | S3 | Messages mark-read fires on every SSE arrival even when the tab is hidden or scrolled up - unread counts claim seen | useMessagesWorkspace.ts |
| RTM-13 | S3 | Blackboard follow stream ends after 120 intervals with no terminal frame; EventSource reopens and re-sends a full snapshot that appending consumers would duplicate | memory.rs + memory.ts |
| RTM-14 | S3 | DM threads have no live channel and no poll by default - incoming DMs appear only on manual refresh | useMessagesWorkspace.ts |

## Skills workspace residuals (B2 lane)

| ID | Sev | Title | Owner |
|---|---|---|---|
| SKW-1 | S2 | Authored per-bot skills are managed and exposed per bot but NOT injected into the bot's turn: agent-turn discovery and the `skill` tool walk only `default_skill_dirs` and carry no bot identity | phoenix-agent lib.rs + phoenix-tools |
| SKW-2 | S3 | The global Forge workshop (`/api/skills/workshop/*`) has no bot identity - bot-mode proposals only reach a bot through its distill route | skills.rs |
| SKW-3 | S3 | `skill_manage` has no bot identity - bot-mode self-authoring still targets the shared library | phoenix-tools |
| SKW-4 | S3 | Reserving the top-level `bots` skills directory means a user skill literally named "bots" is no longer discoverable | phoenix-skills discovery |

## CLI-as-client hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| CLI-1 | S2 | `phoenix service status` exits 0 for a Running process whose API is unreachable or 503 - health is attached to the report but never used in the exit code (`health_is_healthy` defined, never called) | phoenix-cli service.rs |
| CLI-2 | S3 | capabilities thread-roundtrip probe discards the POST status/body; the route runs a full agent turn, not an append | capabilities.rs |
| CLI-3 | S3 | capabilities memory-roundtrip discards the DELETE result and reports "withdrew a record" even on 404/500 | capabilities.rs |
| CLI-4 | S3 | `get_json` drops the HTTP status/body: a failed /api/tools read makes every enabled tool family report FAIL instead of "catalogue unreadable" | capabilities.rs |
| CLI-5 | S3 | `config models status` treats a 401/403 host answer as "no running host" | config/models.rs |
| CLI-6 | S3 | reads sha256/last_good/last_rejection fields the first-answering health route never sends, then prints "last error: none" | config/models.rs |
| CLI-7 | S3 | a slow reload (socket read timeout) is misdiagnosed as "no reload route" and executed twice (`--wait-ms` default 2000) | config/models.rs |
| CLI-8 | S3 | reload sends `{dry_run:false}` which the route never reads (no body extractor) | config/models.rs |
| CLI-9 | S3 | host authority derived from endpoints.json while the server binds config.server.bind/port | config/models.rs |
| CLI-10 | S3 | `http://{bind}:{port}` printed verbatim - a wildcard bind yields an unconnectable/unparseable URL (models.rs already normalizes) | capabilities.rs, service.rs |
| CLI-11 | S3 | automation-fires probe treats only ok/error as terminal - a "skipped" run times out as "never fired" | capabilities.rs |
| CLI-12 | S3 | `Config::load().unwrap_or_default()` hides an unreadable phoenix.toml and reports a configured api_token as missing | capabilities.rs + config/mod.rs |

## TUI/desktop client hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| TUI-1 | S2 | Daemon client handles only 12 of 20 outbound frame types - the other 8 (attach/snapshot/replace/resync/detach) are silently discarded by `_ => None` | phoenix-tui-daemon-client |
| TUI-2 | S2 | `AttachData.replay` parsed but never read - a partial/unavailable replay is presented as complete history; `client` also unused | phoenix-agent-terminal-ui snapshot.rs |
| TUI-3 | S2 | Roster subscribe failure swallowed - dock renders 0 subagents and $0.00 with no error | session_ui panels/lifecycle |
| TUI-4 | S3 | Attach decoder requires `snapshot`, ignores top-level state/messages, expects a nonexistent `client` field - a contract-shaped answer is "unrecognizable" | snapshot.rs |
| TUI-5 | S3 | One malformed model row empties the whole picker silently | model_picker.rs |
| TUI-6 | S3 | A failed command read clears every `/skill:` autocomplete silently | commands.rs |
| TUI-7 | S3 | Heartbeat dock reads 0 on a first-frame failure | heartbeats.rs |
| TUI-8 | S3 | Settings submenus open on the first option, not the current one (theme applies the wrong entry); warnings can only ever be enabled | settings_menu |
| TUI-9 | S3 | Saved-session rows read `sessionFile`/`model.modelId` while the data carries `path`/`model.id` | agents_view_state.rs |
| TUI-10 | S3 | Desktop shell calls an up-but-unhealthy Phoenix gateway "not Phoenix" (503 from /api/ready is a Phoenix answer) | frontend/src-tauri gateway.rs |
| TUI-11 | S3 | Direct ticket checks: unparseable expiry becomes 0 ("expired"); worker instance id and purpose parsed but not checked against the claim | direct_transport.rs |
| TUI-12 | S3 | Hello schema negotiation ignored - schemaId/schemaRevision dropped, version clamped to 7 with no warning | daemon_client |
| TUI-13 | S3 | External-CLIs session filter mode is unreachable (no setter returns it) | session_picker |
| TUI-14 | S3 | The collapsed activity dock still prints a numeric subagent count (0) when the roster read failed - `ActivityDock` has no "unknown" state and `chrome.rs` is outside the TUI-3 lane's paths | phoenix-agent-terminal-ui chrome.rs |

## Contract hunter round 7b (plugin-native APIs)

| ID | Sev | Title | Owner |
|---|---|---|---|
| CTR7b-1 | S3 | `/health/overview` sends `stalled_workers` as bot-name strings; the client types them as rows and normalizes every string to null - the stalled names line never renders, and the "names not reported" notice never fires | frontend/src/lib/bot-working-status.ts |
| CTR7b-2 | S3 | `/api/skills/tiers` sends `{data:[...]}`; the client reads `d.tiers` (no code path sends it) - always `[]` | frontend/src/lib/workforce.ts |
| CTR7b-3 | S3 | phoenix.voice.core `/session` sends `{token, expires_in_secs:30}` (hardcoded) while the client requires `websocket_url` - latent, the host duplicate masks it today | crates/plugins/tools/phoenix-voice |

Coverage: harness/skills/subagents core register no HTTP surface; workforce.core, swarm.core and evolution.core have no client; company.workspace matched workspace-api.ts route by route.

## Secret-leakage hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| SEC-1 | S2 | Telegram bot token (in the URL path) reaches the 502 response body via `reqwest::Error` Display -> `ChannelError::Unreachable`; also the health reason | phoenix-channels telegram.rs |
| SEC-2 | S2 | DingTalk client_id and WeCom bot_secret in query strings leak the same way through relay.rs | phoenix-channels relay.rs |
| SEC-3 | S3 | Provider api_key echoed by an upstream error body/URL -> `PhoenixError::Provider` message -> persisted `run.error` and returned by run APIs | phoenix-models adapters.rs |
| SEC-4 | S3 | openai-completions error body copied verbatim and unbounded into `ProviderError::Http.message` | phoenix-ai-providers errors.rs |
| SEC-5 | S3 | External plugin stderr is logged verbatim at debug with no redaction | phoenix-plugins host.rs |
| SEC-6 | S3 | Custom web-search backend URL (may carry userinfo/query key) in a reqwest error shown in the transcript | phoenix-web web_search.rs |
| SEC-7 | S3 | `Config`/`StoreServiceConfig`/`DelegationConfig` derive Debug with plaintext password/api_key (latent) | phoenix-config |
| SEC-8 | S3 | TUI `ModelSelection` derives Debug with api_key; Create JSON carries the raw key (latent) | phoenix-agent-terminal-ui |
| SEC-9 | S3 | TOML parse error Display quotes the offending source line, printed to stderr (may contain a credential) | phoenix-cli |
| SEC-10 | S2 | The same URL-in-error leak remains in phoenix-channels `discord_slack.rs` and `adapters.rs` (webhook tokens in URL paths) - outside the SEC-1/2 lane's paths | phoenix-channels |

## Resource-limits hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| RES-1 | S2 | The process-wide durable Harness keeps the whole workspace in RAM: append-only `entries` and `doc_history` (each row a full doc payload), no eviction, even deleted conversations stay | phoenix-durable-core harness.rs |
| RES-2 | S2 | SessionHandoffManager retains one full snapshot (scratchpad, subagent ids, approvals, device info) per session id forever; no TTL, cap or removal after restore | phoenix-storage-continuity handoff.rs |
| RES-3 | S3 | MCP `pending` map entries are never removed on the 30s timeout branch or the early return - one dead entry per timed-out call forever | phoenix-mcp lib.rs |
| RES-4 | S3 | Admission claim sets are released only on the normal path - a dropped handler leaks the key and permanently suppresses a retry | groups.rs + messages reply.rs |
| RES-5 | S3 | Process-global APEX `taken_names`/`LOCKS` never prune; names are never released | apex.rs + orchestrator |
| RES-6 | S3 | SecretCache `in_flight` entries never removed | phoenix-security secret_source.rs |
| RES-7 | S3 | ApprovalStore grants are never cleared at thread/session end | phoenix-agent approvals.rs |
| RES-8 | S3 | `task_goal_budgets` map entries never removed | phoenix-agent lib.rs |
| RES-9 | S3 | Superagent watchdog history keeps a key per ticket forever | phoenix-superagent watchdog.rs |
| RES-10 | S3 | Evolution scheduler keeps every job record forever | phoenix-evolution scheduler.rs |
| RES-11 | S3 | CheckpointStore keeps the latest checkpoint per run forever, loaded from the whole table | phoenix-storage-persistence |
| RES-12 | S3 | IdempotencyLedger keeps every key (with response payload) forever, rebuilt from the whole table | phoenix-storage-persistence |
| RES-13 | S3 | Dream route spawns an unbounded full agent run per request, handle dropped, errors invisible | phoenix-api-cognitive letta.rs |
| RES-14 | S3 | ACP outbound queue is unbounded; inbound lines buffer whole before the size limit is checked | phoenix-acp transport.rs |
| RES-15 | S3 | TUI daemon reader forwards into unbounded channels with a render-speed consumer | phoenix-tui-daemon-client |

## Config-surface hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| CFG-1 | S2 | `[security] egress_*` allow/deny/private lists have NO reader - EgressPolicy is always Default, so a deny list blocks nothing and an allow list restricts nothing | phoenix-config + phoenix-security router + parity-rest surfaces |
| CFG-2 | S2 | `[memory.cognition]` subsystem switches (zettel, blackboard, working, handoff, dreaming…) have no reader; plugins mount unconditionally | phoenix-memory-cognition-engine |
| CFG-3 | S2 | `PHOENIX_DEFAULT_MODEL` / `PHOENIX_ENABLE_PLUGINS` / `PHOENIX_DISABLE_PLUGINS` are documented env overrides but only the runtime-config snapshot reads them - composition and model choice use boot values | phoenix-config runtime_config + composition |
| CFG-4 | S2 | Topology precedence is inverted vs the docs: PHOENIX_HOST/PORT override `server.bind/port` (the example says the TOML pins win) - a leftover env var silently changes the bind | phoenix-config apply_topology_env_overrides |
| CFG-5 | S2 | `[delegation] max_spawn_depth` is never read; the enforced limit is `orchestrator.max_delegation_depth` - the documented knob silently loses | phoenix-config + phoenix-agent |
| CFG-6 | S2 | `[delegation] child_timeout_seconds` is never read - no timeout wraps child runs (validation rejects small values, reinforcing the belief it is enforced) | phoenix-agent delegation |
| CFG-7 | S3 | `[ui]` table is not a Config field - silently ignored (or rejected in strict mode); page size/refresh/theme/locale in phoenix.toml do nothing | phoenix-config |
| CFG-8 | S3 | `[memory] conflict_detection` never read - the heuristic runs regardless | phoenix-config + memory consumers |
| CFG-9 | S3 | `[learning] curator_archive_after_days` / `curator_backup_keep` never read - compiled defaults always used | phoenix-cli curator |
| CFG-10 | S3 | `[service] vacuum_interval_seconds` validated but inert | phoenix-config + storage facade |
| CFG-11 | S3 | `[agent] max_steps`: struct default 60, but phoenix.toml.example ships an active `max_steps = 6` - copying the template cuts the budget 10x | phoenix.toml.example (operator config) |
| CFG-12 | S3 | `[delegation] oneshot_max_children` never read | phoenix-agent |
| CFG-13 | S3 | Whole sections ([phoenix_link], [graph], [brain], [commands], [observability], [python], [[model_catalog]]) are absent from the templates despite live readers | phoenix.toml.example |
| CFG-14 | S3 | `[observability] log_level/log_format/metrics_interval_sec` never feed tracing or metrics | phoenix-config + serve |
| CFG-15 | S3 | `[agent] verifier_enabled` never read | phoenix-agent |

## Test-quality hunter

| ID | Sev | Title | Owner |
|---|---|---|---|
| TQ-1 | S2 | 880 test functions repo-wide are dead source: whole test files have no `[[test]]` target (phoenix-api 46 files, terminal-ui 50, storage-surrealdb 33, +12 more) | per-crate Cargo.toml - needs an operator decision (register or delete) |
| TQ-2 | S2 | Three src files with `#[cfg(test)]` modules (catalog.rs, cli.rs, tool_progress.rs - 18 tests) are never declared as modules, so they never compile | phoenix-tools, phoenix-models, phoenix-agent |
| TQ-3 | S2 | The vitest suites (tests/render 6 files, tests/property 3 files) never run in CI: `verify` omits vitest and CI runs only `verify` | frontend/package.json |
| TQ-4 | S3 | 13 scripts test files run in neither CI nor the verification flow (including the unsafe/suppression ratchet's own tests) | CI + CONTRIBUTING |
| TQ-5 | S3 | `workspace_compiles` is `assert!(true)` - cannot fail | phoenix-swarm swarms/mod.rs |
| TQ-6 | S3 | A `#[ignore]` with no reason plus a silent env-guard return - a double skip | phoenix-utils-absolute-path |
| TQ-7 | S3 | Doctests marked `ignore` are never compiled | 3 crates |
| TQ-8 | S3 | A registered harness=false test target whose Windows body is `fn main() {}` - a green no-op | phoenix-security premain_hardening.rs |

## Concurrency hunter (races and idempotency)

| ID | Sev | Title | Owner |
|---|---|---|---|
| RACE-1 | S2 | InstanceLock race on a stale pid: two supervisors can both hold the lock, and A's Drop unlinks B's lock | phoenix-supervisor state.rs |
| RACE-2 | S2 | Two submits for one conversation both pass the active-generation check: interleaved entries, overwritten inbox item | durable conversation.rs + harness.rs |
| RACE-3 | S2 | The capability-ledger loop runs queued work with no claim and discards the settle result - a failed settle repeats the whole agent turn | serve.rs |
| RACE-4 | S2 | Company-document mutations are read-modify-upsert with no revision predicate: one hire/settings/approval change silently lost; hire_employee discards its save error | company_os.rs + facade |
| RACE-5 | S2 | Peer in-flight counter is a bare usize under a tokio Mutex with no RAII guard - a dropped future leaks it permanently and capacity is exhausted until restart | peer_network.rs |
| RACE-6 | S2 | Two company loop ticks load the same doc, both execute and both save: one tick's approvals/outcomes/no-progress counter vanish | companies.rs |
| RACE-7 | S2 | Revise-contract: the CAS retry re-applies a closure computed from the stale record - one revision lost with a duplicate revision number | completion.rs |
| RACE-8 | S3 | Scheduler settle and operator pause/resume write state with no predicate vs the transactional claim | phoenix-scheduler + scheduled_repository |
| RACE-9 | S3 | A failed terminal settle leaves a group bot turn "running" forever (worker lists only queued; no recovery) | serve.rs |
| RACE-10 | S3 | Outbox fetch has no claim/lease: overlapping ticks deliver twice or resend forever after a failed mark | phoenix-superagent delivery.rs |
| RACE-11 | S3 | Pin/delete whole-row replace reverts a concurrent ack | agent_message_repository + messages |
| RACE-12 | S3 | A terminal run transition that exhausts its retries is discarded - a resumed run re-executes a turn whose tools already ran | phoenix-agent lib.rs |
| RACE-13 | S3 | create_project answers 201 while crew writes are discarded (`let _ =`) | projects.rs |
| RACE-14 | S3 | Proactive tick loop and HTTP tick run `tick_full` concurrently - lost counters, exceeded daily budget, duplicate anomaly learn | phoenix-proactive plugin.rs/router.rs |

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
| TRU2-1, TRU2-2, TRU2-9 | gated | bot-core lane | 1 | already fixed at HEAD by 4b070f95; regression tests added (inbox 404-vs-500 mapping, honesty tests for performance/reputation/kill-switch/capability catalog) | lead gate: `cargo test -p phoenix-bot -j 1` exit 0, 60 passed / 0 failed; live re-verify pending the M6 rebuild+restart | 2026-12-18 |
| TRU2-6 | gated | bot-boundary lane | 2 | reopened by V1 and fixed: `requested_capabilities` = declaration, `capabilities` = measured grant (empty, `not_measured`) - no clone | lead gate: `cargo test -p phoenix-bot -j 1` exit 0, 61 passed / 0 failed | 2026-12-19 |
| V-18 | gated | sandbox-paths lane | 1 | (was reported as V-9) `..` components normalized before write-root/deny-read containment checks | lead gate: `cargo test -p phoenix-sandbox -j 1` exit 0, 51 passed / 0 failed | 2026-12-19 |
| V-10 | fixing | channels lanes | 1 | host half GATED by lead: `Option<Vec>` allowlists (omitted keeps, `[]` clears), bind resolves against the live manager config, response reports live state; `cargo test -p phoenix-api-parity-rest channels_ext::tests` exit 0, 6/6 + LIF2-8 integration 1 passed. Manager merge half still with B11. Legacy persisted `[]` bindings now read as "clear". | 2026-12-19 |
| V-17 | fixing | channels lanes | 1 | (was reported as V-8) plugin half with B11 (chat identity must be required for chat-only allowlists, fail closed). Host half BLOCKED until ChannelPrincipal carries a chat id - then a one-line fix at integrations/channels.rs:206-221. | 2026-12-19 |
| V-12 | gated | sandbox-paths lane | 1 | deny-network wins over a configured proxy in check, bwrap, seatbelt and env injection | same lead gate (51 passed) | 2026-12-19 |
| V-13 | gated | sandbox-paths lane | 1 | shell allowlist matches exact name + platform-native extension only; runtime consumer still cross-lane (phoenix-tools wrap, host-composition) | same lead gate (51 passed) | 2026-12-19 |
| V-14 | gated | bot-boundary lane | 1 | engaged kill switch with unreadable changed_at carries `engaged_at_error` + a warn line instead of silently dropping the date | lead gate: `cargo test -p phoenix-bot -j 1` exit 0, 61 passed / 0 failed | 2026-12-19 |
| V-15 | gated | bot-boundary lane | 1 | 404 only from a typed `Ok(None)`; a store failure naming "not found" keeps its status | same lead gate (61 passed) | 2026-12-19 |
| V-19 | gated | UI lane | 1 | stale assertion corrected: the view renders no tabpanel tabindex because every panel has focusable controls (WAI-ARIA rule documented); aria wiring stays asserted | lead gate: `node --test tests/unit/bot-detail-nine-tabs.test.mjs` exit 0, 23/23 | 2026-12-19 |
| V-20 | gated | UI lane | 1 | assertions pinned to the honest current contract: retry via `readToken` monotonic guard, `fetchBotChannelBindings(botId)`, error keeps its reason (never an empty list) | same lead gate (23/23) | 2026-12-19 |
| V-27 | gated | UI lane | 1 | delete/archive open the shared ConfirmDialog (dialog owns pending + inline refusal); a refused action rethrows so the dialog stays open with the server reason; stale `[data-menu-confirm]` pin updated | same lead gate (23/23) | 2026-12-19 |
| BOT-22 | gated | gallery lane | 1 | per-card "Project" button removed - it duplicated the card's own select action; Chat + Details remain and inner controls still own their clicks | lead gate: `node --test` 7 targeted suites exit 0, 54/54 | 2026-12-19 |
| V-25 | gated | delegation lane | 1 | checked arithmetic: child-count overflow refused (never admitted at max cap), unrepresentable budget sums -> UsageOverflow, indeterminate cost refused, empty bot id -> InvalidBotId at registration and lookup | lead gate: `cargo test -p phoenix-orchestrator delegation_policy -j 1` exit 0, 9 passed / 0 failed | 2026-12-19 |
| LOG-12 | gated | mcp-grants lane | 1 | MCP transport reader logs exactly one structured warn and drains pending calls on transport error/EOF | lead gate: `cargo test -p phoenix-mcp -j 1` exit 0, 21 passed / 0 failed | 2026-12-19 |
| DOC-2 | closed | docs lane | 1 | already correct at HEAD - CONFIGURATION.md:119 names `[database.surreal.tuning]`, no "not yet exposed" text | lead spot-check of the doc line + B17 source evidence (config.rs, phoenix-config) | 2026-12-19 |
| DOC-17 | closed | docs lane | 1 | already correct at HEAD - API_REFERENCE.md:97 states correlation -> catch-panic -> CORS, matching lib.rs layer order | lead spot-check of the doc line + B17 source evidence (phoenix-api lib.rs) | 2026-12-19 |

New rows are added by the queue writer only, one line per row or row group, never rewriting the inventory tables.

## Verifier round 3 residuals (independent verification, 2026-12-19)

V1 re-checked the bot-mode backend wave read-only: HOLD for skills workspace isolation, channel bind/unbind/route, sandbox registry/refusals, TRU2-1/2/9. The rows below are the counterexamples it found (never re-file these ids).

| ID | Sev | Title | Owner |
|---|---|---|---|
| V-17 | S2 | (reported as V-8 by verifier V1 - renumbered, V-8 was taken) `allowed_chats` is never enforced: with `allowed_users` empty and `allowed_chats` set, `is_allowed` returns true for every sender (the principal carries no chat id) - a chat-only allowlist admits everyone | phoenix-channels manager.rs:328-330 + phoenix-api channels.rs:206-221 |
| V-18 | S2 | (reported as V-9 by verifier V1 - renumbered, V-9 was taken) Sandbox write/deny-read checks are lexical `starts_with`: `/work/../etc/passwd` passes as under `/work` and `/public/../secret/key` evades `deny_read /secret` (no normalization) | phoenix-sandbox policy.rs:124-140 |
| V-10 | S2 | Re-registering a channel with an explicit empty allowlist keeps the old allowlist (merge is fail-open) while the API reports the channel answers nobody | phoenix-api-parity-rest channels_ext.rs:1358 + phoenix-channels manager.rs:210-225 |
| V-11 | S3 | An authored skill named `bots` is skipped by `library.list()` (reserved catalog name), so `create("bots")` errors NotFound after writing | phoenix-skills lib.rs:125 + library.rs:133 |
| V-12 | S3 | `network_access=false` is ignored whenever a proxy is configured | phoenix-sandbox policy.rs:206-212 |
| V-13 | S3 | Shell stem matching admits any extension (cargo admits cargo.cmd/.bat/.ps1) and `shell_allowlist` has no runtime consumer | phoenix-sandbox policy.rs:149-161 |
| V-14 | S3 | Engaged kill switch with an unparseable `changed_at` silently drops `engaged_at` | phoenix-bot storage/surrealdb.rs:888-901 |
| V-15 | S3 | Handler maps 500 to 404 when the store error text contains the substring "not found" | phoenix-bot api/handlers.rs:67-73 |
| V-16 | S3 | `id = $id OR name = $name LIMIT 1` is ambiguous when one bot's name equals another bot's id (same owner scope) | phoenix-storage-swarm-repos bot_repository.rs:424 |
| TRU2-6 | - | QUESTION: `requested_capabilities == capabilities` is still two clones of the declared list, and the regression test locks the clone in (effective/denied are honestly None) | phoenix-bot bot_service.rs:1923 |

Stale-test verdict (V1, manager.rs): `an_enabled_channel_with_an_empty_allowlist_answers_nobody` is stale as written because `register_as` merges an existing allowlist; a truly empty allowlist does answer nobody. The merge behavior itself is V-10.

## Queue state - subagents/swarms consolidation (lead, 2026-12-19)

States: open -> claimed -> fixing -> gated -> verifying -> closed (or blocked/escalated). Evidence commands and exit codes are in `PHOENIX_LIVE_TEST_RESULTS.md`; per-row detail is in `.superpowers/sdd/PHOENIX_SUBAGENTS_SWARM_ARCHITECTURE_PLAN/progress.md`. Never re-file these ids.

| ID | State | Evidence / residual |
|---|---|---|
| SWM-3 | closed | control routes resolve the server-returned canonical id (get_by_id first, name alias at the boundary); isolated supervisor pin green (9/9) |
| SWM-4 | closed | POST `/control/{id}/result` writes through `set_result_by_id`, GET reads it back parsed; same pin run |
| SWM-6 | closed | bot-delete cascade (lead gate 1 passed) and leader liveness join (archived/paused never leader) both pinned; residual: schema `REFERENCE ON DELETE UNSET` on `task.assigned_bot` can clear a foreign owner's assignment |
| SWM-7 | closed | one `MAX_SWARM_MEMBERS` = 32 advertised and enforced; pin green |
| SWM-8 | closed | budget exhaustion cancels through `request_task_cancellation`, reports `cancel_failed`; pin green |
| SWM-9 | closed | straggler releases its lease (`release_task_claim` -> retrying), refusals reported; pin green |
| SWM-10 | closed | finished checkpoint recorded against a real task id with `checkpoint_recorded` reported; pin green |
| SWM-11 | closed | `swarm_task_terminal` derives from `TaskState::is_terminal` (blocked settles); repo gate, unit pin and integration pin green |
| SWM-12 | closed | supervision sweep discloses `cap: 32` and `truncated`; pin green |
| SWM-13 | closed | capacity denial requeued as backpressure; lead gate 28/28 |
| SWM-14 | gated | all-failed batch is an error, panics counted; 4 batch-output pins green. One unrelated DB-backed test unrun without the isolated store |
| SWM-15 | closed | `a_cancelling_batch_summary_accounts_for_every_item` green in the batch lane suite (counts include cancelling) |
| SWM-1 | verifying | source-verified fix; runtime pin still missing; residual: two concurrent name upserts can both miss (TOCTOU) |
| SWM-2 | verifying | fixed at HEAD; route-level RBAC test still missing |
| SWM-5 | closed | `a_rejected_update_writes_nothing` green in the host lib suite (44/44) |
| ERR-1 | closed | already fixed at HEAD; failed control verb never reported as success (pin green) |
| ERR-7 | closed | one bot resolver: 404 only for Ok(None), storage errors 500 (pin green) |
| ERR-14 | verifying | fixed at HEAD `c2b9d900` with `a_poisoned_delegation_lock_is_recovered_instead_of_panicking`; not run this round |
| TRU-3 | gated | heartbeat-window liveness, `stalled` reported; residual: SubagentsSection "Running now (N)" header counts every row (file owned elsewhere) |
| TRU4-2 | gated | deny_unknown_fields + one window constant; backend pins green (44/44). No rendered-behavior harness |
| TRU4-4 | gated | client field mapping fixed; frontend pins green (49/49). No rendered-behavior harness |
| RT-10 | closed | Last-Event-ID header + query alias, named replay limit, labelled gap frame; server pins + client 3/3 |
| CTR7-3 | closed | plan refuses fields it cannot honor with a named 400, count validated 1-20; pin green |
| LIF4-2 | closed | plan reachability, cancel runs, then persist; 503 without a run repository; lead gate 28/28 |
| LIF4-3 | closed | `retrying_a_failed_item_keeps_operator_cancellation_and_pause` green |
| LIF4-4 | verifying | reads no longer spawn workers (fixed in tree); no dedicated runtime pin yet |
| LIF4-5 | closed | cancelled last task ends the batch as cancelled; residual: no `cancelled` counter (needs a migration) |
| LIF3-6 | closed | already fixed at HEAD (DELETE route removed; explicit POST cancel answers 404 for unknown); Rust + frontend regression pins |
| LIF3-14 | closed | verified fixed at HEAD (completion with open items refused and reopenable); regression pins green (6/6) |
| PERF-8 | claimed | `/api/swarms` N+1 in `workforce.rs` (the file is clean again; a fixer lane now owns it) |

Update 2026-12-19: ERR-14 -> closed (`delegation::tests::a_poisoned_delegation_lock_is_recovered_instead_of_panicking`, 1 passed / 0 failed, lead re-gate).

Update 2026-12-20: SWM-1 -> closed (`a_duplicate_subagent_create_is_a_conflict_not_a_resurrection` in swarm_supervisor_integration: duplicate create 409, cancelled row keeps id/state/checkpoint/result; 1 passed / 0 failed). Residual: the pin 500'd once on a cold test store and passed on an identical rerun - possible cold-start flake. SWM-2 -> gated: handler-body RBAC pins 5/5 green (lead re-gate); true route-level extractor wiring still unexecuted (no router harness in the crate).

## Verifier round 4 residuals (V2 over W1, 2026-12-19)

| ID | Sev | Title | Owner |
|---|---|---|---|
| V-19 | S2 | `bot-detail-nine-tabs.test.mjs:118` asserts a tabpanel `tabIndex={0}` the view never renders - the suite fails standalone | frontend/tests/unit |
| V-20 | S2 | `bot-detail-nine-tabs.test.mjs:290` asserts `setAttempt` in BotAccessTab; the implementation uses `readToken`/`readChannels` | frontend/tests/unit |
| V-21 | S2 | Host group routes still serve system ACK rows as transcript messages and count them as replies (groups.rs:878, also 484, 898) | phoenix-api-collaboration groups.rs |
| V-22 | S2 | Bot reply admission happens AFTER the model call (serve.rs:785), so a concurrent mention retry runs the bot twice; the host group route has no idempotency key (groups.rs:965) | serve.rs + groups.rs |
| V-23 | S2 | A paused room still enqueues ACKs and bot turns (groups.rs:1090, 1459) and the runner checks the bot, not the room; `RoomStatus::parse` maps unknown states to Active | groups.rs + serve.rs |
| V-24 | S2 | Retrying a failed item re-spawns workers for a terminal batch (subagent_batches.rs:1329; `batch_is_finished` includes failed at 1581) | subagent_batches.rs |
| V-25 | S3 | `admit` uses saturating arithmetic: `active_children + requested` can overflow past `max_children` (delegation_policy.rs:174); `cost_indeterminate` is ignored | phoenix-orchestrator |
| V-26 | S3 | The "last reply" read is oldest-first capped at 5000, so a stale reply can be reported as last (messages storage surrealdb.rs:618) | phoenix-messages |
| V-27 | S3 | Bot delete/archive are destructive but use an inline menu confirm, not ConfirmDialog (AgentHubHeader.tsx:273) | frontend bots |

## Hunter H2 residuals (bot plugin crates, 2026-12-19)

| ID | Sev | Title | Owner |
|---|---|---|---|
| H2-1 | S2 | `transition_bot` maps the target to the wrong verb: target Sleeping calls wake_bot, target Active calls resume_bot - an active bot asked to sleep answers 200 still active | phoenix-bot storage/surrealdb.rs:448-459 |
| H2-2 | S3 | Fleet health overview silently capped at 200 bots with no truncation flag (roster uses 1000) | phoenix-bot storage/surrealdb.rs:229 |
| H2-3 | S3 | Fleet model tools label the key `bot_id` but model stores are name-keyed; passing an id writes/clears a different row than the UI shows | phoenix-bot lib.rs:265-316 |
| H2-4 | S3 | Every mutating bot route answers 400 for any failure (store error / missing repo / not found alike) | phoenix-bot api/handlers.rs:109-246 |
| H2-5 | S2 | Telegram poll never advances its offset - the same updates are re-served every poll | phoenix-channels telegram.rs:304-305 |
| H2-6 | S2 | Telegram mention detection can never fire: refresh_identity never stores the username, mentioned_bot is always false | phoenix-channels telegram.rs:72-80,120-140 |
| H2-7 | S3 | Channel rate limit is decided then ignored: a Delayed decision still delivers immediately | phoenix-channels manager.rs:461-483 |
| H2-8 | S3 | `/adapters` returns an invented hardcoded adapter list regardless of registration | phoenix-channels routes.rs:36-41 |
| H2-9 | S2 | MemoryStore never persists MEMORY.md/USER.md (process-global map only) - entries lost on restart while path() names files | phoenix-learning store.rs:92-187 |
| H2-10 | S3 | Curator run state written to a map nothing reads: is_due() stays true forever | phoenix-learning curator.rs:225-240 |
| H2-11 | S3 | Ledger size bound never enforced: trim() writes to a map no reader consults; the ledger grows unbounded without a backend | phoenix-learning ledger.rs:106-134 |
| H2-12 | S3 | A timed-out rerank stays half-applied (mixed blended and raw scores re-sorted; the timeout is swallowed) | phoenix-memory-service service.rs:1716-1728 |

| H2-9 | gated | learning-store lane | 1 | MemoryStore is file-backed at path() (global map deleted); a new instance reads what a previous one wrote | lead gate: `cargo test -p phoenix-learning --lib -j 1` exit 0, 58 passed / 0 failed | 2026-12-19 |
| H2-10 | gated | learning-store lane | 1 | curator run state persisted to disk - one source of truth; is_due() is false right after a run (the old test now passes) | same lead gate (58 passed) | 2026-12-19 |
| H2-11 | gated | learning-store lane | 1 | ledger trim rewrites the real ledger and enforces max_bytes (keeps the newest); dead maps deleted | same lead gate (58 passed) | 2026-12-19 |

| H2-1 | gated | bot-storage lane | 1 | explicit (state, paused, target) transition table with typed refusals and a post-check that the target was reached | lead gate: `cargo test -p phoenix-bot --lib -j 1` exit 0, 74 passed / 0 failed | 2026-12-19 |
| H2-2 | gated | bot-storage lane | 1 | health overview reads the 500-row cap, asks count_bots, discloses truncated + bot_limit | same lead gate (74 passed) | 2026-12-19 |
| H2-3 | gated | bot-storage lane | 1 | model config tools resolve id-or-name before the name-keyed store | same lead gate (74 passed) | 2026-12-19 |
| H2-4 | gated | bot-storage lane | 1 | typed BotRouteError: lookup 404, store 500 with context, bad input 400 | same lead gate (74 passed) | 2026-12-19 |

## Verifier round 5 residuals (V3 over the N wave, 2026-12-19)

| ID | Sev | Title | Owner |
|---|---|---|---|
| V-28 | S2 | Model-config save writes the NAME key while the read prefers the ID key - a legacy id row shadows every save (PUT answers the new config, GET keeps the old) | company_workforce.rs:1215-1222 vs 1133-1136 |
| V-29 | S3 | Routine reads swallow storage failures into an empty 200 list | company_workforce.rs:1308-1312, 1542-1546, 1751-1755 |
| V-30 | S3 | Routine CRUD keys by the raw path handle - id- and name-addressed routes see different routine sets | company_workforce.rs:1310,1337,1360,1383,1428 |
| V-31 | S2 | MCP server ids containing `.` are attributed to their prefix by grant checks - an ungranted dotted server's task tool is visible and dispatchable | phoenix-tools lib.rs:1049-1053 + phoenix-mcp-tasks service.rs:283-292 |

Extensions (not new ids): V-15's text-matched status survives in `roster_error_response` and in capabilities/performance mapping (company_workforce.rs:386, 1745).

V4 extensions on existing rows (no new ids): MEMM-4 - import drops a local record's `expires_at` (`plan_record_import` never sets it) and restore re-mints the id and re-derives expiry from retention, so an expiring record becomes permanent/renamed after restore (evidence: api-cognitive memory.rs:1616-1652, memory-service service.rs:82,731,1260-1263,1266). MEMM-6 - the counters are real, but the repair is a no-op: `reindex_memory_record` only checks existence and `rebuild_memory_fts` returns `Ok(0)`; the sentinel reports orphaned entries removed while discarding the rebuild error with `let _ =` (storage memory-records memory.rs:3792-3798, memory-cognition lifecycle/sentinel.rs:65-97). MEMM-8/MEMM-9 residual: recall's working/prospective tiers and cognitive_overview still include expired/resolved rows.

## Hunter H3 residuals (host bot surfaces, 2026-12-19)

| ID | Sev | Title | Owner |
|---|---|---|---|
| H3-1 | S2 | Restart-recovery resume can never succeed: it requeues task leases, then asks for running -> running which the transition table forbids (400 after the side effect) | workforce_restart_recovery.rs:239-251 |
| H3-2 | S3 | Abandon cancels ANY running swarm - the scan's stall evidence is never re-checked | workforce_restart_recovery.rs:286-313 |
| H3-3 | S3 | Screen handback resumes a pause it did not create (takeover pause is a no-op when already paused, so the operator's reason is discarded) | company_workforce.rs:5739-5746 |
| H3-4 | S3 | Inbox read/ack pass the raw URL handle as a bot record id - by-name read/ack never match rows stored as bot:<id> | workforce.rs:1877,2140 |
| H3-5 | S3 | `due_count` is counted after truncate(limit) over an oldest-first list, so due routines beyond the page read 0 | company_workforce.rs:1560-1566 |
| H3-6 | S3 | Mention preview resolves anything: no membership lookup, every @handle resolved with start:0 spans | groups.rs:3675-3694 |
| H3-7 | S3 | Four bot action routes claim success without doing anything (record-task, workflow start, handoff, soul backfill - the last contradicts itself with soul_length 0) | company_workforce.rs:2195,2211,2225,2243 |
| H3-8 | S3 | `GET /api/bots/{bot}/chat` is a write: first read creates the canonical thread and every read rewrites bot_id/chat_scope/updated_at | company_workforce.rs:2269-2291,2401 |
| H3-9 | S3 | Template import drops what export emits: budget hardcoded None and max_concurrency 1 while answering imported:true | workforce.rs:2967 vs 3016-3032 |
| H3-10 | S3 | A bot's DM to itself is accepted (201) but can never appear (inbox and unread filter from_bot != bot) | workforce.rs:1809 + agent_message_repository.rs:208 |

Extensions (no new ids): V-23 - mention ACKs are admitted for every @handle before any membership check (groups.rs:1110-1126; only the durable turn is filtered). BOT-17 - POST /api/bots/{id}/match ignores the path bot entirely and /dm-schema ignores it too (both 200 for unknown bots).

## Hunter H4 residuals (frontend bot surfaces, 2026-12-19)

| ID | Sev | Title | Owner |
|---|---|---|---|
| H4-1 | S2 | @ palette inserts `@bot:<handle>`, which no server mention parser resolves - the client strip says it resolved but no bot turn happens | frontend/src/lib/agent-mentions.ts:259 |
| H4-1 | gated | mention lane | 1 | palette inserts the bare `@<handle>` the server parser matches (tag vs switch stay separate actions); stale `@bot:` assertions updated to the canonical contract | lead gate: 4 mention suites exit 0, 55 passed / 0 failed; typecheck exit 0 | 2026-12-19 |
| H4-2 | S2 | Subagent-preset GET/PUT resolve only by record id, but the UI always addresses them by bot name | company_workforce.rs:430,466 |
| H4-3 | S2 | Empty stored capabilities/skills/toolsets are replaced by role-preset values before the UI calls them "declared", and a save round-trips the preset into the profile | phoenix-bot storage/surrealdb.rs:59 + projection.rs:10-23 |
| H4-4 | S3 | The capability ceiling/enforcement/change model exists only in the client - the route has no ceiling check and `max_capability_rank` has no producer | CapabilityScopePanel.tsx:241 + company_workforce.rs:394-424 |
| H4-5 | S3 | Timeline caption says "oldest first" while the list is rendered newest-first | BotLearningTab.tsx:544 |
| H4-6 | S3 | Log level filter is a dead control: served lines carry no level, so any non-ALL choice empties the log | BotLogsPanel.tsx:108 |
| H4-7 | S3 | Screen panel says "Autonomous Bot Control" whenever takeover is off, ignoring the `bot_state` it read | BotScreenPanel.tsx:128 |
| H4-8 | S3 | Unrecorded presence is labelled "Ready" and painted emerald | chat-shell.ts:168 |
| H4-9 | S3 | Choosing "not reported" in a tri-state toggle is never saved - the control silently reverts | section-ui.tsx:122 |
| H4-10 | S3 | Project conversation badge is a forced local count; its "not reported" branch is unreachable | BotWorkspaceRail.tsx:396 |
| H4-11 | S3 | Capability pick buttons expose no checked state to assistive tech (no aria-pressed) | CapabilityScopePanel.tsx:170 |
| H4-12 | S3 | Delete/archive confirm discards its promise - a refusal leaves the dialog open with no reason and re-enabled | BotDetailView.tsx:633 |

Update 2026-12-20 (subagents/swarms consolidation, later wave):
- PERF-8 -> closed: `/api/swarms` reads goals/members once per page instead of per row; pin `a_swarm_page_reads_each_shared_goal_once` 1 passed / 0 failed.
- Duplicate `subagent_id` -> closed: transactional id-ownership guard in the Surreal managed-subagent upsert answers `Conflict`; pin `a_subagent_id_cannot_be_upserted_under_a_second_name` 1 passed. No unique DB index by design (existing duplicates must not fail startup); `get_by_id` stays LIMIT 1.
- Batch `cancelled` counter -> closed: additive migration 0122 plus aggregate/projection; pins `a_cancelled_task_is_counted_and_the_counters_sum_to_task_count`, `cancelling_a_batch_counts_the_tasks_it_closes`; `batch_repository` 8 passed / 0 failed. Legacy pre-0122 cancellations are not recomputed.
- `task.assigned_bot` ON DELETE UNSET -> kept by design: REJECT/THROW would let a foreign owner's row block this owner's bot deletion, CASCADE would delete another owner's tasks, IGNORE would leave a stale dispatch; UNSET only clears an assignment that is already invalid.
- Team Ops UI rows UX6-5, UX6-7, UX6-15, UX4-10, UX4-11 and TRU4-2/TRU4-4 now have render-level evidence (`teamops-render` 7 passed, `teamops-blackboard-render` 4 passed).
- Subagent liveness (`stalled` + heartbeat age) and the swarm stream `gap`/`error` frames are now rendered in the UI: mapper pins 6 passed, render pins 2 passed.

Update 2026-12-21:
- SWM-2 -> closed: route-level RBAC pin passes (`delegation_backend_rbac`: viewer 403, owner 200, real AuthService bearer sessions) - `gated` was lifted.
- LIF4-4 -> closed: runtime pin passes (`batch_reads_do_not_spawn`: GET batch/items/results leaves the pending item pending with attempt 0 and no run) - no longer source-verified only.
