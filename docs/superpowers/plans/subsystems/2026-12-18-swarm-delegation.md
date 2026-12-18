# Swarm and Delegation Subsystem Plan - Phoenix Rust Frontend (egui)

> Subsystem 10 of the Task 12 rollout. Parent plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md`. The old frontend is read-only reference.

**Goal:** Port the swarm and delegation surfaces - subagent rows/cards, the parallel-wave swarm board, the nested delegation tree, the chat swarm run board (pinned and list modes, polling plus event stream), the thread batch board, the supervisor operations strip and the composer's delegation/engine picker - to egui in `rust-frontend/`, preserving every honesty rule of the React app and soft-coding every value.

**Architecture:** `ui-api` owns the swarm wire models and endpoint calls over the foundation `ApiClient` (swarm list/detail/metrics/events stream, subagent batches and items, subagent catalog choices, arena config, supervisor step/consensus/restart-recovery). `ui-core` owns the pure logic - `SubagentTask` folding, delegation-graph projection with cycle guard, swarm SSE frame parsing with resume cursors, progress views, run-board rows/recovery banner, client-observed timing, structure/leader/team/telemetry projections, picker grouping and batch-board projection - plus `SwarmState`, the one state object the views mutate. `ui-sections` renders each widget from `ui_design` primitives; the widgets are embedded in the chat surface and the composer, so no navigation entry is added. Views never compute a number or sentence they display: every count, label and disclosure comes from a tested `ui-core` function.

**Tech Stack:** egui 0.38, eframe 0.38, egui_extras 0.38, egui_kittest 0.38 (Harness, snapshots), Rust 1.99.1 (edition 2024), serde + serde_json + toml from the foundation workspace. No new runtime dependencies.

**Spec:**
- Old reference (read-only): `frontend/src/components/agent-ui/`, `frontend/src/components/SwarmRunBoard.tsx`, `SubagentList.tsx`, `ThreadBatchRunBoard.tsx`, `frontend/src/components/swarm-ops/SwarmOpsStrip.tsx`, `frontend/src/lib/swarm-events.ts`, `delegation-graph.ts`, `delegation-mode-view.ts`.
- Supporting old reference: `frontend/src/lib/sse-reducer.ts` (`SubagentTask`), `activity.ts` (`ToolTiming`), `teamops.ts` (`Swarm`, progress), `swarm-run-board.ts`, `swarm-structure-view.ts`, `swarm-ops.ts`, `batches.ts`, `subagents.ts`.
- Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` - Global Constraints, File Structure, Soft-Coding Policy, Tasks 1-8 and Task 12 row 10.

