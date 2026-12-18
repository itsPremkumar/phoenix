# Chat completion subsystem plan

**Subsystem:** Chat completion - the conversation surface (transcript, composer, streaming, tool calls, approvals, reasoning, edit/regenerate, export, search, thread sidebar).
**Plan id:** `2026-12-18-chat-completion`
**Foundation plan:** [2026-12-18-rust-frontend-egui-rewrite](../2026-12-18-rust-frontend-egui-rewrite.md)
**Old reference:** `frontend/` (React 19 + Tauri), strictly read-only.

**Goal:** Port the chat completion subsystem into `rust-frontend/` as egui 0.38 views over pure, tested `ui-core` logic and typed `ui-api` models, preserving every honesty rule of the old UI (no invented status, no invented duration, no fabricated counts) and every bound (transcript window, markdown cache, tool output, channel payloads, task and plan caps).

**Architecture:** `ui-api` owns the wire models and the SSE frame decoder; `ui-core::chat` owns the pure reducer, transcript window, search, export, composer queue, slash parsing, model filtering and thread-list logic; `ui-sections::chat` owns only egui composition over `ui-design` primitives; `ui-verify` drives kittest flows, diagnostics and snapshots. Views hold no business state: `ChatState` lives in `AppState.chat` and views emit typed actions.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_extras 0.38; egui_kittest 0.38 (tests only); egui_commonmark for markdown; egui_virtual_list for transcript rows; serde + toml; reqwest + tokio reached only through `ui-api`; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`.

**Spec:** Old reference paths `frontend/src/components/chat/`, `frontend/src/components/{ChatView,Composer,MessageItem,ToolGroup,ToolPill,HumanApprovalCard,TaskList,SubagentList,ConversationGoalPanel,NetworkWaitBubbles,ActivityStatus,TranscriptSearch,ThreadSidebar}.tsx`, `frontend/src/lib/{chat-stream,sse-reducer,transcript-window}.ts`, `frontend/src/types/chat.ts`; foundation plan Global Constraints, File Structure, Soft-Coding Policy and the Subsystem rollout table (row 1).

## Global Constraints

- **Soft coding only:** no color, size, radius, font, motion constant, user-visible string, route, endpoint, timeout, retry count, limit, diagnostic code or feature toggle appears as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`.
- Rust 1.99.1 via `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: stop after the verification step; committing requires separate operator authorization.
- `frontend/` is read-only: no edits, moves, deletes or regeneration.

## Review Focus

1. **Status honesty** - a tool call, subagent task or plan item with no reported verdict must never render as success, and an unreported duration must render nothing.
2. **Partial streaming markdown** - unclosed fences, tables and links mid-stream must heal without panic and keep the last good layout.
3. **Unbounded growth** - a 10k-message transcript, the markdown cache, tool output, channel payloads, tasks and plans must all stay inside their configured caps.
4. **Reconnect/replay** - duplicate event ids, replay gaps and run-id changes must neither duplicate nor drop messages, and the connection state shown must be observed, not guessed.
5. **Approval lifecycle and thread switching** - one decision fires exactly once for the approval it names; switching threads resets window, search, queue, goal and approvals without leaking the previous thread.

## Old-reference inventory

- `frontend/src/components/ChatView.tsx` - thread load and history paging, stream consumption, message list, queued sends, regenerate/edit, export, transcript search, goal, tasks, subagents, network waits, approvals, inspector, auto-scroll.
- `frontend/src/components/Composer.tsx` - draft, attachments, model/effort/delegation/swarm pickers, slash palette, mentions, queued-send chips, dictation/voice, polish, send/stop.
- `frontend/src/components/MessageItem.tsx` - one row: markdown, thinking block, tool group, task list, approval card, artifacts, turn cost, rating, copy, edit, regenerate, speak, long-answer collapse.
- `frontend/src/components/ToolGroup.tsx` - collapsed tool receipt, live auto-open, explicit toggle wins, client-observed timings.
- `frontend/src/components/ToolPill.tsx` - per-call status mapping; missing/unknown status is never success; A2A, approval, gatekeeper and audit tool variants.
- `frontend/src/components/HumanApprovalCard.tsx` - permission prompt, bounded args panel, approve/reject, decided state.
- `frontend/src/components/TaskList.tsx` - live plan in panel/inline/compact variants; reported vs empty distinction, truncation statement, cancelled outcome.
- `frontend/src/components/SubagentList.tsx` - one live row per delegated task: status, step progress, tokens only when reported, error, observed duration.
- `frontend/src/components/ConversationGoalPanel.tsx` - goal read/save/clear, editing draft, details disclosure, elapsed label, read/save errors.
- `frontend/src/components/NetworkWaitBubbles.tsx` - durable network-park timeline, bounded poll, open/closed waits, recheck connectivity.
- `frontend/src/components/ActivityStatus.tsx` - pinned in-flight line: phase, elapsed clock, silence notice, reconnect attempt, reload-history action, actor.
- `frontend/src/components/TranscriptSearch.tsx` - query, `N of M` counter, previous/next, close, matched-field label, "no matches".
- `frontend/src/components/ThreadSidebar.tsx` - thread roster with title filter, pin/rename/archive/move/delete, project groups, active thread, error state, overlay focus trap below the wide breakpoint.
- `frontend/src/lib/chat-stream.ts` - SSE consumption, reconnect ladder with equal jitter, server `retry:` precedence, stream run failure carrying `SseErrorDetail`, task/todo callbacks, activity-on-any-byte.
- `frontend/src/lib/sse-reducer.ts` - event dedup, pending frames before metadata, run-id protocol check, message parts projection, tool-result attribution, channel bounds, task/todo folding, replay gap, failure kinds.
- `frontend/src/lib/transcript-window.ts` - initial 60 / chunk 40 window, pinned reveal, scrolled-up hold, search-hit visibility, thread reset, earlier label.
- `frontend/src/types/chat.ts` - `ChatMessage`, `Thread`, `AIModel`, `ToolCall`, `ToolCallStatus`, `TodoItem`, `TodoProgress`, `HumanApproval`, `ArtifactItem`, `SlashCommandInfo`.
- `frontend/src/components/chat/composer/queued-send.ts` - never lost, never duplicated, thread-bound FIFO.
- `frontend/src/components/chat/composer/slash-submit.ts` - slash command line parsing; arguments mean submit, not complete.
- `frontend/src/components/chat/composer/model-menu-filter.ts` - free/keyless filter plus hidden current selection.
- `frontend/src/components/chat/ChatHeader.tsx` - thread identity, project, status, actions.
- `frontend/src/components/chat/ChatInspector.tsx` - five-tab right surface (Conversation, Files, Tasks, Knowledge, Agent), breakpoint matrix, tab key navigation.
- `frontend/src/components/chat/ChatInspectorColumn.tsx` - inspector column composition and panel failures.
- `frontend/src/components/chat/ChatRoster.tsx` - agents/chats roster and title filter.
- `frontend/src/components/chat/ComposerFooter.tsx` - composer secondary controls and model/effort/delegation chips.
- `frontend/src/components/chat/WorkspaceSections.tsx` - workspace panel registry and fallbacks.
- `frontend/src/components/chat/WorkspaceNavHeader.tsx` - workspace navigation header.
- `frontend/src/components/chat/ShortcutLegend.tsx` - `?` shortcut overlay fed from the chat-experience list.
- `frontend/src/components/chat/history-archive.ts` - hide server-confirmed empty drafts, bounded local archive.
- `frontend/src/components/chat/swarm/SwarmRunCard.tsx`, `SwarmPreflight.tsx` - swarm run state and preflight summary.
- `frontend/src/lib/transcript-search.ts` - `TranscriptMatch`, field labels, searchable projection.
- `frontend/src/lib/activity.ts` - activity phase, tool timing open/settle, duration formatting.
- `frontend/src/lib/transcript-export.ts` - transcript markdown export and filename.
- `frontend/src/lib/network-wait-view.ts` - wait timeline labels and unmeasured duration.

## Typed API models (`ui-api`)

Extend `ui_api::models` at its owner; field names below are the Rust names.

| Model | Fields |
|---|---|
| `ChatMessage` | `id`, `role: MessageRole`, `content`, `thinking: Option<String>`, `tool_calls: Vec<ToolCall>`, `todos: Vec<TodoItem>`, `artifacts: Vec<ArtifactItem>`, `approval_request: Option<HumanApproval>`, `created_at: Option<String>`, `sequence: Option<u64>`, `run_id: Option<String>`, `rating: Option<Rating>` |
| `MessageRole` | `User`, `Assistant`, `System` |
| `ToolCall` / `ToolCallStatus` / `ToolCallVerdict` | `id`, `name`, `args: serde_json::Value`, `output: Option<String>`, `status: Option<ToolCallStatus>`; statuses `Running, Completed, Failed, Partial, Error, Unknown`; wire verdicts `success, partial_success, error, failed, unknown, completed, declined, denied, aborted` |
| `HumanApproval` / `ArtifactItem` | approval `id`, `tool_name`, `args`, `prompt`; artifact `id`, `name`, `kind`, `content`, `language` |
| `TodoItem` / `TodoStatus` / `TodoProgress` | item `id`, `content`, `status`, `index`; statuses `Pending, InProgress, Completed, Cancelled`; progress `total`, `completed`, `in_progress`, `pending`, `cancelled`, `settled` |
| `TodoPlan` | `items`, `progress`, `reported: usize`, `truncated: bool`, `reported_at_all: bool` |
| `SubagentTask` | `id`, `status: SubagentTaskStatus`, `description`, `model_name`, `message`, `message_index`, `total_messages`, `error`, `usage: Option<SubagentUsage>`, `parent_id`, `depth`, `agent_name`, `subagent_type`, `swarm_id` |
| `SubagentTaskStatus` / `SubagentUsage` | `Running, Completed, Failed, Cancelled, TimedOut`; usage `input_tokens`, `output_tokens`, `total_tokens` |
| `StreamMessage` | `id`, `run_id`, `content`, `tool_calls: Vec<ToolCall>`, `thinking: Option<String>` |
| `SseErrorDetail` / `ReplayGapEvent` / `StreamReconnectStatus` | error `code`, `message`, `correlation_id`, `event_id`; gap `run_id`, `last_event_id`, `event_id`; reconnect `attempt`, `max_attempts`, `phase: ReconnectPhase` (`Waiting`, `Connecting`) |
| `ThreadSummary` | `thread_id`, `title`, `created_at`, `updated_at`, `status`, `bot_name`, `assistant_id`, `project_id` |
| `ChatModel` | `id`, `name`, `provider`, `description`, `is_free`, `free_status`, `quota_type`, `rpm`, `rpd`, `reset_interval`, `supports_vision`, `supports_tools`, `supports_reasoning`, `supports_reasoning_effort`, `context_window`, `pricing`, `reasoning_efforts`, `default_reasoning_effort` |
| `ThreadGoal` / `NetworkWait` | goal `goal`, `status`, `created_at`, `updated_at`, `budget`; wait `id`, `started_at`, `ended_at`, `reason` |
| `TranscriptMatch` | `message_id`, `field: MatchField` (`Content`, `Thinking`, `ToolOutput`), `offset` |
| `ChatEvent` | foundation variants kept; adds `HistoryLoaded { messages }`, `Snapshot { messages }`, `Tasks { tasks }`, `Todos { plan }`, `Channel { event, data, truncated }`, `ReplayGap { gap }`, `Disconnected { reason }`, `Reconnected { run_id, last_event_id }`; `Error` gains optional `code` and `correlation_id` |

## Module layout

### `crates/ui-core/src/chat/`

The foundation owns the `ui-core/src/chat.rs` and `ui-core/src/composer.rs` module roots; this plan adds submodules only and never creates a second `chat/mod.rs` or `composer/mod.rs` root. `ChatState`, `ComposerState`, `StreamState` and `ChatEvent` are foundation-owned types extended here; `ChatMessage` is owned by `ui-api` and re-exported from `ui-core::chat`.

- `state.rs` - `ChatState` extensions (messages, streaming message, stream, composer, queue, window, search, tasks, todos, goal, approvals, activity, connection); `ChatStateError`; history load, thread switch/reset, `apply(ChatEvent)`, `streaming_text`, merge by id.
- `stream.rs` - `ChatStreamReducer`, dedup, pending frames, part projection, tool-result attribution, channel/task/todo folding, `StreamFailure`.
- `reconnect.rs` - `ReconnectLadder`, `ReconnectStatus`, equal-jitter delay, server retry precedence.
- `window.rs` - `TranscriptWindowState`/`Input`, `next_window_state`, `initial_start`, `reveal_earlier`, `ensure_index_visible`, `earlier_label`.
- `search.rs`, `export.rs` - match finding over content/thinking/tool output with cap and wrap; transcript markdown and export filename.
- `composer.rs` - queued-send logic and `ComposerState` extensions (`QueuedSend`, `QueuedSendState`, enqueue/cancel/next/take).
- `slash.rs`, `model_filter.rs` - `parse_slash_draft`, `has_slash_arguments`; free/keyless filter, hidden selected model.
- `timeline.rs` - consumes the shared `ui-core::time` tool timing (`open_timing`, `settle_timing`, `format_duration`, `format_elapsed`) owned once by the Swarm plan; never a second timing implementation.
- `thread_list.rs` - title filter, project grouping, updated-desc sort, active-thread pin.
- `goal.rs` - elapsed label, timestamp formatting, status fallback.

### `crates/ui-sections/src/chat/`

- `mod.rs` - foundation-owned root extended in place: `chat_view(&mut ScreenContext<'_>)`; registers `SectionId` `chat` via `SectionRegistry::register(id, renderer)`.
- `header.rs`, `inspector.rs`, `roster.rs`, `shortcuts.rs` - header identity, five-tab inspector, roster filter, `?` legend.
- `transcript.rs`, `search_bar.rs` - virtualized rows, auto-stick only at bottom, show-earlier, search-hit scroll, search bar.
- `message.rs`, `markdown.rs` - message chrome and bounded markdown cache with heal path.
- `tool_group.rs`, `tool_pill.rs`, `approval.rs` - tool receipt, status pill, approval card.
- `task_list.rs`, `subagent_list.rs`, `goal_panel.rs`, `network_wait.rs`, `activity.rs` - plan, subagents, goal, network waits, in-flight line.
- `thread_sidebar.rs` - thread roster, groups, overlay behaviour, actions.
- `composer/{attachments,model_menu,modes,queue_chip}.rs` - input, attachments, model/effort/delegation selectors, queued chips, send/stop; the foundation owns `composer.rs` and this plan adds submodules only.

## TDD task list

### Task 1: Chat wire models and fixtures

**Files:** create `crates/ui-api/src/models/{chat,subagent}.rs`, `crates/ui-api/tests/chat_models.rs`, `tests/fixtures/chat/api/{thread_history,tool_result,subagent_task,models}.json`; modify `crates/ui-api/src/models.rs`, `lib.rs`. `ui-api::models::subagent` is the single owner of `SubagentTask`, `SubagentTaskStatus` and `SubagentUsage`; the Swarm plan consumes them and defines no second copy.
**Interfaces:** `ChatMessage`, `MessageRole`, `ToolCall`, `ToolCallStatus`, `ToolCallVerdict`, `TodoItem`, `TodoProgress`, `TodoPlan`, `SubagentTask`, `SubagentTaskStatus`, `SubagentUsage`, `HumanApproval`, `ThreadSummary`, `ChatModel`; `ModelError::UnknownVariant { field, value }`.
**Tests (exact):** `history_fixture_decodes_three_messages` - 3 messages, roles `User, Assistant, Assistant`, ids `m1,m2,m3`, first content `Summarize the open PRs`; `tool_result_without_verdict_keeps_status_none` - `status: null` -> `None`; `verdict_declined_maps_to_error_status` - `declined` -> `Error`; `subagent_usage_absent_stays_none` - no `usage` -> `None`; `unknown_message_role_names_the_field` - `wizard` -> `UnknownVariant { field: "role", value: "wizard" }`; `model_catalog_preserves_unknown_capability` - `supports_vision: null` -> `None`, not `Some(false)`.

### Task 2: SSE stream reduction and bounds

**Files:** create `crates/ui-core/src/chat/stream.rs`, `crates/ui-core/tests/chat_stream.rs`, `tests/fixtures/chat/sse/{chat_stream,chat_tool_call,chat_error,chat_replay,chat_tasks,chat_todos}.txt`; the foundation ships `chat_stream` and `chat_error`, which are consumed here and never redefined, while `chat_tool_call`, `chat_replay`, `chat_tasks` and `chat_todos` are added by this plan; modify `crates/ui-core/src/chat/mod.rs`, `config/ui.toml` (`[chat_stream]`).
**Interfaces:** `ChatStreamReducer::new(&ChatStreamConfig)`, `apply(&mut self, event: ChatEvent) -> Result<StreamUpdate, ChatStateError>`; `StreamUpdate { messages, tasks, todos, run_id, ended, failure }`; `StreamFailure::{Protocol, ReplayGap, Server, Interrupted}`.
**Tests (exact, fixtures decoded through `SseDecoder` + `ChatEvent::from_frame`):** `delta_frames_append_to_one_message` - `Hel` + `lo` -> `Hello`, `messages.len() == 1`; `duplicate_event_id_is_ignored` - same frame twice -> `Hello`, seen count 1; `tool_result_updates_its_owner` - `chat_tool_call.txt` -> first call `Completed`, output `4 files changed`; `error_frame_keeps_partial_text` - `chat_error.txt` -> failure `Server`, content `Partial answer`, code `E_RUN`, correlation id `corr-42`; `gap_frame_reports_replay_gap` - `chat_replay.txt` -> `event_id == 17-0`, `last_event_id == 12-0`, failure `ReplayGap`; `run_id_mismatch_is_protocol_failure` - `run-2` after `run-1` -> `Protocol` with detail `run id changed`; `task_events_fold_in_first_seen_order` - `t1`, `t2`, `t1 completed` -> `[(t1, Completed), (t2, Running)]`; `todo_plan_records_progress` - 3 items, 2 completed -> `reported_at_all`, `progress.completed == 2`; `tool_output_is_clipped_at_the_configured_bound` - 5000-char output, cap 4000 -> ends with `[+1000 chars truncated]`.

### Task 3: Reconnect ladder and transport lifecycle

**Files:** create `crates/ui-core/src/chat/reconnect.rs`, `crates/ui-core/tests/chat_reconnect.rs`; modify `config/ui.toml` (`[chat] reconnect_*`).
**Interfaces:** `ReconnectLadder { attempts, base_delay_ms, max_delay_ms }`, `delay_for_attempt(attempt: u32, jitter: f64) -> Duration`, `ReconnectStatus`, `StreamFailure::ReconnectExhausted { attempts }`.
**Tests (exact):** `server_retry_delay_wins` - server retry 1500 ms -> 1500 ms; `first_attempt_waits_between_half_and_full_ceiling` - jitter 0.0 -> 250 ms, 0.5 -> 375 ms, 0.999 -> 499 ms; `third_attempt_ceiling_is_two_seconds` - jitter 0.0 -> 1000 ms; `ladder_caps_at_eight_seconds` - attempt 10, jitter 0.0 -> 4000 ms, ceiling 8000 ms; `exhausted_ladder_fails_with_attempt_count` - after 5 attempts -> `ReconnectExhausted { attempts: 5 }`.

### Task 4: Transcript window, search and export

**Files:** create `crates/ui-core/src/chat/{window,search,export}.rs`, `crates/ui-core/tests/{chat_window,chat_search}.rs`.
**Interfaces:** `next_window_state(previous, input)`, `initial_start(total, initial)`, `reveal_earlier(start, chunk)`, `ensure_index_visible(start, hit, total)`, `earlier_label(start, chunk)`; `find_matches(messages, query, cap)`, `step_match(current, total, direction)`; `export_markdown(thread_title, messages)`, `export_filename(thread_title, date)`.
**Tests (exact; shipped `initial = 60`, `chunk = 40`, `cap = 100`):** `initial_start_is_total_minus_sixty` - 100 -> 40, 42 -> 0; `reveal_moves_back_forty_and_pins` - 40 -> 0, `pinned`; `pinned_window_survives_appends` - pinned start 0, total 120, not scrolled up -> 0; `scrolled_up_window_is_kept` - start 10, total 100 -> 10; `search_hit_lowers_start` - start 40, hit 5 -> 5; `thread_switch_resets_window` - previous `a` start 0 pinned, input `b` total 70 -> start 10, not pinned; `earlier_label_counts` - 25 -> `Show 25 earlier messages`, 1 -> `Show 1 earlier message`, 0 -> `None`; `search_matches_content_and_tool_output` - query `needle` -> 2 matches, fields `[Content, ToolOutput]`; `search_is_capped_at_one_hundred` - 150 hits -> 100; `export_names_thread_and_includes_all_messages` - `Release notes`, 3 messages -> all 3 contents, filename `release-notes-2026-12-18.md`.

### Task 5: Composer queue, slash decisions and model filter

**Files:** create `crates/ui-core/src/chat/{composer,slash,model_filter}.rs`, `crates/ui-core/tests/chat_composer.rs`.
**Interfaces:** `QueuedSend { id, text, thread_id }`, `QueuedSendState { pending }`, `enqueue_queued_send`, `cancel_queued_send`, `next_queued_send`, `take_next_queued_send`; `parse_slash_draft`, `has_slash_arguments`; `is_free_model`, `free_only_models`, `hidden_selected_model`.
**Tests (exact):** `enqueue_trims_and_refuses_blank` - `  hi  ` -> `hi`, empty -> unchanged; `duplicate_id_enters_once` - same id twice -> 1; `take_removes_exactly_once` - take -> `q1`, pending 0, second -> `None`; `queue_is_thread_bound` - `q1` in `t1`, take `t2` -> `None`; `null_thread_item_joins_any_chat` - `q1` thread `None`, take `t9` -> `q1`; `slash_line_with_args_is_submitted_intact` - `/bot:create helper-bot Helps` -> command `/bot:create`, args `helper-bot Helps`, `has_slash_arguments`; `trailing_space_still_completes` - `/bot:create ` -> args empty, no arguments; `plain_sentence_is_not_a_command` - `hello /goal` -> `None`; `free_filter_preserves_catalog_order` - catalog `a` free, `b` provider-listed, `c` paid -> `[a, b]`; `hidden_selection_is_returned_separately` - selected `z` hidden -> `Some(z)`, visible unchanged.

### Task 6: Message row and markdown cache

**Files:** create `crates/ui-sections/src/chat/{message,markdown}.rs`, `crates/ui-sections/tests/chat_message.rs`.
**Interfaces:** `message_item(&mut ScreenContext<'_>, &ChatMessage, MessageOptions) -> MessageAction` (`Copy`, `Edit`, `Regenerate`, `Rate`, `Speak`, `Approval`); `MarkdownCache::new(capacity)`, `render(&mut self, ui, tokens, text)`.
**Tests (exact):** `partial_code_fence_keeps_text` - `"```rust\nfn main("` -> text contains `fn main(`, no diagnostic; `unclosed_link_heals_to_text` - `[docs` -> `[docs` visible; `long_answer_collapses_at_eighty_lines` - 81 lines -> collapsed, click `Show more` -> 81 realized; `streaming_answer_is_never_collapsed` - 81 lines streaming -> all realized; `copy_action_emits_exact_content` - `Copy` carries content verbatim; `approval_request_renders_the_card` - `ap-1` -> node `Permission Required: shell`; `markdown_cache_is_bounded` - 2001 texts, cap 2000 -> `cache.len() == 2000`.

### Task 7: Tool group, tool pill and approval card

**Files:** create `crates/ui-sections/src/chat/{tool_group,tool_pill,approval}.rs`, `crates/ui-sections/tests/chat_tools.rs`.
**Interfaces:** `tool_status_view(Option<ToolCallStatus>, in_flight) -> ToolStatusView { state, is_success, is_failure, label, title }`; `tool_group(ui, tokens, copy, calls, live)`; `approval_card(ui, tokens, copy, approval) -> ApprovalDecision` (`Pending`, `Approve`, `Reject`).
**Tests (exact):** `missing_status_is_not_reported` - `None`, not in flight -> `NotReported`, `is_success == false`; `in_flight_missing_status_is_running` - -> `Running`; `group_summary_lists_unique_names` - `shell, exa, shell` -> `Used 3 tools · shell, exa`; `group_opens_on_run_and_folds_after_settle` - 1 running -> open, settled -> closed; `explicit_toggle_wins` - closed while running stays closed next frame; `historical_call_has_no_duration` - no timing -> no duration label; `approve_emits_once` - Approve -> `[Approve]`, label `Authorized by user`, no buttons; `reject_emits_reject` - Reject -> `[Reject]`, `Rejected by user`; `approval_args_panel_is_bounded` - 100-key args -> height <= token max, no `clipped_text`.

### Task 8: Plan, subagents, goal, network waits and activity line

**Files:** create `crates/ui-sections/src/chat/{task_list,subagent_list,goal_panel,network_wait,activity}.rs`, `crates/ui-sections/tests/chat_status.rs`, `tests/fixtures/chat/api/{goal,network_waits}.json`.
**Interfaces:** `task_list(ui, tokens, copy, &TodoPlan, TaskListVariant)`, `subagent_list(ui, tokens, copy, &[SubagentTask])`, `goal_panel(ui, tokens, copy, &GoalState) -> GoalAction`, `network_wait_bubbles(ui, tokens, copy, &NetworkWaitState)`, `activity_status(ui, tokens, copy, &ActivityState)`.
**Tests (exact):** `not_reported_plan_renders_nothing` - `reported_at_all == false` -> no node; `panel_shows_breakdown` - 2 of 3 completed -> `2 of 3`; `cancelled_item_is_labelled` - `Cancelled` -> copy `chat.task.cancelled`, strike drawn; `truncated_plan_says_showing_200_of_340` - 200 items, reported 340 -> `showing 200 of 340`; `subagent_without_usage_shows_no_tokens` - `usage == None` -> no token text; `running_task_stays_running_after_stream_end` - `Running` + ended -> still `Running`, never `Completed`; `goal_elapsed_formats_two_days_three_hours` - -> `2d 3h elapsed`; `network_wait_open_bubble_ticks` - +1 s -> `waiting 1s`, +2 s -> `waiting 2s`; `network_wait_read_error_is_stated` - `network unreachable` -> shown, no empty bubble; `silence_notice_after_two_heartbeats` - 32 s -> `No update received for 32s`; `reconnect_notice_shows_attempt_two_of_five` - -> `Reconnecting 2 of 5`.

### Task 9: Chat composition, transcript and composer view

**Files:** create `crates/ui-sections/src/chat/transcript.rs`, `crates/ui-sections/src/chat/composer/{attachments,model_menu,modes,queue_chip}.rs`, `crates/ui-sections/tests/chat_view.rs`; extend the foundation-owned `ui-sections/src/chat/mod.rs` and `ui-sections/src/chat/composer.rs` in place with one registration line instead of creating second module roots.
**Interfaces:** `chat_view(&mut ScreenContext<'_>) -> SectionResponse`; `transcript(ui, tokens, copy, &ChatState, &mut TranscriptAction)`; `composer(ui, tokens, copy, &mut ComposerState, &mut ComposerAction)` (`Send`, `Stop`, `Queue`, `Attach`, `SelectModel`, `SetEffort`, `SetDelegation`).
**Tests (exact):** `stream_fixture_renders_hello_world` - replay `chat_stream.txt` -> transcript `Hello world`; `enter_sends_shift_enter_inserts_newline` - Enter -> one `Send`, Shift+Enter -> draft `line1\n`; `send_while_running_queues_and_shows_chip` - 1 queued -> chip `1 queued`; `stop_button_replaces_send_while_streaming` - streaming + draft -> `Stop` visible, `Send` hidden, click -> `Stop`; `offline_composer_is_disabled_with_honest_tooltip` - tooltip equals `chat.composer.offline`; `auto_stick_only_at_bottom` - scrolled up -> offset unchanged after new message; `ten_thousand_messages_realize_at_most_two_hundred` - realized rows <= `limits.max_visible_messages` (200); `attachment_over_limit_is_refused` - 11 files, max 10 -> error `chat.composer.attachment_limit`, list len 10.

### Task 10: Thread sidebar, inspector and shortcuts

**Files:** create `crates/ui-sections/src/chat/{thread_sidebar,inspector,roster,shortcuts}.rs`, `crates/ui-core/src/chat/thread_list.rs`, `crates/ui-sections/tests/chat_threads.rs`, `tests/fixtures/chat/api/threads.json`.
**Interfaces:** `filter_threads(threads, query)`, `group_by_project(threads)`, `ThreadSidebarAction` (`Select`, `New`, `Rename`, `Pin`, `Archive`, `Move`, `Delete`, `OpenProject`); `chat_inspector(ui, tokens, copy, InspectorState)`; `shortcut_legend(ui, tokens, copy)`.
**Tests (exact):** `title_filter_is_case_insensitive` - `PR` matches `open prs`; `untitled_thread_falls_back_to_id` - empty title -> id shown; `empty_query_returns_all` - 12 threads -> 12; `project_groups_sort_updated_desc` - newest group first; `active_thread_is_always_visible` - filter hides it -> pinned row present; `threads_error_replaces_empty_roster` - `network unreachable` -> error node, not `no conversations`; `inspector_tab_order_matches_config` - `Conversation, Files, Tasks, Knowledge, Agent`; `shortcut_legend_lists_configured_shortcuts` - rows == configured entries.

### Task 11: Snapshot matrix, diagnostics and agent stories

**Files:** create `crates/ui-sections/tests/chat_snapshots.rs`, `rust-frontend/tests/scripts/{chat_stream_flow,chat_approval_flow,chat_thread_switch}.json`.
**Interfaces:** `AppHarness` from `ui-verify` (wrapper around the raw `egui_kittest::Harness`); `SnapshotStore`; `phoenix-ui-verify --script` stories.
**Tests (exact):** `chat_snapshot_matrix_has_no_diagnostics` - all 74 snapshots below produce empty `diagnose` for every configured code; `stream_story_reaches_hello_world` - types `hello`, runs the stream fixture, transcript `Hello world`; `approval_story_decides_once` - Approve clicked once, label `Authorized by user`, no second decision event; `thread_switch_story_clears_search_and_window` - after switch query `""`, window start `initial_start(total)`, queue empty.

## Snapshot matrix

- Themes: `phoenix-dark`, `phoenix-light` (`config/themes/*.toml`).
- Scales (`pixels_per_point`): `1.0`, `1.5`, `2.0`.
- Viewports: `1400x900` (default window), `1024x768` (inspector sheet / sidebar overlay boundary), `960x600` (minimum window).

Each row is two combinations (one per theme), so 9 rows = 18 core combinations:

| Viewport | Scale | Themes | Suffix |
|---|---|---|---|
| 1400x900 | 1.0 | dark, light | `s100_1400x900` |
| 1400x900 | 1.5 | dark, light | `s150_1400x900` |
| 1400x900 | 2.0 | dark, light | `s200_1400x900` |
| 1024x768 | 1.0 | dark, light | `s100_1024x768` |
| 1024x768 | 1.5 | dark, light | `s150_1024x768` |
| 1024x768 | 2.0 | dark, light | `s200_1024x768` |
| 960x600 | 1.0 | dark, light | `s100_960x600` |
| 960x600 | 1.5 | dark, light | `s150_960x600` |
| 960x600 | 2.0 | dark, light | `s200_960x600` |

- **Tier A, all 18 combinations (54 PNGs):** `chat_empty`, `chat_streaming`, `thread_sidebar_overlay`.
- **Tier B, dark+light at 1.0/1400x900 only (20 PNGs):** `tool_group_expanded`, `approval_pending`, `task_panel`, `subagent_list`, `goal_panel`, `network_wait`, `transcript_search`, `composer_attachments`, `chat_inspector`, `shortcut_legend`.
- Naming: the shared `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`; here `<subsystem>` is `chat` and `<state>` is `chat_{screen}` (for example `chat/phoenix-dark_1.5_1024x768_chat_streaming.png`). The `s{scale}_{viewport}` suffixes in the table above are the `<scale>_<viewport>` components.
- Policy: threshold `0.6`, max failed pixels `0` from `[verification]`; a failure writes `.new.png` and `.diff.png` and is reviewed, never accepted blindly. Total: **74 golden PNGs**.

## Acceptance criteria

- `cargo test --workspace` exits 0 in `rust-frontend/` with every chat test counted (a filter matching nothing is a failure, not a pass).
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` exits 0 with no diagnostics from any configured code.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings in `ui-sections/src` or `ui-app/src`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No new `unsafe`, `#[allow]`/`#[expect]`, `unwrap`/`expect`/`panic!`, no suppressed diagnostics.
- All 74 snapshots reviewed against the matrix; no unreviewed `.new.png` remains.

## Soft-coding table

| Value | Owner | Consumer |
|---|---|---|
| Visible message cap `200`, markdown cache `2000`, search results `100`, toast cap `5` | `config/ui.toml` `[limits]` (existing) | transcript, markdown cache, search, toasts |
| Transcript initial `60`, chunk `40` | `[chat] transcript_initial_messages`, `transcript_chunk_messages` | `ui-core::chat::window` |
| Tool results `2048`, tool output `4000`, channel `8000`, error message `1000`, task text `2000`, subagent tasks `128`, plan items `200`, todo content `500`, pending frames `1024` | `[chat_stream]` | `ui-core::chat::stream` |
| Reconnect attempts `5`, base `500`, max `8000`, server retry precedence | `[chat] reconnect_attempts`, `reconnect_base_ms`, `reconnect_max_ms` | `ui-core::chat::reconnect` |
| Network-wait poll `5000`, activity tick `1000` | `[chat] network_wait_poll_ms`, `activity_tick_ms` | `network_wait.rs`, `activity.rs` |
| Long-answer collapse `80` lines, max attachments `10`, max attachment bytes | `[chat] answer_collapse_lines`; `[chat.composer]` | `message.rs`, `composer/attachments.rs` |
| API routes (threads, history, stream, join, models, commands, approvals, goal, network waits, feedback, regenerate, edit-regenerate, uploads) | `[api.routes]` in `ui.toml` (templates, never literals) | `ui-api::client`, `ui-core::chat` |
| Colors, spacing, radius, typography, motion, tool/approval semantic colors | `config/themes/*.toml` via `TokenSet` (extend `ui-design` tokens, never inline) | every chat view |
| Every label, counter, error, tooltip, empty state, export filename pattern | `config/copy.toml` `chat.*` (send, stop, placeholder, empty, show earlier, tool used/running, approval permission/approve/reject/authorized/rejected, task cancelled/showing of, subagent count, goal elapsed, network waiting/recheck, search placeholder/no matches/counter, threads empty/error, composer offline/attachment limit, reconnect attempt, silence) | `CopyCatalog::get` in chat views |
| Snapshot dir, script dir, fixture dir, diagnostic codes, threshold, max failed pixels | `[verification]` (existing) | `ui-verify` |

## Foundation integration points

- `UiConfig` - chat reads window, limits, api and verification settings; this plan adds a `ChatConfig` field under `[chat]`/`[chat_stream]` at the owner (`ui-core::config`), never a second config file.
- `LimitsConfig` - the shared caps above are consumed, not duplicated.
- `TokenSet` - every visual value; new semantic colors are added to `ui-design::tokens` and the theme TOML, never inline.
- `CopyCatalog` - every string; missing keys surface as `CopyError::Missing { key }`.
- `ScreenContext` - `chat_view` receives `&mut ScreenContext<'_>` and borrows `ui`, `tokens`, `copy`, `state`, `limits`; it is never stored in a struct.
- `AppHarness` - the kittest wrapper `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) drives flows, diagnostics and snapshots; raw `egui_kittest::Harness` keeps its own name.
- `ApiClient`, `SseDecoder`, `SseFrame`, `ChatEvent` - the only network and wire boundary; `ui-sections` holds no reqwest and no SSE parser.
- `SectionId`/`SectionRegistry` - `chat` is registered from `config/ui.toml` navigation, not hardcoded.
- `AppState.chat` - `ChatState` lives there; views receive it through `ScreenContext` and emit actions.
- No chat module redefines any of these; extensions happen at the named owner and keep the foundation names.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path. The final navigation id set is fixed by the ownership rulings; this plan owns `chat`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
