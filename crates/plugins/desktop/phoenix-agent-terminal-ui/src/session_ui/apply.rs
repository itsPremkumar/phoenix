use super::{
    assistant_message_parts, event_to_update, pop_superseded_attempt_row, AgentView, ChatEntry,
    CompactionReason, CompactionState, DaemonClientEvent, DaemonCommand, Map, MessageBlock,
    RebuildKind, Result, RetryState, SessionUi, SnapshotStream, StatusKind, ToolResultView,
    TurnUpdate, Value,
};

pub(crate) struct CompactionAbortNote {
    pub(crate) active_session_id: String,
    pub(crate) compaction_generation: u64,
    pub(crate) outcome: Result<(), String>,
}

impl SessionUi {
    fn abort_turn(&self) {
        let client = self.client.clone();
        let active_session_id = self.active_session_id.clone();
        let notes = self.notes.clone();
        tokio::spawn(async move {
            let mut result = if client.supports_server_capability("abort_and_send_queued") {
                client
                    .request_ok(DaemonCommand::AbortAndSendQueued {
                        id: None,
                        active_session_id: active_session_id.clone(),
                        rest: Map::default(),
                    })
                    .await
            } else {
                client
                    .request_ok(DaemonCommand::Abort {
                        id: None,
                        active_session_id: active_session_id.clone(),
                        rest: Map::default(),
                    })
                    .await
            };
            if matches!(&result, Err(error) if error.to_string().contains("abort_and_send_queued"))
            {
                result = client
                    .request_ok(DaemonCommand::Abort {
                        id: None,
                        active_session_id,
                        rest: Map::default(),
                    })
                    .await;
            }
            if let Err(error) = result {
                let _ = notes.send(format!("the abort failed: {error:#}"));
            }
        });
    }

    fn abort_compaction(&self, compaction_generation: u64) {
        let client = self.client.clone();
        let active_session_id = self.active_session_id.clone();
        let abort_notes = self.compaction_abort_notes.clone();
        tokio::spawn(async move {
            let result = client
                .request_ok_via_supervisor(DaemonCommand::AbortCompaction {
                    id: None,
                    active_session_id: active_session_id.clone(),
                    rest: Map::default(),
                })
                .await;
            if let Err(error) = result {
                let _ = abort_notes.send(CompactionAbortNote {
                    active_session_id,
                    compaction_generation,
                    outcome: Err(format!("{error:#}")),
                });
            }
        });
    }

    pub(crate) fn apply_compaction_abort_outcome(
        &mut self,
        note: CompactionAbortNote,
        view: &mut AgentView,
    ) {
        if note.active_session_id != self.active_session_id
            || note.compaction_generation != view.compaction_generation
        {
            return;
        }
        if let Err(error) = note.outcome {
            self.note(&format!("the compaction abort failed: {error:#}"), view);
            view.compaction = None;
        }
    }

    pub(crate) fn apply_background_note(&mut self, text: &str, view: &mut AgentView) {
        self.note(text, view);
    }

