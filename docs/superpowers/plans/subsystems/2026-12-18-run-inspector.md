# Run Inspector Subsystem Plan

**Goal:** Port the run inspector of the old React app into the egui frontend: the run picker with its client-side filter and permalink, and one run's full story - record and terminal status, acceptance verification, prompt/answer conversation, tool-call join, subagent delegation ledger, event timeline, workspace changes, delivery receipt and token usage - without ever turning an unreported value into zero, an empty list or a success.

**Architecture:** Three layers. `ui-api` owns the typed wire models and the bounded cursor walks over the Gateway's run routes (record, offset pages, transcript pages, event pages, verification, workspace changes, archive manifest, thread state, thread token usage, per-run usage). `ui-core::runs` owns the pure logic: strict record vocabulary, picker filter, permalink, initial-selection rules, older-page cursor, generation-token guards, the per-read state machine, transcript derivations (prompts, final answer, serving models, tool-call join, artifacts), timeline severity/summary/failure/delivery, delegation attribution, verification gating and display formatting. `ui-sections::runs` owns only egui composition over `ui-design` primitives inside `ScreenContext`, with every string from `CopyCatalog` and every color/size from `TokenSet`. Views hold no business state: `RunInspectorState` lives in `AppState`, views emit typed actions, and the section is driven by `AppHarness` in tests.

**Tech Stack:** Rust 1.99.1; egui/eframe 0.38; egui_kittest 0.38 (tests only); serde + serde_json + toml; foundation crates `ui-core`, `ui-design`, `ui-api`, `ui-sections`, `ui-verify`, `ui-app`. No new crate and no new workspace dependency.

**Spec:** Old reference (read-only): `frontend/src/components/sections/RunInspectorSection.tsx`, `RunInspectorTimeline.tsx`, `frontend/src/lib/runs-inspector.ts`, `runs-inspector-picker.ts`, `runs-inspector-timeline.ts`, `runs.ts`. Foundation plan: `docs/superpowers/plans/2026-12-18-rust-frontend-egui-rewrite.md` (Global Constraints, File Structure, Soft-Coding Policy, Subsystem rollout row 8).

## Global Constraints

- Soft coding only: no environment-specific value, color, size, radius, font, motion constant, user-visible string, route, endpoint, port, timeout, retry count, limit, diagnostic code, feature toggle or policy path as a literal in view or app code; each resolves from `rust-frontend/config/*.toml`. Structural literals (Rust names, TOML keys, JSON field names, fixture names, test expectations) are allowed.
- Rust toolchain 1.99.1 through `rust-frontend/rust-toolchain.toml`.
- No `unsafe`, no `#[allow]`/`#[expect]`, no `unwrap`/`expect`/`panic!`/`todo!`/`unimplemented!`/`unreachable!`, no swallowed errors. Tests return `Result` and use `?`.
- No commits: this plan stops at the verification step; the working tree stays uncommitted unless the operator authorizes commits.
- No embedded storage: every read goes through `ui-api`'s HTTP client to the external Phoenix gateway; no SurrealDB feature is added.
- `frontend/` is read-only reference. Nothing here edits it; `readonly-guard --config rust-frontend/config/ui.toml` proves `git status --porcelain -- frontend` has no new entries against the kickoff baseline in `.superpowers/sdd/frontend-baseline.txt`.

## Review Focus

1. **Unknown vs zero vs empty:** a missing status, token count, workspace comparison, delegation channel or pressure reading renders as "not reported"/unknown, never `0`, "none" or `nominal`.
2. **Per-read partial failure:** one failing Gateway read degrades exactly its own panel with the server's reason; it never blanks the inspector or renders the missing panel as an empty success.
3. **Stale async reads:** a slow list or detail read for a run/thread the operator already left must never paint into the new selection; list and detail generations are guarded separately.
4. **Verdict honesty:** tool status conflicts with output, a failure code versus its real error type, a delivery receipt versus a verification verdict, and the delegation ledger versus `subagent.*` stream events are each shown side by side, never collapsed into one claim.
5. **Bounded reads and payloads:** transcript (1000 rows), events (4000), run pages (4 pages), older-run scans (5000 rows) and every JSON/diff preview stay inside their configured caps and say when a read is partial.

## Old-Reference Inventory