**Global Constraints**
- Soft coding only: every color, size, string, route, endpoint, timeout, interval, limit and status vocabulary resolves from `rust-frontend/config/*.toml`; structural literals (enum/type names, TOML keys, wire event names, HTTP verbs) are named constants documented where non-obvious.
- Rust 1.99.1, edition 2024; the `rust-frontend` workspace lints apply (`unsafe_code = "forbid"`; `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented` denied).
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors; tests return `Result` and use `?`.
- `frontend/` stays untouched; the readonly guard must stay clean.
- No commits are made by this subsystem; Cargo commands run with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`.

**Review Focus (5 risks)**
1. **Graph cycles and unseen parents** - a corrupt parent chain must detach to roots and disclose the count, never hang or attach to a guessed parent; layout depth must stay presentation-only.
2. **Stream resume correctness** - a reconnect sends `Last-Event-ID` and must not replay the journal; the cursor clears only on the server's `end`, not on an observation-window EOF.
3. **Stale rows read as live** - a failed refresh keeps the previous rows and names the reason; a failed first read is never an empty board.
4. **Honest absence** - tokens, steps, durations and progress counters render nothing or "not reported", never a fabricated zero.
5. **Refresh storms and overlap** - event bursts collapse into one read, never two reads in flight, and polling pauses while a healthy stream is the refresh clock.

## Old-Reference Inventory

`components/agent-ui/SwarmBoard.tsx` - parallel-wave board: spine, one column per task, header counts running/settled, renders only with 2+ tasks.
`components/agent-ui/SubagentCard.tsx` - expandable per-task card: reported model badge, step position, latest step text, token spend only when reported, client-observed duration, nested step transcript.
`components/agent-ui/DelegationGraph.tsx` - nested delegation tree: indented rows, verbatim status labels, disclosures for unseen parents and cycle detaches.
`components/agent-ui/shared.tsx` - tone aliases from `ui-catalog` and `CopyButton` (clipboard failure surfaces a worded remedy, never a silent no-op).
`components/SubagentList.tsx` - flat live rows per task with header count and running count, per-task timing tick.
`components/SwarmRunBoard.tsx` - coordinator swarms on chat: pinned-only by default, 3 s sweep with no overlap, pinned event stream as refresh clock with disclosed fallback, expanded detail/metrics read independently, read-only (lifecycle stays in Team Ops).
`components/ThreadBatchRunBoard.tsx` - durable subagent batches for the selected thread: 3 visible rows, details per batch, 3 s polling only while active or after an error, previous rows kept on failure.
`components/swarm-ops/SwarmOpsStrip.tsx` - supervisor tick, consensus vote form and restart-recovery scan/resume/abandon, each rendering exactly the route's verdict.
`lib/swarm-events.ts` - per-swarm SSE notification stream: named frames are only change notifications, `end` is terminal, `error` carries the server reason, resume cursor per swarm.
`lib/delegation-graph.ts` - flat task list to reported tree; unseen parents counted; cycles detached; iterative depth assignment.
`lib/delegation-mode-view.ts` - picker grouping (modes, intent presets ordered by reported cost, workers by reported source), first-sentence labels, dangling-connective trimming, engine rows namespace `engine:`.
`lib/sse-reducer.ts` - the `SubagentTask`/`SubagentTaskStatus`/`SubagentUsage` slice folded from `task_*` events (terminal event name is the only verdict).
`lib/activity.ts` - the `ToolTiming` slice: client-observed start/end, `observedRunning`, `formatElapsed`.
`lib/teamops.ts` - `Swarm` row, `SwarmProgress`, terminal-state set, refreshable predicate, restart-recoverable predicate, progress view/label.
`lib/swarm-run-board.ts` - `SwarmRunRow` projection and the restart recovery banner.
`lib/swarm-structure-view.ts` - task DAG rows, leader election, team counts, event timeline, mode badge and telemetry views.
`lib/swarm-ops.ts` - step, consensus and restart-recovery request/response models.
`lib/batches.ts` - batch and batch-item models and reads.
`lib/subagents.ts` - `SubagentDef` catalog (the narrow picker projection consumes `name`, `displayName`, `description`, `source`).
Remaining `agent-ui/*` blocks (ToolCallCard, ThinkingBlock, TerminalBlock, DiffView, CodeBlock, ReadBlock, FileWriteBlock, SearchResultsBlock, BrowserBlock, ArtifactStrip, AgentToolBlocks, TurnSummaryStrip, TurnCostStrip) are generic agent-response primitives owned by the chat subsystem; this subsystem consumes their Rust ports and does not duplicate them.

## Typed API Models (`ui-api`)

- `SwarmEventFrame` - `id: Option<String>`, `event: String`, `data: String`.
- `SubagentTask`, `SubagentTaskStatus` (consumed as `TaskStatus`) and `SubagentUsage` - consumes `ui-api::models::subagent` from the chat plan, the single owner; this plan defines no second copy.
- `Swarm` and `SwarmProgress` - consumes `ui-api::models::swarm` from the Team Ops plan, the single owner; this plan never re-declares their fields.
- `SwarmDetail` - `id`, `objective`, `status`, `mode`, `max_concurrency`, `progress`, `tasks: serde_json::Value`, `metrics: Option<serde_json::Value>`, open extra; `SwarmMetrics` - open envelope `serde_json::Value`.
- `Batch` - `id`, `status`, `title`; `BatchItem` - `id`, `status`, `label`, `result_preview`, `error`.
- `DelegationChoice` - `name`, `display_name: Option<String>`, `description: Option<String>`, `source: Option<String>`; `ArenaConfig` - `enabled: bool`.
- `SwarmStepResult` - `swarm_id`, `status`, `dispatched`, `ready_tasks`, `lease_recovered`, `stragglers`, `replanned`, `replans_used`, `max_replans`, `blocked`, `live_tasks`, `consensus_status`, `reason`.
- `ConsensusVoteInput` - `voter`, `stance`, `weight: Option<f64>`, `evidence: Option<String>`; `SwarmConsensusResult` - `status`, `approved`, `total_voters`, `counted_voters`, `approve_weight`, `reject_weight`, `agreement: Option<f64>`, `quorum_met`, `threshold_met`, `reason`, `swarm_id`, `gates_dispatch`.
- `RestartRecoveryScan` - `stalled: Vec<RestartStalledSwarm>`, `count`, `fenced_launch_receipts`, `scan_truncated`, `stall_horizon_seconds`; `RestartStalledSwarm` - `swarm_id`, `goal_id`, `objective`, `state`, `evidence: RestartStallEvidence`.
- `SwarmApi` - `list_swarms`, `swarm_detail`, `swarm_metrics`, `open_swarm_events`, `thread_batches`, `batch_items`, `delegation_choices`, `arena_config`, `step_swarm`, `evaluate_consensus`, `restart_recovery`, `resume_restart_recovery`, `abandon_restart_recovery`, each `(&ApiClient, ...) -> Result<T, ApiError>`.

## Module Layout

```
crates/ui-core/src/swarm/
  mod.rs             SwarmState, SwarmRoute, re-exports, config validation helpers
  task.rs            SubagentTask normalization and TaskStore folding from task_* events
  graph.rs           delegation-graph projection, nesting predicate
  events.rs          swarm SSE frame parsing, SwarmStreamFrame, resume cursors
  progress.rs        consumes SwarmProgressView/progress helpers from ui-core::swarm (Team Ops owner); run-board-only projections
  run_board.rs       SwarmRunRow, recovery banner, terminal/refreshable predicates
  ../time.rs         shared owner: ToolTiming, open_timing, settle_timing, format_duration, format_elapsed (consumed by chat, bots, memory and team ops)
  structure.rs       task/leader/team/event/mode/telemetry projections
  delegation_mode.rs picker groups, first_sentence, tail trimming, engine rows
  batches.rs         batch board rows, active states, refresh preservation
  state.rs           SwarmState (tasks, graph, stream, run board, batches, picker, expanded)

crates/ui-sections/src/swarm/
  mod.rs             widget exports (no SectionId: embedded in chat and composer)
  subagent_list.rs   flat live subagent rows
  subagent_card.rs   expandable subagent card with step transcript
  swarm_board.rs     parallel-wave spine board
  delegation_graph.rs nested delegation tree
  run_board.rs       SwarmRunBoard: pinned/list modes, sweep, stream, notes
  expanded.rs        expanded swarm detail: structure, leader, team, telemetry
  ops_strip.rs       supervisor operations strip (step, consensus, restart recovery)
  batch_board.rs     ThreadBatchRunBoard: batches, details, items
  delegation_picker.rs composer picker groups and engine rows
```

## TDD Tasks

### 1. Subagent task folding and fixtures
**Files:** create `rust-frontend/tests/fixtures/swarm/api/subagent_tasks.json`; `crates/ui-api/src/models/swarm.rs` (`SwarmEventFrame` only); `crates/ui-api/tests/swarm_models.rs`; `crates/ui-core/src/swarm/task.rs`; `crates/ui-core/tests/swarm_task.rs`.
**Interfaces:** consumes `SubagentTask`, `SubagentTaskStatus` (as `TaskStatus`) and `SubagentUsage` from `ui-api::models::subagent` (owned by the chat plan); produces `TaskEvent` (`Started`, `Progress`, `Completed`, `Failed`, `Cancelled`, `TimedOut`); `TaskStore::apply(&mut self, event: TaskEvent) -> Result<TaskChange, TaskError>`; `TaskStore::tasks(&self) -> &[SubagentTask]`; `TaskStore::finish_stream(&mut self)`; `normalize_task(&serde_json::Value) -> Result<SubagentTask, TaskError>`.
**Tests:**
- `started_task_is_running_and_unmeasured` - `task_started {id:"t1", description:"Audit routes"}` -> status `Running`, `usage == None`, `message_index == None`, `total_messages == None`, `parent_id == None`.
- `terminal_event_name_is_the_only_verdict` - `task_failed {id:"t1", error:"boom"}` -> `Failed` with `error == Some("boom")`; an unknown `task_progressed` event is ignored and leaves the status `Running`.
- `usage_block_with_no_numbers_is_absent` - `usage: {}` -> `None`; `usage: {input_tokens:3, output_tokens:0, total_tokens:3}` -> `Some(3, 0, 3)` (a reported zero is kept).
- `stream_end_never_invents_completion` - after `finish_stream()` an unfinished task is still `Running`.
- `delegation_identity_is_copied_only_when_valid` - `parent_id: null` -> `None`; `depth: 64` -> `64` (the owner's field is a plain `u32`); `parent_id == id` -> `None`; `swarm.max_delegation_depth` bounds layout depth and never rewrites the owner's field.

### 2. Delegation graph projection
**Files:** create `crates/ui-core/src/swarm/graph.rs`, `crates/ui-core/tests/swarm_graph.rs`; fixture `swarm/api/delegation_tasks.json`.
**Interfaces:** `DelegationNode` - `task`, `depth: u32`, `children: Vec<DelegationNode>`; `DelegationGraph` - `roots`, `unseen_parents: usize`, `cycle_detached: usize`; `build_delegation_graph(&[SubagentTask]) -> DelegationGraph`; `has_delegation_nesting(&[SubagentTask]) -> bool`.
**Tests:** fixture tasks `t1` (no parent), `t2` (parent t1), `t3` (parent t2, server depth 1), `t4` (parent "ghost"), `t5` (parent t4), `t6` (parent t7), `t7` (parent t6), `t8` (parent t8).
- `edges_attach_only_to_seen_ids` - root ids `["t1","t4","t6","t7","t8"]`; `t1` children `["t2"]`; `t4` children `["t5"]`.
- `unseen_parents_are_counted_not_guessed` - `unseen_parents == 1`; `t4.depth == 1`.
- `explicit_no_parent_is_a_real_root` - `t1` is a root and is not counted in `unseen_parents`.
- `cycle_members_detach_to_roots` - `cycle_detached == 2`; `t6.depth == 1` and `t7.depth == 1`.
- `self_edge_is_a_root_without_cycle_count` - `t8` root, `cycle_detached == 0`, `unseen_parents` unchanged.
- `layout_depth_counts_edges_not_server_depth` - `t3.depth == 3` while `t3.task.depth == Some(1)`.
- `nesting_predicate_matches_roots_with_children` - flat two-task fixture -> `false`; nested fixture -> `true`.

### 3. Swarm event stream and resume cursors
**Files:** create `crates/ui-core/src/swarm/events.rs`, `crates/ui-api/src/client/swarm_events.rs`, `crates/ui-core/tests/swarm_events.rs`; fixture `swarm/sse/swarm_events.txt` (frames id 7 `SWARM_STARTED`, id 8 `TASK_COMPLETED`, id 9 `end`).
**Interfaces:** consumes `ui_api::sse::{SseDecoder, SseFrame}`; produces `SwarmStreamFrame` (`Change { id: Option<String>, event: String } | End | Error { reason: String }`), `SwarmEventParser::push(&mut self, chunk: &str) -> Result<Vec<SwarmStreamFrame>, SwarmStreamError>`, `ResumeCursors::cursor_for(&self, swarm_id: &str) -> Option<&str>`, `record`, `clear`, `last_event_id_header(&self, swarm_id: &str) -> Option<(&str, &str)>`.
**Tests:**
- `named_frames_are_change_notifications` - fixture -> change ids `["7","8"]` then `End`; event names `["SWARM_STARTED","TASK_COMPLETED"]`.
- `chunk_boundaries_do_not_change_the_frames` - split the fixture every 5 bytes -> identical frame list to the whole-input parse.
- `end_frame_clears_the_resume_cursor` - cursor `Some("9")` recorded, `End` -> `cursor_for("swm-1") == None`.
- `observation_window_eof_keeps_the_cursor` - fixture truncated after id 8 -> `cursor_for == Some("8")`.
- `error_frame_carries_the_servers_message` - data `{"message":"lease expired"}` -> `Error("lease expired")`; data `boom` -> `Error("boom")`; blank data -> `Error` of the `swarm.stream.error_default` copy.
- `resubscribe_sends_last_event_id_only_with_a_cursor` - cursor 8 -> header `("Last-Event-ID","8")`; after `End` -> `None`.

### 4. Swarm run-board rows
**Files:** create `crates/ui-core/src/swarm/run_board.rs`, `crates/ui-core/tests/swarm_run_rows.rs`; fixtures `swarm/api/swarm_list.json`, `swarm/api/swarm_progress.json`.
**Interfaces:** consumes `SwarmProgressView`, `SwarmProgressSummary`, `swarm_progress`, `swarm_progress_label`, `has_refreshable_swarms` and `is_terminal_swarm_status` from `ui-core::swarm` (owned by the Team Ops plan); produces `SwarmRunRow` - `id`, `objective`, `status`, `paused`, `not_started`, `progress_label`, `topology`, `requested_concurrency`; `swarm_run_rows(&[Swarm]) -> Vec<SwarmRunRow>`; `swarm_recovery_banner(&[Swarm]) -> Option<SwarmRecoveryBanner>`.
**Tests:** fixture swarms `swm-audit` (running, mode parallel, max_concurrency 4, progress 1/5), `swm-paused` (paused, terminal_reason restart), `swm-planning`, `swm-done` (completed), `swm-failed`. Progress-view tests live with the owner in the Team Ops plan (`swarm_progress_never_fabricates_a_ratio`); this plan asserts consumption only.
- `finished_swarms_leave_the_board` - rows len 3, ids `["swm-audit","swm-paused","swm-planning"]`.
- `paused_and_planning_are_distinct` - paused row `paused == true`, `not_started == false`; planning row the inverse.
- `concurrency_is_quoted_or_disclosed_auto` - `max_concurrency: 4` -> "ceiling 4"; absent -> "auto-sized".
- `recovery_banner_only_for_restart_pause` - paused + restart reason -> `Some { count: 1, terminal_reason: "process_restart_requires_resume" }`; paused + other reason -> `None`.
- `run_board_rows_use_the_owner_progress_label` - a row's `progress_label` equals `swarm_progress_label(&swarm_progress(progress))` for the same input.

### 5. Shared client-observed timing and duration formatting (`ui-core::time`)
**Files:** create `crates/ui-core/src/time.rs`, `crates/ui-core/tests/time_tool_timing.rs`. This task owns the one shared `ui-core::time` module consumed by chat, swarm, bots, memory and team ops; no consumer re-implements it.
**Interfaces:** `ToolTiming` - `start: i64`, `end: Option<i64>`, `observed_running: bool`; `open_timing(now, settled)`, `settle_timing(timing, now)`, `format_duration(Option<&ToolTiming>, now) -> String`, `format_elapsed(ms: i64) -> String` (templates from copy keys `duration.seconds`, `duration.minutes_seconds`).
**Tests:**
- `settled_on_first_sight_has_no_duration` - `open_timing(1000, true).observed_running == false`; `format_duration(...) == ""`.
- `running_then_settled_measures` - `open_timing(1000,false)` settled at `15_000` -> "14s"; unsettled at `now=20_000` -> "19s".
- `minutes_are_padded` - `format_elapsed(65_000) == "1m 05s"`; `60_000 == "1m 00s"`; `999 == "0s"`.
- `invalid_readings_render_nothing` - `format_elapsed(-1) == ""`.
- `settling_twice_keeps_the_first_end` - settle at 5 then 9 -> `end == Some(5)`.

### 6. Swarm structure, leader, team, mode and telemetry projections
**Files:** create `crates/ui-core/src/swarm/structure.rs`, `crates/ui-core/tests/swarm_structure.rs`; fixtures `api/swarm_detail.json`, `api/swarm_metrics.json`.
**Interfaces:** `SwarmTaskRow`, `SwarmLeaderView`, `SwarmTeamView`, `SwarmEventRow`, `SwarmModeBadge`, `SwarmTelemetryView`, `SwarmStructureView`; `swarm_task_rows(&serde_json::Value) -> Vec<SwarmTaskRow>`; `swarm_structure_view(detail, events, leader_route) -> SwarmStructureView`; `swarm_mode_badge(&serde_json::Value) -> SwarmModeBadge`; `swarm_telemetry_view(&serde_json::Value) -> SwarmTelemetryView`; `is_displayable_summary(&serde_json::Value) -> bool`.
**Tests:**
- `unassigned_worker_is_a_real_outcome` - `assigned_worker: null` -> `worker == None`, note "unassigned — no worker has claimed this task"; `worker_type: "ephemeral"` -> the ephemeral note.
- `absent_state_is_disclosed_not_pending` - no `state` -> `state == None`, note "state not reported by the server"; `state: "wat"` -> `Some("wat")`, tone `Neutral`.
- `absent_measurements_render_notes` - `duration_seconds: null` -> "no duration reported"; no `token_usage` -> "tokens not reported"; `tool_calls: null` -> "tool calls not reported".
- `root_task_says_nothing_must_finish_first` - `dependencies: []` -> "root task — nothing has to finish first"; `["a","b"]` -> "waits for a, b".
- `raw_model_summary_is_never_an_answer` - `result_summary: "<tool_call>"` -> `summary == None` and the raw-output note; `""` -> `None` with "no result recorded"; prose -> `Some(prose)`.
- `missing_metrics_are_not_zero_team` - no metrics -> `assigned == None`, `unassigned == None`, note "team assignment not reported by the server".
- `mode_badge_preserves_unknown_topology` - "parallel" -> label "Parallel", tone `Blue`; "mystery" -> label "mystery", tone `Amber`; absent -> `mode == None`, label "Topology not reported".
- `telemetry_unknown_state_is_not_zero` - parallelism `state: "unknown"` -> "task overlap not measured"; no telemetry -> note "Swarm telemetry was not reported by the Gateway.".

### 7. Delegation mode picker projection
**Files:** create `crates/ui-core/src/swarm/delegation_mode.rs`, `crates/ui-core/tests/delegation_mode.rs`; fixture `api/delegation_choices.json` (`researcher`/builtin/described, `coder`/deep/no description, `quick-worker`/empty source).
**Interfaces:** `DelegationOption` - `value`, `label`, `hint`, `detail`; `DelegationGroup` - `id`, `label`, `options`; `EngineRow` - `id`, `label`, `hint`, `view`, `unavailable`; `EngineGroup`; `first_sentence(text, max) -> String`; `trim_label_tail(&str) -> String`; `build_delegation_groups(choices, error) -> Vec<DelegationGroup>`; `build_engine_groups(arena_enabled) -> Vec<EngineGroup>`; `engine_value(&EngineRow) -> String`; `engine_target_view(&[EngineGroup], &str) -> Option<String>`; `option_text(&DelegationOption) -> String`; `selected_detail(&[DelegationGroup], &str) -> String`.
**Tests:**
- `first_sentence_stops_at_the_sentence_end` - "Runs tests and fixes them. Then reports." with max 88 -> "Runs tests and fixes them.".
- `long_text_cuts_on_a_word_and_marks_the_cut` - "alpha beta gamma delta" max 12 -> "alpha beta…".
- `dangling_connectives_and_open_brackets_are_trimmed` - "one two and three" max 14 -> "one two…"; "(alpha (beta" -> "alpha".
- `mode_and_preset_groups_come_first` - group ids start `["delegation","intent"]`; preset values `["category:quick","category:research","category:general","category:deep-research"]` (reported budgets first); quick hint contains "15 turns · 2 min cap"; general hint == "standard bounded helper" exactly.
- `worker_without_source_is_grouped_honestly` - worker groups sorted `["builtin","deep","source not reported"]`; the `deep` coder hint == "description not reported".
- `catalog_error_and_empty_are_opposite_answers` - error `Some("offline")` -> last group id `catalog-error`, label "Unavailable", hint "offline", detail "Subagent catalog could not be read: offline"; choices `[]` without error -> `catalog-empty` with "No named workers reported".
- `selected_detail_falls_back_to_hint` - option with empty detail, hint "h" -> "h"; unknown value -> "".
- `engine_rows_are_never_delegation_modes` - `engine_value(council) == "engine:council"`; `engine_target_view(groups, "engine:council") == Some("messages")`; `engine_target_view(groups, "category:quick") == None`.
- `arena_disabled_is_disclosed` - `arena_enabled: Some(false)` -> arena row `unavailable` non-empty; `None` -> "".

### 8. Thread batch board projection
**Files:** create `crates/ui-core/src/swarm/batches.rs`, `crates/ui-core/tests/swarm_batches.rs`; fixture `api/swarm_batches.json` (5 batches, one with 2 items).
**Interfaces:** `Batch`, `BatchItem`, `BatchBoardState`; `is_active_batch(&Batch) -> bool`; `visible_batches(&[Batch], limit) -> &[Batch]`; `apply_list_result(&mut BatchBoardState, Result<Vec<Batch>, String>)`; `apply_items_result(&mut BatchBoardState, batch_id, Result<Vec<BatchItem>, String>)`; `board_visible(thread_id, loaded, has_rows, has_error) -> bool`; `should_poll(has_active, has_error) -> bool`; `truncate_item_error(&str, max) -> String`.
**Tests:**
- `active_states_come_from_config` - configured `["queued","running","cancelling"]` -> `queued == true`, `completed == false`, `"" == false`.
- `only_the_configured_number_of_batches_show` - 5 batches, limit 3 -> ids `["b1","b2","b3"]`.
- `a_failed_refresh_keeps_the_previous_rows` - one row then error "offline" -> rows unchanged, `error == Some("offline")`.
- `a_first_read_failure_is_visible_not_empty` - thread Some, loaded true, no rows, error Some -> visible true; no error and no rows -> false; thread `None` -> false.
- `polling_continues_after_an_error` - `should_poll(true,false) == true`; `(false,true) == true`; `(false,false) == false`.
- `item_error_is_capped` - 600-char server error -> 500 chars (`swarm.batch_item_error_max_chars`); a 10-char error unchanged.
- `absent_item_preview_is_empty_not_a_placeholder` - `result_preview` absent -> `""`.

### 9. Subagent list, card and swarm board views
**Files:** create `crates/ui-sections/src/swarm/subagent_list.rs`, `subagent_card.rs`, `swarm_board.rs`, `crates/ui-sections/tests/swarm_subagents.rs`.
**Interfaces:** `subagent_list(ctx: &mut ScreenContext<'_>, tasks: &[SubagentTask], state: &mut SubagentViewState)`; `subagent_card(ctx: &mut ScreenContext<'_>, task: &SubagentTask, open: &mut bool)`; `swarm_board(ctx: &mut ScreenContext<'_>, tasks: &[SubagentTask])`.
**Tests (kittest, `AppHarness::from_config`):**
- `empty_subagent_list_renders_nothing` - 0 tasks -> no node whose label starts with "Subagent".
- `header_counts_running_from_reported_status` - 3 tasks, 2 running -> "3 subagents · 2 running"; 1 completed task -> "1 subagent".
- `reported_zero_tokens_is_shown_but_absent_is_not` - `usage.total_tokens == 0` -> "0 tokens"; `usage == None` -> no token text.
- `card_expands_and_collapses_its_transcript` - click header -> "Subagent transcript" visible; click again -> absent.
- `restored_card_shows_no_duration` - timing with `observed_running == false` -> no duration label.
- `swarm_board_needs_two_agents` - 1 task -> absent; 2 tasks (1 running) -> "Swarm · 2 agents · 1 running · 1 settled".

### 10. Delegation graph view
**Files:** create `crates/ui-sections/src/swarm/delegation_graph.rs`, `crates/ui-sections/tests/swarm_delegation_graph.rs`.
**Interfaces:** `delegation_graph(ctx: &mut ScreenContext<'_>, tasks: &[SubagentTask])`.
**Tests:**
- `flat_run_renders_no_graph` - no nesting -> absent.
- `nested_tree_renders_one_row_per_task` - 4 tasks (t4 at layout depth 3) -> 4 rows, header "Delegation tree · 4 agents", t4 indent `2 * swarm.graph_indent_px` (28.0 at the shipped value).
- `unseen_parent_disclosure_is_rendered` - 1 unseen -> "1 task references a parent not seen in this stream — shown at the top level.".
- `cycle_disclosure_is_rendered` - 2 detached -> "2 tasks detached: the reported parent chain formed a cycle — shown at the top level.".
- `status_label_is_the_reported_word` - completed -> "done"; timed_out -> "timed out".

### 11. Swarm run board view: polling, stream fallback and expansion
**Files:** create `crates/ui-sections/src/swarm/run_board.rs`, `expanded.rs`, `ops_strip.rs`, `crates/ui-sections/tests/swarm_run_board.rs`.
**Interfaces:** `SwarmRunBoardState`; `run_board(ctx: &mut ScreenContext<'_>, props: SwarmRunBoardProps, state: &mut SwarmRunBoardState)`; injected `SwarmReader` trait (list/detail/metrics/step/consensus/recovery), `SwarmEventSource` trait (open/close) and `Clock` trait so tests drive time with no network; `ops_strip(ctx, swarm_id, &mut OpsState)`.
**Tests:**
- `inactive_board_renders_nothing` - no pinned id, `show_list == false` -> absent and reader calls `0`.
- `pinned_row_renders_objective_status_topology_and_progress` - fixture -> "Pinned swarm", "Audit the API", "running", "parallel", "1 of 5 tasks complete", "ceiling 4".
- `stream_failure_discloses_the_sweep` - stream error "connection reset" -> "The live event stream for this swarm failed (connection reset) — refreshing every 3 seconds instead.".
- `event_bursts_collapse_to_one_read` - 5 frames inside the 200 ms window -> reader calls `1` after the tick.
- `no_overlapping_reads` - a read still in flight when the sweep fires -> calls stay `1`.
- `first_read_failure_is_not_an_empty_board` - error "offline", no rows -> "The swarm list could not be read (offline) — this is not a claim that no swarm is running.".
- `refresh_failure_keeps_previous_rows_with_a_note` - 2 rows + error -> 2 rows and "The last swarm refresh failed (offline) — the rows below are the previous measured state, not a live answer.".
- `expanded_detail_and_metrics_fail_independently` - detail ok, metrics error "metrics 500" -> task rows visible and "This swarm's measured telemetry could not be read (metrics 500).".
- `planning_rows_are_counted_apart_from_running` - 2 rows, 1 planning -> "Coordinator swarms · 2 · 1 not started".

### 12. Thread batch board view
**Files:** create `crates/ui-sections/src/swarm/batch_board.rs`, `crates/ui-sections/tests/swarm_batch_board.rs`.
**Interfaces:** `ThreadBatchRunBoardState`; `thread_batch_board(ctx: &mut ScreenContext<'_>, thread_id: Option<&str>, state: &mut ThreadBatchRunBoardState)`; injected `BatchReader` and `Clock`.
**Tests:**
- `no_thread_renders_nothing` - `thread_id == None` -> absent, reader calls `0`.
- `batches_render_with_status_and_details_toggle` - click "Details" -> items visible and the button reads "Hide details".
- `item_read_failure_is_named` - items error "boom" -> "Task details could not be read (boom).".
- `empty_items_says_the_server_reported_none` - `[]` -> "The server reported no task items.".
- `status_unavailable_is_disclosed` - status "" -> "status unavailable".

### 13. Delegation picker view, snapshots and diagnose
**Files:** create `crates/ui-sections/src/swarm/delegation_picker.rs`, `crates/ui-sections/tests/swarm_picker.rs`, `crates/ui-verify/tests/swarm_snapshots.rs`; scripts `rust-frontend/tests/scripts/swarm_chat.json`, `swarm_picker.json`, `swarm_teamops.json`.
**Interfaces:** `delegation_picker(ctx: &mut ScreenContext<'_>, groups: &[DelegationGroup], engines: &[EngineGroup], selected: &mut String) -> PickerOutcome`.
**Tests:**
- `picker_renders_groups_in_projection_order` - group labels in the order returned by `build_delegation_groups`.
- `selected_option_detail_is_the_control_tooltip` - select `category:quick` -> tooltip contains "ceiling applies per delegated task".
- `catalog_error_group_is_not_a_disabled_worker_row` - error row sits under its own group label "Worker catalog".
- `engine_row_navigates_instead_of_setting_a_mode` - click "Council" -> `PickerOutcome::Navigate("messages")`, `selected` unchanged.
- `diagnose_is_clean_for_every_swarm_script` - each script yields zero `Diagnostic`s for the configured codes.
- Snapshot tests named `snapshot_<screen>_<theme>_<scale>_<viewport>` for the matrix below.

## Snapshot Matrix

- Axes: theme `phoenix-dark` | `phoenix-light` x scale `1.0` | `1.5` | `2.0` x viewport `desktop 1400x900` | `compact 960x600` = 12 combinations.
- Screens (fixtures in `ok` state): `swarm_board`, `delegation_graph`, `subagent_list`, `swarm_run_board`, `thread_batch_run_board`, `delegation_picker`.
- Every screen runs the full 12-combination matrix: 72 golden PNGs named by `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`, i.e. `swarm/{theme}_{scale}_{viewport}_{screen}.png` under the configured snapshot directory.
- Extra interaction states at `phoenix-dark`, scale `1.0`, desktop only: run board stream fallback, run board first-read failure, delegation graph with an unseen parent, batch board with an item error. Comparison uses `snapshot_threshold = 0.6` and `snapshot_max_failed_pixels = 0` from `VerificationConfig`; failures write `.new.png` and `.diff.png`.

## Acceptance Criteria

- `cargo test --workspace` (in `rust-frontend/`, `CARGO_TARGET_DIR=C:\phx-t`, `-j 1`) green; every task's test count asserted, no filter matching zero tests.
- `cargo clippy --workspace --all-targets -j 1 -- -D warnings` and `cargo fmt --all --check` exit 0.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` clean on all three swarm scripts (zero overlap/clipped_text/zero_size/duplicate_id/unnamed_control/contrast/off_screen findings).
- `hardcode-audit --config rust-frontend/config/ui.toml` reports no findings under `ui-sections/src/swarm` or `ui-app`.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- No `unsafe`, `allow`/`expect`, `unwrap`/`expect`, `panic!`/`todo!` in new code (grep count 0).
- All 72 matrix snapshots plus 4 interaction snapshots reviewed and stored under `tests/snapshots/swarm/`.
- No commits unless the operator authorizes them.

## Soft-Coding Table

| Value | Source |
|---|---|
| API endpoints, timeouts, retries, user agent | `ApiSettings` (foundation `ui.toml`) - no literals |
| Sweep interval (3 s), event burst debounce (200 ms) | `swarm.poll_interval_ms`, `swarm.event_refresh_debounce_ms` |
| Batch row limit (3), list limit (20), item limit (100), item error cap (500) | `swarm.batch_row_limit`, `swarm.batch_list_limit`, `swarm.batch_item_limit`, `swarm.batch_item_error_max_chars` |
| Picker label max (88), popup hint max (64) | `swarm.picker_label_max`, `swarm.picker_hint_max` |
| Graph indent (14), max delegation depth (64) | `swarm.graph_indent_px`, `swarm.max_delegation_depth` |
| Terminal swarm statuses, active batch statuses, restart reason | `swarm.terminal_statuses`, `swarm.active_batch_statuses`, `swarm.restart_terminal_reason` |
| Gateway wire event names (`task_started`…, `SWARM_*`) | named constants in `ui-core` documented as Gateway journal contract |
| Every label, status word, header template, empty/error/loading sentence | `CopyCatalog` keys `swarm.*`, `delegation.*`, `batch.*`, `duration.*` |
| Colors, tone chips, spacing, radius, type scale, motion | `TokenSet` (`config/themes/*.toml`), including status tones |
| Snapshot threshold/pixels, diagnostic codes, fixture and script dirs | `VerificationConfig` |

## Foundation Integration Points

- `UiConfig` - consume `UiConfig.swarm: SwarmConfig` (new table in `config/ui.toml`); validate positive intervals and limits, non-empty status lists, unique entries, using the foundation's `validate` style. Never redefine `UiConfig`.
- `TokenSet` - all colors, spacing, typography, motion and status tones come from `ui_design::tokens::TokenSet`; no `Color32` literal in swarm views.
- `CopyCatalog` - every string through `CopyCatalog::get("swarm.…")?`; a missing key is a typed error rendered by the shell, never a silent default.
- `ScreenContext` - every swarm view takes `&mut ScreenContext<'_>`; `SwarmConfig` travels inside `SwarmState` built from `UiConfig` at app start.
- `AppHarness` - `ui_verify::harness::AppHarness::from_config` drives every kittest flow, the snapshot matrix and the `--diagnose` scripts; raw `egui_kittest::Harness` keeps its own name; `SnapshotStore` owns golden comparison.
- `ApiClient` - all swarm calls go through the foundation client; no second HTTP stack and no hardcoded base URL.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape. The swarm event stream consumes `open_stream`.
- `SectionRegistry::register(id, renderer)` is the only registration path; the swarm widgets are embedded in `chat` and add no navigation id.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