    pub(super) fn track_scroll(&mut self, action: &'static str, resumed_following: bool) {
        if self.scroll_adoption_emitted {
            return;
        }
        self.scroll_adoption_emitted = true;
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.scroll_used(action, resumed_following).await;
            });
        }
    }

    pub(super) fn track_selection(&mut self, lines: usize) {
        if self.selection_adoption_emitted {
            return;
        }
        self.selection_adoption_emitted = true;
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.selection_used(lines).await;
            });
        }
    }

    pub(crate) fn track_click(&mut self, surface: &'static str) {
        if self.click_adoption_emitted {
            return;
        }
        self.click_adoption_emitted = true;
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.click_used(surface).await;
            });
        }
    }

    pub(crate) fn take_suspend_request(&mut self) -> bool {
        std::mem::take(&mut self.suspend_requested)
    }

    pub(crate) fn take_external_editor_request(&mut self) -> Option<String> {
        self.external_editor_request.take()
    }

    pub(crate) fn track_suspend_used(&mut self, outcome: &'static str) {
        if self.suspend_adoption_emitted {
            return;
        }
        self.suspend_adoption_emitted = true;
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.suspend_used(outcome).await;
            });
        }
    }

    pub(super) fn track_command_used(&mut self, command: &'static str) {
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.command_used(command).await;
            });
        }
    }

    pub(super) fn track_feature_outcome(
        &mut self,
        feature: &'static str,
        outcome: &'static str,
        duration_ms: Option<u64>,
    ) {
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry
                    .feature_outcome(feature, outcome, duration_ms)
                    .await;
            });
        }
    }

    pub(crate) fn apply_client_event(&mut self, event: DaemonClientEvent, view: &mut AgentView) {
        match event {
            DaemonClientEvent::SessionEvent {
                active_session_id,
                event,
                meta_sequence,
            } => {
                if active_session_id != self.active_session_id {
                    return;
                }
                if meta_sequence > self.last_event_sequence {
                    self.last_event_sequence = meta_sequence;
                }
                if let Some(update) = event_to_update(&event) {
                    self.apply_update(update, view);
                }
            }
            DaemonClientEvent::SideQuestionEvent {
                active_session_id,
                event,
            } => {
                if active_session_id == self.active_session_id {
                    self.apply_side_question_event(&event, view);
                }
            }
            DaemonClientEvent::SessionClosed {
                active_session_id,
                reason,
            } => {
                if active_session_id == self.active_session_id {
                    self.turn_active = false;
                    view.working = None;
                    self.bash_list_epoch += 1;
                    self.factory_list_epoch += 1;
                    self.bash_activities = serde_json::json!({"activities": []});
                    self.factory_graph = serde_json::json!({"runs": []});
                    if let Some(factory_view) = view.factory_view.as_mut() {
                        factory_view.apply_runs(Vec::new());
                    }
                    self.update_subagent_summary(view);
                    match reason.as_str() {
                        "shutdown" => self.error_row(
                            "The Phoenix daemon shut down while this window was attached. The session transcript remains saved; restart Phoenix and reopen it from Agents View.",
                            view,
                        ),
                        "replaced" => self.error_row(
                            "The daemon replaced this agent session with another session. Reopen the current session from Agents View.",
                            view,
                        ),
                        "killed" => self.error_row(
                            "The daemon stopped this agent session. Its transcript remains saved and can be reopened from Agents View.",
                            view,
                        ),
                        _ => self.note(&format!("session closed ({reason})"), view),
                    }
                }
            }
            DaemonClientEvent::DirectLinkLost { active_session_id } => {
                if active_session_id == self.active_session_id {
                    self.transport_lost = Some(active_session_id);
                }
            }
            DaemonClientEvent::DaemonClosing { reason, update } => {
                self.daemon_closing_notice = Some(reason.clone());
                match update {
                    Some(update) => {
                        let names = update
                            .sessions
                            .iter()
                            .map(|row| {
                                row.get("name")
                                    .and_then(|value| value.as_str())
                                    .filter(|name| !name.is_empty())
                                    .unwrap_or_else(|| {
                                        row.get("sessionId")
                                            .and_then(|value| value.as_str())
                                            .unwrap_or_default()
                                    })
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        view.push_entry(crate::chat::ChatEntry::Status {
                            text: format!(
                                "Phoenix is updating — restarting the daemon (about {}s). {} will resume automatically.",
                                update.est_seconds.max(1),
                                if names.is_empty() { "Your session".to_string() } else { names }
                            ),
                            kind: crate::chat::StatusKind::Info,
                        });
                        self.reconnect = Some(update);
                    }
                    None => {
                        self.note(&format!("the daemon is shutting down ({reason})"), view);
                    }
                }
            }
            DaemonClientEvent::RosterUpdate {
                changed,
                removed,
                resync,
            } => {
                self.apply_roster_update(changed, removed, resync);
                self.update_subagent_summary(view);
                self.dirty = true;
            }
            DaemonClientEvent::HeartbeatsChanged => {
                self.spawn_heartbeat_refresh();
            }
            DaemonClientEvent::ModelCatalogChanged => {
                self.spawn_model_catalog_refresh();
            }
            DaemonClientEvent::SessionBinding {
                previous_active_session_id,
                active_session_id,
            } => {
                if previous_active_session_id == self.active_session_id
                    && !active_session_id.is_empty()
                    && active_session_id != self.active_session_id
                {
                    self.pending_rebind = Some(active_session_id);
                }
            }
            DaemonClientEvent::SessionAttached {
                active_session_id,
                data,
            }
            | DaemonClientEvent::SessionReplaced {
                active_session_id,
                data,
            }
            | DaemonClientEvent::SessionResynced {
                active_session_id,
                data,
            } => {
                if active_session_id == self.active_session_id {
                    self.apply_pushed_attach(data, view);
                }
            }
            DaemonClientEvent::SnapshotBegin {
                active_session_id,
                snapshot_id,
                message_count: _,
                purpose: _,
                snapshot,
            } => {
                if active_session_id == self.active_session_id {
                    self.stream_snapshot = Some(SnapshotStream::begin(
                        active_session_id,
                        snapshot_id,
                        &snapshot,
                    ));
                }
            }
            DaemonClientEvent::SnapshotChunk {
                active_session_id,
                snapshot_id,
                index,
                messages,
            } => {
                if active_session_id == self.active_session_id {
                    let outcome =
                        match self.stream_snapshot.as_mut() {
                            Some(stream) => {
                                stream.chunk(&active_session_id, &snapshot_id, index, &messages)
                            }
                            None => Err("the daemon sent a snapshot chunk before its begin frame"
                                .to_string()),
                        };
                    if let Err(error) = outcome {
                        self.stream_snapshot = None;
                        self.note_as(
                            &format!("\u{26a0} Session snapshot failed: {error}"),
                            StatusKind::Warning,
                            view,
                        );
                    }
                }
            }
            DaemonClientEvent::SnapshotEnd {
                active_session_id,
                snapshot_id,
                chunk_count,
                last_event_sequence,
                last_event_cursor,
            } => {
                if active_session_id == self.active_session_id {
                    let finished = self.stream_snapshot.take().map_or_else(
                        || Err("the daemon ended a snapshot that never began".to_string()),
                        |stream| {
                            stream.finish(
                                &active_session_id,
                                &snapshot_id,
                                chunk_count,
                                last_event_sequence,
                                last_event_cursor,
                            )
                        },
                    );
                    match finished {
                        Ok(data) => self.apply_pushed_attach(data, view),
                        Err(error) => self.note_as(
                            &format!("\u{26a0} Session snapshot incomplete: {error}"),
                            StatusKind::Warning,
                            view,
                        ),
                    }
                }
            }
            DaemonClientEvent::SnapshotFailed {
                active_session_id,
                snapshot_id: _,
                error,
            } => {
                if active_session_id == self.active_session_id {
                    self.stream_snapshot = None;
                    self.note_as(
                        &format!("\u{26a0} Session snapshot failed: {error}"),
                        StatusKind::Warning,
                        view,
                    );
                }
            }
            DaemonClientEvent::SessionDetached { active_session_id } => {
                if active_session_id == self.active_session_id {
                    self.stream_snapshot = None;
                    self.note_as(
                        "The daemon detached this session; reconnecting\u{2026}",
                        StatusKind::Warning,
                        view,
                    );
                    self.transport_lost = Some(active_session_id);
                }
            }
            DaemonClientEvent::SessionListItem { .. }
            | DaemonClientEvent::SessionListProgress { .. } => {}
        }
    }

    /// Apply a full snapshot the daemon pushed (attach, replace, resync or the
    /// end of a chunked snapshot) as a view rebuild.
    fn apply_pushed_attach(&mut self, data: Value, view: &mut AgentView) {
        let attach = match crate::snapshot::attach_data_from_response(data) {
            Ok(attach) => attach,
            Err(error) => {
                self.note_as(
                    &format!("\u{26a0} The daemon sent an unreadable session snapshot: {error:#}"),
                    StatusKind::Warning,
                    view,
                );
                return;
            }
        };
        if attach.active_session_id != self.active_session_id {
            return;
        }
        self.stage_attach_data(&attach);
        self.rebuild_view(view, &RebuildKind::Resync);
    }

    fn apply_update(&mut self, update: TurnUpdate, view: &mut AgentView) {
        match update {
            TurnUpdate::TurnStarted => {
                self.turn_active = true;
                self.turn_error_shown = false;
                self.pending_tools.clear();
                self.aborted_tools.clear();
                self.start_loader(view);
            }
            TurnUpdate::UserMessage(text) => {
                match crate::custom_message::skill_invocation_entries(&text) {
                    Some(entries) => {
                        for entry in entries {
                            view.push_entry(entry);
                        }
                    }
                    None => view.push_entry(ChatEntry::User { text }),
                }
            }
            TurnUpdate::SessionInfoChanged { name } => {
                self.session_name = name;
                view.chrome.chat_name = self.session_display();
                self.dirty = true;
            }
            TurnUpdate::ServiceTierChanged { tier } => {
                self.service_tier = Some(tier);
                view.chrome.service_tier.clone_from(&self.service_tier);
                self.dirty = true;
            }
            TurnUpdate::CustomRow(entry) => {
                view.push_entry(entry);
            }
            TurnUpdate::AssistantMessage {
                message,
                streaming,
                stream_event,
            } => {
                self.apply_assistant_message(&message, streaming, stream_event.as_ref(), view);
            }
            TurnUpdate::ToolExecutionStart {
                tool_call_id,
                tool_name,
                args,
            } => {
                if !self.aborted_tools.contains(&tool_call_id) {
                    crate::snapshot::apply_tool_execution_start(
                        view,
                        &tool_call_id,
                        &tool_name,
                        args,
                    );
                    self.pending_tools.insert(tool_call_id.clone());
                    Self::set_working_activity("Executing", false, view);
                }
            }
            TurnUpdate::ToolExecutionUpdate {
                tool_call_id,
                partial,
            } => {
                let loader_message = crate::snapshot::working_message_from_update(&partial);
                if self.apply_tool_result(&tool_call_id, &partial, false, true, view) {
                    if let (Some(message), Some(working)) = (loader_message, view.working.as_mut())
                    {
                        working.message = Some(message);
                    }
                }
            }
            TurnUpdate::ToolExecutionEnd {
                tool_call_id,
                result,
                is_error,
            } => {
                if self.apply_tool_result(&tool_call_id, &result, is_error, false, view) {
                    Self::set_working_activity("Waiting", false, view);
                    if let Some(working) = &mut view.working {
                        working.message = None;
                    }
                }
            }
            TurnUpdate::TurnEnded { error } => {
                self.streaming_index = None;
                self.turn_ends_seen += 1;
                self.turn_active = false;
                view.working = None;
                view.working_since = None;
                view.retry = None;
                Self::flush_pending_bash(view);
                self.pending_tools.clear();
                self.aborted_tools.clear();
                if let (Some(error), false) = (error, self.turn_error_shown) {
                    view.push_entry(ChatEntry::Status {
                        text: format!("turn failed: {error}"),
                        kind: StatusKind::Warning,
                    });
                }
            }
            TurnUpdate::AutoRetryStart {
                attempt,
                max_attempts,
                delay_ms,
                error_message,
                reason,
            } => {
                pop_superseded_attempt_row(view);
                view.retry = Some(RetryState {
                    attempt,
                    max_attempts,
                    ends_at: std::time::Instant::now() + std::time::Duration::from_millis(delay_ms),
                    error_message,
                    reason,
                });
            }
            TurnUpdate::AutoRetryEnd {
                success: _,
                attempt: _,
                final_error,
                restored_model,
            } => {
                view.retry = None;
                if final_error.is_some() {
                    self.turn_error_shown = true;
                    pop_superseded_attempt_row(view);
                }
                if let Some(restored_model) = restored_model {
                    view.push_entry(ChatEntry::Status {
                        text: format!("Primary provider recovered — back on {restored_model}"),
                        kind: StatusKind::Info,
                    });
                }
            }
            TurnUpdate::CompactionStart {
                reason,
                custom_instructions,
            } => {
                view.working = None;
                view.compaction_generation += 1;
                view.compaction = Some(CompactionState {
                    reason: CompactionReason::parse(&reason),
                    custom_instructions,
                    summary: String::new(),
                });
            }
            TurnUpdate::CompactionSummaryDelta { delta } => {
                if let Some(compaction) = view.compaction.as_mut() {
                    compaction.summary.push_str(&delta);
                }
            }
            TurnUpdate::CompactionEnd {
                reason,
                result,
                custom_instructions,
                aborted,
                error_message,
                error_severity,
            } => {
                view.compaction = None;
                if let Some(result) = result {
                    view.push_entry(ChatEntry::CompactionSummary {
                        summary: result
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        tokens_before: result
                            .get("tokensBefore")
                            .and_then(Value::as_u64)
                            .unwrap_or_default(),
                        custom_instructions,
                    });
                    self.compaction_settled = true;
                } else if reason == "manual" {
                    if aborted {
                        view.push_entry(ChatEntry::Status {
                            text: "\u{26a0} Error: Compaction cancelled".to_string(),
                            kind: StatusKind::Error,
                        });
                    } else if let Some(message) = error_message {
                        if error_severity.as_deref() == Some("warning") {
                            view.push_entry(ChatEntry::Status {
                                text: format!("\u{26a0} {message}"),
                                kind: StatusKind::Warning,
                            });
                        } else {
                            view.push_entry(ChatEntry::Status {
                                text: format!("\u{26a0} Error: {message}"),
                                kind: StatusKind::Error,
                            });
                        }
                    }
                }
            }
            TurnUpdate::Idle => {
                if !self.turn_active {
                    view.working = None;
                }
            }
            TurnUpdate::GoalUpdate(goal) => {
                self.apply_goal_update(goal, view);
            }
            TurnUpdate::BashStart {
                command,
                exclude_from_context,
                transient,
                run_id,
            } => {
                self.apply_bash_start(
                    &command,
                    exclude_from_context,
                    transient,
                    run_id.as_deref(),
                    view,
                );
            }
            TurnUpdate::BashOutput { chunk } => {
                self.apply_bash_output(&chunk, view);
            }
            TurnUpdate::BashEnd {
                exit_code,
                cancelled,
                truncated,
                full_output_path,
                error_message,
                transient,
                run_id,
            } => {
                self.apply_bash_end(
                    super::bash::BashEnded {
                        exit_code,
                        cancelled,
                        truncated,
                        full_output_path,
                        error_message,
                        transient,
                        run_id,
                    },
                    view,
                );
            }
            TurnUpdate::QueueUpdated {
                steering,
                follow_ups,
                starting,
                rlm_child_status,
                injected_prompts,
            } => {
                view.queued = crate::queued::QueuedMessages {
                    steering,
                    follow_ups,
                    starting,
                    rlm_child_status,
                    injected_prompts,
                };
                if let Some(selected) = self.queue_selection.selected() {
                    let (lane, index, text) =
                        (selected.lane, selected.index, selected.text.clone());
                    if let Some(draft) =
                        self.queue_selection
                            .refresh_at(&view.queued, lane, index, &text)
                    {
                        if view.editor.get_text() == text {
                            view.editor.set_text(&draft);
                        }
                    }
                }
                self.sync_queue_selection(view);
            }
            TurnUpdate::StatusUpdate => {}
        }
        self.dirty = true;
    }

    pub(super) fn interrupt_running_work(&self, view: &AgentView) {
        if let Some(run) = &self.trace_upload {
            run.cancel.cancel();
        }
        if view.compaction.is_some() {
            self.abort_compaction(view.compaction_generation);
        } else if self.turn_active {
            self.abort_turn();
        }
        if self.user_bash_running {
            self.abort_user_bash();
        }
    }

    fn apply_assistant_message(
        &mut self,
        message: &Value,
        streaming: bool,
        stream_event: Option<&Value>,
        view: &mut AgentView,
    ) {
        if let Some(event) = stream_event {
            Self::track_stream_activity(event, view);
        }
        let (blocks, tool_calls) = assistant_message_parts(message);
        let starts_message = stream_event
            .and_then(|event| event.get("type"))
            .and_then(Value::as_str)
            == Some("start");
        let usage_output = message
            .get("usage")
            .and_then(|usage| usage.get("output"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if streaming {
            if starts_message {
                self.working_tokens.start_message();
            }
            let content_chars: u64 = blocks
                .iter()
                .map(|block| match block {
                    MessageBlock::Text(text) | MessageBlock::Thinking(text) => {
                        text.chars().count() as u64
                    }
                })
                .sum();
            let current = self
                .working_tokens
                .apply_streaming(usage_output, content_chars);
            if let Some(working) = &mut view.working {
                working.tokens = working.tokens.max(current);
            }
        } else {
            self.working_tokens.settle(usage_output);
            self.record_speed_sample(message, view);
        }
        if let Some(text) = blocks.iter().rev().find_map(|block| match block {
            MessageBlock::Text(text) => Some(text.clone()),
            MessageBlock::Thinking(_) => None,
        }) {
            self.last_assistant_text = Some(text);
        }
        let has_tool_calls = !tool_calls.is_empty();
        if starts_message {
            self.streaming_index = None;
        }
        match self.streaming_index {
            Some(index) => {
                view.prepare_entry_mutation(index);
                if let Some(ChatEntry::Assistant(open)) = view.chat.get_mut(index) {
                    open.blocks = blocks;
                    open.has_tool_calls = has_tool_calls;
                    open.streaming = streaming;
                }
                view.mark_entry_stale(index);
            }
            None => {
                if !blocks.is_empty() {
                    view.push_entry(ChatEntry::Assistant(Box::new(
                        crate::chat::AssistantMessage {
                            blocks,
                            has_tool_calls,
                            streaming,
                            error: None,
                            aborted: false,
                        },
                    )));
                    self.streaming_index = Some(view.chat.len() - 1);
                }
            }
        }
        for (id, name, args) in &tool_calls {
            if !self.aborted_tools.contains(id) {
                crate::snapshot::apply_streamed_tool_card(view, id, name, args);
            }
            if starts_message {
                self.aborted_tools.remove(id);
            }
            if streaming && !starts_message && !self.aborted_tools.contains(id) {
                self.pending_tools.insert(id.clone());
            }
        }
        if !streaming {
            let open = self.streaming_index.take();
            self.finalize_assistant_error(message, &tool_calls, open, view);
        }
    }

    fn finalize_assistant_error(
        &mut self,
        message: &Value,
        tool_calls: &[(String, String, Value)],
        open: Option<usize>,
        view: &mut AgentView,
    ) {
        let stop_reason = message.get("stopReason").and_then(Value::as_str);
        let abort_text = if stop_reason == Some("aborted") {
            Some(crate::chat::live_abort_text(
                view.retry.as_ref().map_or(0, |retry| retry.attempt),
                view.working_since.map(|since| since.elapsed().as_secs()),
            ))
        } else {
            None
        };
        if abort_text.is_some() || stop_reason == Some("error") {
            let settle_text = abort_text.clone().unwrap_or_else(|| {
                message
                    .get("errorMessage")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .unwrap_or("Error")
                    .to_string()
            });
            crate::snapshot::settle_pending_tool_cards(
                view,
                &mut self.pending_tools,
                &mut self.aborted_tools,
                &settle_text,
            );
        }
        let Some(error) = crate::snapshot::assistant_error_row(message, tool_calls) else {
            return;
        };
        let error = match abort_text {
            Some(text) => crate::snapshot::AssistantErrorRow {
                text,
                aborted: true,
            },
            None => error,
        };
        self.turn_error_shown = true;
        if let Some(index) = open {
            view.prepare_entry_mutation(index);
            if let Some(ChatEntry::Assistant(entry)) = view.chat.get_mut(index) {
                entry.error = Some(error.text);
                entry.aborted = error.aborted;
                view.mark_entry_stale(index);
                return;
            }
        }
        view.push_entry(ChatEntry::Assistant(Box::new(
            crate::chat::AssistantMessage {
                blocks: Vec::new(),
                has_tool_calls: false,
                streaming: false,
                error: Some(error.text),
                aborted: error.aborted,
            },
        )));
    }

    fn apply_tool_result(
        &mut self,
        tool_call_id: &str,
        result: &Value,
        is_error: bool,
        partial: bool,
        view: &mut AgentView,
    ) -> bool {
        let result = ToolResultView {
            content: result
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            details: result.get("details").cloned().unwrap_or(Value::Null),
            is_error,
        };
        let card_index = view
            .chat
            .iter()
            .rposition(|entry| matches!(entry, ChatEntry::Tool(card) if card.id == tool_call_id));
        if let Some(index) = card_index {
            view.prepare_entry_mutation(index);
            if let Some(ChatEntry::Tool(card)) = view.chat.get_mut(index) {
                if self.aborted_tools.contains(tool_call_id) || card.aborted {
                    return false;
                }
                card.result = Some(result);
                card.result_partial = partial;
                if !partial {
                    card.ended_at = Some(std::time::Instant::now());
                    self.pending_tools.remove(tool_call_id);
                    self.track_ipython_bash_rendered(card);
                }
                view.mark_entry_stale(index);
                return true;
            }
        }
        false
    }

    fn track_ipython_bash_rendered(&self, card: &crate::tool_card::ToolCallCard) {
        if !phoenix_agent_types::ai::is_python_tool_name(&card.name) {
            return;
        }
        let Some(stats) = crate::tool_card::ipython::bash_dominated_stats(card) else {
            return;
        };
        let Some(telemetry) = self.telemetry.clone() else {
            return;
        };
        tokio::spawn(async move {
            telemetry
                .ipython_bash_rendered(stats.bash_lines, stats.cell_lines, stats.count)
                .await;
        });
    }

    fn set_working_activity(activity: &'static str, download: bool, view: &mut AgentView) {
        if let Some(working) = &mut view.working {
            working.activity = activity;
            working.download = download;
        }
    }
}