| Old file | Behavior ported |
|---|---|
| `sections/RunInspectorSection.tsx` | Container: run-list load, permalink and host-run selection, per-read fan-out of eight run reads, picker filter, copy-link control, older-page cursor, verification recheck, embedded vs full-page layout, five tabs, `Measured`/`Json` helpers, and every panel (status, verification, conversation, tool calls, delegation, workspace, delivery, tokens). |
| `sections/RunInspectorTimeline.tsx` | Event timeline panel: summary line, three filter buttons with counts, event rows with severity badge, seq/task/time, expandable payload and metadata, partial-read statement. |
| `lib/runs-inspector.ts` | Strict readers (`count`/`str`/`text`/`flag`) and typed reads for record, page, transcript, tool calls, timeline, failure, workspace, delivery, artifacts, thread token usage, delegations and verification, plus display helpers (`UNKNOWN_VALUE`, `formatCount`, `formatPercentage`, `terminalStatusLabel`, `isTerminalSuccess`, `isActive`, `isTerminalDelegation`). |
| `lib/runs-inspector-picker.ts` | Client-side filter over loaded runs matching only `run_id`/`status`/`model`/`error`, explicit `filtered` flag separating "no runs" from "filter matched none", hash permalink build/parse/round-trip. |
| `lib/runs-inspector-timeline.ts` | Timeline filter registry and labels, per-filter counts, visible-event filtering, summary (errors/warnings/info/first/last), no-match sentence. |
| `lib/runs.ts` | Run list/event cursor walk with completion flag, event severity classification, issue-event predicate, bounded one-line event summary, per-run usage mapping, `formatTokenCount`, `formatCost`, regenerate/edit prepare helpers. |
| `lib/http.ts` (`errMsg`, `ApiError`) | Error wording attached to each failed read; the Rust equivalent is `ApiError`'s `Display`, never a discarded error. |
| `lib/time.ts` (`absoluteStamp`, `clockTime`) | Absolute and short clock stamps; ported once into the shared `ui-core::time` utility (owned by the Swarm plan) and consumed here, never re-implemented per section. |
| `lib/context-window.ts` (`bandLabel`, `bandTone`) | Context-pressure band wording and tone, shared with the models panel so both cannot disagree. |
| `components/ToolPill.tsx` (`toolStatusView`) | Tool status vocabulary; the Rust equivalent is the chat subsystem's `honest_tool_status` in `ui-core::chat`, consumed here rather than re-derived. |
| `types/chat.ts` (`ToolCall`) | Tool-call status type shared with the chat subsystem. |

## Typed API Models (`ui-api`)

New module `ui_api::runs` (one owner; every absent field is `Option`, never an invented default):

| Model | Fields |
|---|---|
| `RunRecord` | `run_id, thread_id, status, error, stop_reason, model, assistant_id, multitask_strategy, created_at, updated_at, trace_id, total_input_tokens, total_output_tokens, total_tokens, llm_call_count, lead_agent_tokens, subagent_tokens, middleware_tokens, message_count, input: Option<Vec<RunInputMessage>>, input_readable: bool, token_usage_by_model: Option<Vec<RunModelSplit>>` |
| `RunInputMessage` | `role: Option<String>, text: Option<String>` |
| `RunModelSplit` | `model: String, input, output, total: Option<u64>` |
| `RunInfo` / `RunModelUsage` | `RunInfo { run_id, thread_id, status, assistant_id, model, created_at, updated_at, error, stop_reason, total_input_tokens, total_output_tokens, total_tokens, llm_call_count, lead_agent_tokens, subagent_tokens, middleware_tokens, message_count, token_usage_by_model: Option<BTreeMap<String, RunModelUsage>> }`; usage `input_tokens, output_tokens, total_tokens, cache_read_tokens` |
| `RunPageQuery` / `RunPage` / `RunListResult` / `OlderRunsPage` | query `limit, offset`; page `runs, total, offset, limit, has_more`; list `runs, complete`; older `runs, has_more, next_before_created_at, next_before_run_id` |
| `RunTranscriptKind` | `Prompt, Answer, ToolCall, ToolResult, Note, Unknown` (the run-only kind; the Misc plan owns `VoiceTranscriptKind`, and neither is re-exported at a crate root) |
| `TranscriptEntry` / `Transcript` | entry `seq, event_type, category, created_at, kind, role, message_id, text, text_opaque, caller, model, message: serde_json::Value`; transcript `entries, complete, hidden_count` |
| `ServingModel` / `ServingModelReport` | `model, responses`; report `models: Option<Vec<ServingModel>>, differs_from_record: bool` |
| `ToolCallRecord` / `ToolCallList` | `id, name, args: serde_json::Value, args_text, call_seq, call_at, caller, status: Option<ToolCallStatus>, status_verbatim, result_text, result_seq, result_at, unattributed, status_conflicts_output, shell_exit_code, artifact`; list `calls, unattributed_count` |
| `RunEvent` / `RunEventSeverity` / `RunEventsQuery` / `RunEventsPage` | event `seq, event_type, category, content, metadata, created_at, task_id`; severity `Error, Warn, Info`; query `after_seq, event_types, task_id, limit, max_events`; page `events, complete` |
| `TimelineEvent` / `Timeline` | `seq, event_type, category, created_at, severity, task_id, content, metadata`; `events, complete` |
| `RunFailureReport` | `code, error_type, message, severity, retryable, recovery, correlation_id, detail, seq, created_at` |
| `WorkspaceFile` / `WorkspaceChangeSummary` / `WorkspaceChanges` | file `path, status, root, size_before, size_after, binary, sensitive, diff, diff_unavailable_reason, diff_truncated, additions, deletions`; summary `created, modified, deleted, symlink_created, additions, deletions, truncated`; changes `available, version, summary, files, change_count` |
| `DeliveryReceipt` | `presented, stage, satisfied, verification_source, requirement, paths, produced_paths, presented_paths, matched_paths, by_tool: BTreeMap<String, Vec<String>>, seq, created_at` |
| `ArtifactArchiveManifest` / `RunArtifact` | manifest `file_count`; artifact `tool_call_id, tool_name, artifact, seq, created_at` |
| `RunVerification` / `RunVerificationCriterion` / `RunVerificationAttempt` | verification `status, reason, evaluator, criteria: Option<Vec<RunVerificationCriterion>>, history, history_complete, history_count`; criterion `criterion, verdict, evidence, evaluated, holds`; attempt `attempt_id, measured_at, status, reason` |
| `ThreadTokenUsage` / `ThreadContextUsage` / `ThreadContextPressure` | usage `thread_id, total_tokens, total_input_tokens, total_output_tokens, total_runs, context_usage`; context `token_count, max_context_tokens, percentage, pressure`; pressure `band, occupancy_tokens, declared_input_window, usable_input_window, headroom_tokens, reserved_tokens, occupancy_fraction, reason` |
| `RunDelegation` | `id, run_id, description, subagent_type, status, stop_reason, result_brief, created_at` |
| `RunUsage` / `RunUsageModelRow` / `RunUsageCallRow` / `RunUsageModelSource` | `RunUsage { run_id, thread_id, model, status, total_input_tokens, total_output_tokens, total_tokens, llm_call_count, lead_agent_tokens, subagent_tokens, middleware_tokens, by_model, by_model_source, calls, calls_complete, total_cost, currency, pricing_configured }`; source `PerModel, RunTotals, Unavailable` |
| `RunReadError` | `Configuration, Transport, Status, Decode, CursorMissing { run_id }, UnreadablePage { route }` - one actionable typed error per failed read |

## Module Layout

`rust-frontend/crates/ui-core/src/runs/`:
- `mod.rs` - re-exports only.
- `record.rs` - status vocabulary (`is_terminal_success`, `is_active`, `terminal_status_label`, `status_tone`), server-word sets.
- `format.rs` - `format_token_count`, `format_cost`, `format_count`, `format_percentage`, bounded payload/diff preview with dropped-character statement.
- `picker.rs` - `RunFilter`, `apply_run_filter`, `filter_runs`, `run_matches_query`, the matched-field list.
- `permalink.rs` - `run_inspector_hash`, `parse_run_inspector_hash`, `run_permalink`, configured prefix.
- `selection.rs` - `choose_initial_run`, `selection_note`, `older_cursor`, `Generation` guards.
- `transcript.rs` - `transcript_prompts`, `final_answer`, `serving_models_from`, `tool_calls_from`, `artifacts_from`, shell-exit and error-text detectors.
- `timeline.rs` - `TimelineFilter`, `filter_timeline_events`, `filter_count`, `timeline_summary`, `timeline_no_match_message`, `run_failure_from`, `delivery_from`.
- `usage.rs` - `band_label`, `band_tone`, pressure sentence keys.
- `delegation.rs` - `delegations_for_run`, `is_terminal_delegation`.
- `verification.rs` - `can_recheck`, verification tone.
- `state.rs` - `RunInspectorState`, `RunReadKey`, `PerReadErrors`, `LinkNotice`, `CopyLinkState`, `apply_reads`, `apply_older_page`.

`rust-frontend/crates/ui-sections/src/runs/`:
- `mod.rs` - `run_inspector_section(ctx: &mut ScreenContext<'_>, props: RunInspectorProps)`; registers no rail entry (hosted by the `runs` section owned by the Runs Host plan, in its Inspector tab, and embedded by chat).
- `section.rs` - page header, active badge, reload control, embedded variant, picker column layout.
- `picker.rs` - filter field, run rows, load-older control and its three explanatory sentences.
- `tabs.rs` - tab row from `runs.tabs`.
- `measured.rs` - the `Measured` tile and the bounded `Json` block.
- `overview.rs` - terminal-status panel and acceptance-verification panel.
- `conversation.rs` - submitted input messages, recorded prompts, final answer.
- `tool_calls.rs` - per-call rows with status/conflict/exit evidence.
- `delegation.rs` - delegation ledger panel with stream cross-check.
- `timeline.rs` - summary, filters, rows, payload disclosure.
- `workspace.rs`, `delivery.rs` - workspace comparison and delivery/manifest/artifacts.
- `usage.rs` - run token tiles, per-model split, thread context and pressure.

## TDD Task List

Fixtures live under `rust-frontend/tests/fixtures/` (paths below). Each task is red before it is green; test names are exact and each asserted value is stated.

### Task 1: Run wire models and strict readers
**Files:** Create `ui-api/src/runs/{mod,models,readers,routes}.rs`, `ui-api/tests/runs_models.rs`, fixtures `api/{runs_page,run_record,thread_token_usage,thread_token_usage_no_pressure}.json`; Modify `ui-api/src/lib.rs`.
**Interfaces:** Produces `RunRecord`, `RunInputMessage`, `RunModelSplit`, `RunPage`, `ThreadTokenUsage`, `ThreadContextUsage`, `ThreadContextPressure`, `RunRoutes` path constants; Consumes foundation `ApiClient`.
**Tests:**
- `run_record_keeps_unreported_fields_unknown` - `status == Some("success")`, `stop_reason.is_none()`, `trace_id == Some("trace-9c1")`, `total_tokens == Some(1500)`.
- `page_rows_map_tokens_in_and_out` - row 0: `total_input_tokens == Some(1200)`, `total_output_tokens == Some(300)`, `total_tokens == Some(1500)`; row 1 has no tokens: `total_tokens.is_none()`.
- `page_without_total_has_no_has_more_claim` - `total.is_none()`, short page -> `has_more == false`.
- `content_blocks_join_with_a_newline` - two `{text}` blocks -> `text == Some("a\nb")`, `input_readable == true`.
- `unreadable_input_is_flagged_not_empty` - `kwargs.input` absent -> `input.is_none()`, `input_readable == false`.
- `empty_model_split_is_none` - `token_usage_by_model: {}` -> `None`.
- `token_usage_sums_halves_only_when_no_total` - `tokens_in: 100, tokens_out: 50` -> `total_tokens == Some(150)`.
- `pressure_absent_and_unknown_stay_distinct` - no pressure key -> `pressure.is_none()`; `band: "unknown"` -> `band == "unknown"`; fixture band `"elevated"`, `headroom_tokens == Some(128000)`.
- `a_string_count_is_not_a_number` - `"llm_call_count": "4"` -> `None`.

### Task 2: Run list, bounded walks and older pages
**Files:** Create `ui-api/src/runs/list.rs`, `ui-api/tests/runs_list.rs`, fixtures `api/{runs_page_short,runs_page_older}.json`; Modify `ui-api/src/runs/mod.rs`.
**Interfaces:** Produces `RunListClient::recent(thread_id, cap) -> Result<RunListResult, RunReadError>`, `RunListClient::older(thread_id, before_created_at, before_run_id, limit) -> Result<OlderRunsPage, RunReadError>`; Consumes `ApiClient`.
**Tests:**
- `recent_walk_completes_on_the_last_page` - `runs_page_short.json` (total 3) -> `complete == true`, `runs.len() == 3`.
- `recent_walk_stops_at_the_page_cap` - four full pages, cap 500 -> `complete == false`, `runs.len() == 200`.
- `older_without_a_cursor_reads_nothing` - `(None, None)` -> `runs.is_empty()`, `has_more == false`, `next_before_run_id.is_none()`, zero requests issued.
- `older_cursor_not_in_the_list_is_an_error` - run id `"run-gone"` -> `Err(RunReadError::CursorMissing { run_id })` with `run_id == "run-gone"`.
- `older_page_returns_the_next_cursor` - oldest row `run-b` at `2026-12-18T09:10:00Z` -> both next fields match it.

### Task 3: Transcript and message-count walks
**Files:** Create `ui-api/src/runs/transcript.rs`, `ui-api/tests/runs_transcript.rs`, fixtures `api/{run_messages,run_messages_partial}.json`; Modify `ui-api/src/runs/mod.rs`.
**Interfaces:** Produces `fetch_transcript(thread_id, run_id) -> Result<Transcript, RunReadError>`, `fetch_message_count(thread_id, run_id) -> Result<RunMessageCount, RunReadError>`, `RunMessageCount { count, partial }`.
**Tests:**
- `hidden_rows_are_counted_not_rendered` - 8 data rows with 1 `hide_from_ui` -> `entries.len() == 7`, `hidden_count == 1`, `complete == true`.
- `walk_starts_at_after_seq_zero` - first recorded request query has `after_seq=0`, `limit=100`.
- `a_row_without_seq_ends_the_walk_as_partial` - `run_messages_partial.json` (2 rows, `has_more: true`, last seq null) -> `entries.len() == 2`, `complete == false`.
- `message_count_complete_reports_the_total` - `run_messages.json` -> `count == 8`, `partial == false`.
- `message_count_partial_is_a_floor` - `run_messages_partial.json` -> `count == 2`, `partial == true`.

### Task 4: Event walk, severity, failure and delivery
**Files:** Create `ui-api/src/runs/events.rs`, `ui-core/src/runs/timeline.rs`, `ui-api/tests/runs_events.rs`, `ui-core/tests/runs_timeline.rs`, fixture `run_inspector/api/run_events.json`; Modify `ui-api/src/runs/mod.rs`, `ui-core/src/lib.rs`.
**Interfaces:** Produces `fetch_events_page(query)`, `run_event_severity`, `TimelineFilter { All, Errors, Warnings }`, `filter_timeline_events`, `timeline_summary`, `run_failure_from`, `delivery_from`.
**Tests:**
- `event_walk_follows_the_server_cursor` - two pages (`next_after_seq: 15` then `complete: true`) -> 2 requests, `events.len() == 6`, `complete == true`.
- `severity_classifies_failed_subagent_as_error` - `subagent.end` with `status: "failed"` -> `Error`.
- `severity_classifies_hard_stop_loop_detection_as_error` - `action: "hard_stop"` -> `Error`; `action: "warn"` -> `Warn`.
- `timeline_summary_counts_the_fixture` - `errors == 3`, `warnings == 0`, `info == 3`, `total == 6`, `first == Some("2026-12-18T09:00:00Z")`, `last == Some("2026-12-18T09:04:00Z")`.
- `errors_filter_keeps_only_errors` - `filter_timeline_events(events, Errors).len() == 3`; `Warnings` -> 0; `All` -> 6.
- `failure_report_pairs_code_with_real_error_type` - `code == Some("RUN_QUOTA_EXCEEDED")`, `error_type == Some("RecursionLimit")`, `retryable == Some(false)`, `seq == Some(12)`.
- `delivery_receipt_lists_presented_paths` - `presented == Some(2)`, `paths == ["a.txt", "b.txt"]`, `satisfied == Some(true)`, `by_tool["write_file"] == ["a.txt"]`.
- `delivery_absent_is_none_not_an_empty_receipt` - no `run.delivery` event -> `delivery_from(..).is_none()`.

### Task 5: Workspace, artifacts and verification
**Files:** Create `ui-api/src/runs/{artifacts,verification}.rs`, `ui-core/src/runs/{verification,delegation}.rs`, `ui-api/tests/runs_artifacts.rs`, `ui-core/tests/runs_verification.rs`, fixtures `api/{workspace_changes,workspace_changes_unavailable,workspace_changes_available_files,run_verification,run_verification_absent,thread_state_delegations}.json`; Modify `ui-api/src/runs/mod.rs`.
**Interfaces:** Produces `WorkspaceChanges`, `workspace_change_count`, `RunVerification`, `can_recheck`, `ArtifactArchiveManifest`, `artifacts_from`, `delegations_for_run`, `is_terminal_delegation`; Consumes `ToolCallRecord` and `Transcript` from Task 3.
**Tests:**
- `workspace_count_prefers_the_gateway_number` - `{run_id, changes: 3}` -> `Some(3)`.
- `unavailable_workspace_comparison_is_not_zero` - `available: false` with zeroed summary -> `None`.
- `workspace_count_falls_back_to_file_rows_only_when_available` - `available: true`, no count, 2 files -> `Some(2)`; `available: null` -> `None`.
- `verification_absent_boolean_is_not_verified` - `{run_id, reason}` -> `status.is_none()`.
- `verification_maps_verified_boolean_to_vocabulary` - `verified: true` -> `"verified"`; `verified: false` -> `"unverified"`.
- `criteria_keep_unmeasured_rows` - second criterion `evaluated: false` -> `verdict.is_none()`, `holds.is_none()`; first -> `Some("pass")`, `Some(true)`.
- `history_incomplete_reports_a_floor` - `history.len() == 1`, `history_complete == Some(false)`, `history_count == Some(5)`.
- `recheck_requires_terminal_success_and_a_decision` - success+`"verified"` -> true; running+`"verified"` -> false; success+`"not_requested"` -> false; success+None -> false.
- `artifact_extraction_keeps_only_calls_with_artifacts` - 2 calls, one artifact -> `len() == 1`, `tool_name == Some("read_file")`, `seq == Some(3)`.
- `ledger_shape_is_accepted` - `{data: [{key: "delegations", value: [...]}]}` -> ledger `len() == 3`.
- `delegations_for_run_filters_and_counts` - run `run-a` -> `delegations.len() == 2`, `unattributed == 1`.
- `terminal_delegation_statuses` - `completed/failed/cancelled/timed_out/polling_timed_out` true; `in_progress` false; `None` false.

### Task 6: Picker filter, permalink and formatting
**Files:** Create `ui-core/src/runs/{picker,permalink,format}.rs`, `ui-core/tests/{runs_picker,runs_permalink,runs_format}.rs`.
**Interfaces:** Produces `apply_run_filter`, `filter_runs`, `run_matches_query`, `run_inspector_hash`, `parse_run_inspector_hash`, `run_permalink`, `format_token_count`, `format_cost`, `format_count`, `format_percentage`; Consumes `RunRecord`.
**Tests:**
- `empty_query_returns_the_same_slice` - `apply_run_filter(&runs, "  ")` -> `filtered == false`, `query == ""`, same slice by pointer identity.
- `query_matches_status_case_insensitively` - `" RUN "` -> `["run-b"]`.
- `query_matches_model_and_error` - `"alpha"` -> `["run-a"]`; `"boom"` -> `["run-c"]`.
- `an_unreported_field_is_not_the_string_null` - `"null"` -> `[]` (run-b's model is `None`).
- `filtered_empty_is_distinct_from_no_runs` - 3 runs, `"zzz"` -> `filtered == true`, `runs.is_empty()`; 0 runs -> `filtered == false`.
- `hash_round_trips` - `run_inspector_hash("thread-7f3a", "run-a") == "#run-inspector/thread-7f3a/run-a"` and parse -> `Some(("thread-7f3a", "run-a"))`.
- `incomplete_or_malformed_hash_names_no_run` - `"#run-inspector/thread-7f3a"` -> None; `"#run-inspector/t%ZZ/r1"` -> None; `""` -> None.
- `permalink_replaces_an_existing_hash` - base `http://host/?view=runs#stale` -> `http://host/?view=runs#run-inspector/thread-7f3a/run-a`.
- `token_count_abbreviates_and_keeps_unknown` - `None -> "—"`, `999 -> "999"`, `1000 -> "1.0k"`, `1500 -> "1.5k"`, `1_000_000 -> "1.00M"`, `1_234_567 -> "1.23M"`.
- `a_measured_zero_is_zero_not_unknown` - `format_count(Some(0)) == "0"`, `format_count(None) == "—"`.
- `cost_says_unknown_and_keeps_precision` - `None -> None`; `0.0` -> `"USD 0.00"` with currency; `0.0005` -> `"USD 0.000500"`; `1.234` -> `"USD 1.23"`.
- `percentage_keeps_one_decimal` - `Some(26.0) -> "26.0%"`, `None -> "—"`.

### Task 7: Status vocabulary, selection and older cursor
**Files:** Create `ui-core/src/runs/{record,selection}.rs`, `ui-core/tests/runs_selection.rs`.
**Interfaces:** Produces `is_terminal_success`, `is_active`, `terminal_status_label`, `status_tone`, `choose_initial_run`, `selection_note`, `older_cursor`, `Generation`.
**Tests:**
- `terminal_success_accepts_only_the_two_server_words` - `"success"` true, `"completed"` true, `"PARTIALLY_COMPLETED"` false, `"success "` false, `None` false.
- `active_statuses_are_exactly_the_four` - `running/pending/queued/in_progress` true; `"success"` false; `None` false.
- `unreported_status_is_not_running` - `terminal_status_label(None) == "terminal status not reported"`.
- `status_tone_never_claims_blue_for_unknown` - `None -> Gray`, `"error" -> Red`, `"running" -> Blue`, `"success" -> Green`.
- `selection_prefers_host_then_link_then_newest` - host `run-b` -> `run-b`; host absent + link `run-c` -> `run-c`; neither -> `run-a`.
- `selection_note_names_a_foreign_thread_link` - link thread `thread-other` -> note contains `"thread-other"`, selection `run-a`.
- `older_cursor_requires_id_and_timestamp` - rows run-a 09:00, run-b 09:10, run-c `created_at: None` -> cursor `(09:00, run-a)`.
- `stale_generation_token_drops_the_patch` - patch token 1, current 2 -> `Discarded`.

### Task 8: Inspector state machine and per-read fan-out
**Files:** Create `ui-core/src/runs/state.rs`, `ui-core/tests/runs_state.rs`.
**Interfaces:** Produces `RunInspectorState`, `RunReadKey { Record, Verification, Transcript, Timeline, Workspace, Usage, Manifest, Delegations }`, `PerReadErrors`, `LinkNotice`, `CopyLinkState`, `apply_reads`, `apply_older_page`, `select_run`, `open_thread`.
**Tests:**
- `one_failed_read_sets_its_own_error_only` - timeline `Err("boom")`, transcript `Ok` -> `errors.timeline == Some("boom")`, `errors.transcript.is_none()`, `transcript.is_some()`.
- `selecting_a_run_clears_previous_reads` - after `select_run("run-b")`: `record.is_none()`, `transcript.is_none()`, `errors.is_empty()`, `selected_run_id == Some("run-b")`.
- `thread_switch_invalidates_the_detail_generation` - `open_thread("thread-2")` -> `thread_id == "thread-2"`, detail generation incremented by 1.
- `older_page_appends_without_duplicating` - existing `[run-a]`, page `[run-b, run-c]` -> 3 rows, order preserved.
- `failed_older_page_appends_nothing` - existing 1 row, `Err("nope")` -> still 1, `older_runs_error == Some("nope")`.
- `runs_complete_follows_the_server_has_more` - `has_more: false` -> true; `has_more: true` -> false.
- `copy_link_reentry_is_rejected_while_in_flight` - second `begin_copy` -> `Busy`.
- `copy_notice_claims_success_only_after_the_write` - write `Ok` -> `copied == true`; write `Err("denied")` -> `copied == false` and message contains `"denied"`.

### Task 9: Section shell, picker and tabs
**Files:** Create `ui-sections/src/runs/{mod,section,picker,tabs}.rs`, `ui-sections/tests/runs_section.rs`; Modify `ui-sections/src/lib.rs`.
**Interfaces:** Produces `RunInspectorProps { thread_id: Option<String>, run_id: Option<String>, show_picker: bool }`, `run_inspector_section`, `InspectorTab`; Consumes `ScreenContext<'_>`, `TokenSet`, `CopyCatalog`, `RunInspectorState`.
**Tests** (kittest `AppHarness`):
- `empty_thread_names_the_missing_selection` - copy `runs.no_conversation.title == "No conversation selected"` node present.
- `picker_lists_the_three_fixture_runs` - exactly 3 run rows.
- `filter_empty_state_does_not_claim_the_conversation_is_empty` - query `"zzz"` -> `"No loaded run matches this filter. The Gateway reported 3 runs for this conversation, so the conversation is not empty."`
- `filter_counts_match_line_reads_n_of_m` - query `"run"` matching 2 -> `"2 of 3 loaded runs match the filter."`
- `selected_row_is_marked_and_others_are_not` - exactly 1 selected node.
- `tabs_follow_the_configured_order` - `["overview", "conversation", "timeline", "workspace", "usage"]`.
- `switching_tabs_keeps_the_read_state` - visit timeline, return to overview, record still rendered.
- `load_older_is_disabled_without_a_cursor` - control `enabled == false`, sentence is the no-cursor one.

### Task 10: Overview, status and verification panels
**Files:** Create `ui-sections/src/runs/{overview,measured}.rs`, `ui-sections/tests/runs_overview.rs`.
**Interfaces:** Produces `RunStatusPanel`, `RunVerificationPanel`, `Measured`; Consumes `RunRecord`, `ServingModelReport`, `RunFailureReport`, `RunVerification`, `can_recheck`.
**Tests:**
- `unreported_token_shows_not_reported_not_zero` - `total_tokens: None` tile reads `"not reported"`, no `"0"` node.
- `serving_model_differs_line_names_both` - contains `"alpha-free"` and `"opencode-zen:space-bunny-free"`.
- `active_run_is_not_a_finished_result` - status `running` -> active sentence present, no completed sentence.
- `completed_is_not_verified` - status `success` -> contains `"Completed is not the same as verified"`.
- `verification_recheck_is_hidden_for_a_running_run` - control absent; for success+verified present.
- `recheck_failure_is_shown_and_verification_kept` - error copy contains the server reason, previous criteria still rendered.
- `context_pressure_absent_says_not_reported` - `"context pressure not reported by this Gateway"`.
- `unknown_band_is_not_nominal` - band `"unknown"` -> label `"unknown"`, tone `Gray`.

### Task 11: Conversation, tool calls and delegation panels
**Files:** Create `ui-sections/src/runs/{conversation,tool_calls,delegation}.rs`, `ui-sections/tests/runs_conversation.rs`.
**Interfaces:** Produces `ConversationPanel`, `ToolCallsPanel`, `DelegationPanel`; Consumes `Transcript`, `ToolCallList`, `RunDelegation`.
**Tests:**
- `hidden_transcript_rows_are_counted_in_words` - `hidden_count == 1` -> `"1 message row is marked by the Gateway as hidden from the UI and is counted here rather than shown."`
- `partial_transcript_says_partial` - `complete == false` -> partial sentence, no total claim.
- `tool_conflict_shows_the_run_status_and_the_exit_code` - both `"success"` and `"Exit Code: 1"` rendered.
- `unattributed_result_row_is_listed_and_counted` - `"1 result row could not be attributed to a call in this run"`.
- `no_result_is_not_success` - `status: None` -> `"no result reported"`.
- `delegation_ledger_absent_is_unknown_not_none` - ledger `None` -> unknown sentence, no `"none recorded"` badge.
- `delegation_ledger_zero_with_stream_events_shows_both` - ledger 0, stream events 2 -> both facts in words.
- `untagged_ledger_entries_are_counted_not_attributed` - `"1 ledger entry carries no run_id"` and only 2 delegation rows.

### Task 12: Timeline, workspace and delivery panels
**Files:** Create `ui-sections/src/runs/{timeline,workspace,delivery}.rs`, `ui-sections/tests/runs_timeline.rs`.
**Interfaces:** Produces `RunTimelinePanel`, `WorkspacePanel`, `DeliveryPanel`; Consumes `Timeline`, `TimelineFilter`, `WorkspaceChanges`, `DeliveryReceipt`, `ArtifactArchiveManifest`.
**Tests:**
- `timeline_filter_buttons_show_the_summary_counts` - All 6, Errors 3, Warnings 0.
- `failed_timeline_read_prints_no_count` - title is `"Event timeline"`, never `"(6)"`, and the server reason is shown.
- `empty_timeline_is_the_servers_answer` - empty sentence present, no error styling.
- `partial_timeline_says_partial` - badge `"partial read"`.
- `severity_badge_says_who_classified_it` - tooltip contains `"classified by this client"`.
- `payload_preview_states_how_much_was_dropped` - 2050-char payload -> `"first 1800 of 2050 characters"` and `"250 more characters are not shown"`.
- `workspace_unavailable_is_not_zero` - `available: false` -> could-not-compare sentence, no `"0 files"`.
- `delivery_receipt_is_not_a_verdict` - sentence contains `"not a verdict on the answer"`.
- `archive_manifest_rejection_shows_the_server_reason` - HTTP 409 detail rendered verbatim.

## Snapshot Matrix

Four screens - `run_picker`, `run_overview`, `run_conversation`, `run_timeline` - each rendered over the shipped dark and light themes at scales `1.0`, `1.5`, `2.0` and viewports `1400x900` (configured default) and `960x600` (configured minimum), named by `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"` (here `runs/{theme}_{scale}_{width}x{height}_{screen}.png` under the configured snapshot directory). Total: 2 themes x 3 scales x 2 viewports x 4 screens = 48 golden images, each compared with the configured `snapshot_threshold = 0.6` and `snapshot_max_failed_pixels = 0`.

## Acceptance Criteria

- `cargo test --workspace` is green in `rust-frontend/` with `CARGO_TARGET_DIR=C:\phx-t` and `-j 1`, including every task above and the foundation suites.
- `phoenix-ui-verify --config rust-frontend/config/ui.toml --diagnose` is clean on the run-inspector screens; no `overlap`, `clipped_text`, `zero_size`, `duplicate_id`, `unnamed_control`, `contrast` or `off_screen` code is reported.
- `hardcode-audit --config rust-frontend/config/ui.toml` reports zero findings in the new runs modules; every legitimately structural literal is documented where it lives.
- `readonly-guard --config rust-frontend/config/ui.toml` is clean: `git status --porcelain -- frontend` reports no new entries against the kickoff baseline captured in `.superpowers/sdd/frontend-baseline.txt`; pre-existing operator changes under `frontend/` are never reverted by this work.
- `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass; the snapshot matrix is complete (48 images) and reviewed.
- No commit is made unless the operator authorizes it.

## Soft-Coding Table

The first task of this subsystem adds a `[runs]` block to `rust-frontend/config/ui.toml` (proposal, applied by the implementing task, not by this plan). Every value below is data, never a literal in view code.

| Value | Owner |
|---|---|
| `runs.page_limit = 50`, `runs.page_max_limit = 500`, `runs.list_max_pages = 4`, `runs.recent_cap = 100`, `runs.older_scan_max_rows = 5000` | `config/ui.toml` |
| `runs.message_page_limit = 100`, `runs.message_max_rows = 1000`, `runs.message_max_pages = 12`, `runs.message_count_page = 200`, `runs.message_count_max_rows = 4000`, `runs.message_count_max_pages = 20` | `config/ui.toml` |
| `runs.event_page_limit = 500`, `runs.event_max_limit = 1000`, `runs.event_max_events = 4000`, `runs.event_max_pages = 8` | `config/ui.toml` |
| `runs.tabs = ["overview","conversation","timeline","workspace","usage"]`, `runs.timeline_filters = ["all","errors","warnings"]` | `config/ui.toml` |
| `runs.permalink_prefix = "run-inspector"`, `runs.matched_fields = ["run_id","status","model","error"]` | `config/ui.toml` |
| `runs.payload_preview_chars = 4000`, `runs.args_preview_chars = 2500`, `runs.artifact_preview_chars = 1500`, `runs.timeline_payload_chars = 1800`, `runs.timeline_metadata_chars = 1200`, `runs.diff_preview_chars = 3000` | `config/ui.toml` |
| `runs.error_text_prefixes = ["error","traceback","exception","fatal","command not found"]`, `runs.issue_event_types = ["run.error","llm.error","subagent.end","middleware:safety_termination","middleware:loop_detection"]` | `config/ui.toml` |
| Gateway route path templates (`/threads/{id}/runs`, `/runs/page`, `/messages`, `/events`, `/verification`, `/verification/recheck`, `/workspace-changes`, `/artifacts/archive`, `/token-usage`, `/threads/{id}/state`, `/runs/{id}/usage`) | `ui-api/src/runs/routes.rs` (documented protocol constants) |
| Wire event-type strings (`run.error`, `llm.error`, `run.delivery`, `subagent.end`, `middleware:*`) and shell exit-marker shapes | `ui-api/src/runs/events.rs` and `ui-core/src/runs/transcript.rs` (documented protocol constants) |
| Host and port | `EndpointConfig` resolved through `ApiSettings`; never a literal |
| Every user-visible label, empty state, error and sentence (`runs.*`, `chat.runs.*`) | `config/copy.toml` |
| Colors, spacing, radius, type scale, motion | `config/themes/phoenix-{dark,light}.toml` |

## Foundation Integration Points

- `UiConfig` - read `api`, `limits` and the new `[runs]` block; the subsystem never re-declares timeouts, page sizes or caps. A missing `[runs]` field is a typed `ConfigError::Validation`, not a default.
- `TokenSet` - all colors, spacing, radius and typography for panels, tiles, badges, rows, tabs and filters come from `ui_design::tokens`; status/severity tones map to semantic token names, never raw colors.
- `CopyCatalog` - every string resolves through a dotted key; a missing key is `CopyError::Missing { key }` surfaced once, never a fallback literal.
- `ScreenContext<'_>` - the section signature is `run_inspector_section(ctx: &mut ScreenContext<'_>, props: RunInspectorProps)`; no global state and no second context type.
- `AppHarness` - all interaction, diagnostic and snapshot tests use `ui_verify::harness::AppHarness` (`from_config`, `from_parts(config, tokens, copy, state, reader)`) plus `egui_kittest` queries, never a bespoke test driver; raw `egui_kittest::Harness` keeps its own name.
- `ui-design` primitives - buttons, badges, tabs, search fields, toolbars and modals come from the foundation primitives; this subsystem adds no second widget vocabulary. Shared derivations are consumed from their owners (`ui_core::chat::honest_tool_status`, the `ui-core::time` formatter owned by the Swarm plan, the context-window band helper) and are never re-defined here.

## Shared foundation contracts (binding)

- Shared foundation files (`config/ui.toml`, `ui-core/src/config.rs`, `state.rs`, `lib.rs`, `ui-api/src/models.rs`, `lib.rs`, `ui-sections/src/lib.rs`, `config/copy.toml`, themes) are foundation-owned. This subsystem extends them only through its own module files plus one registration line, and the integration owner (the controller) serializes edits.
- `ApiClient` provides the request builder (method, path, JSON body) and `open_stream(path)`; `ApiError::Status { code: StatusCode, path }` is the only status shape.
- `SectionRegistry::register(id, renderer)` is the only registration path; this plan registers no rail entry and is hosted by `runs`.
- Snapshot names follow `[verification] snapshot_name_template = "<subsystem>/<theme>_<scale>_<viewport>_<state>"`.
