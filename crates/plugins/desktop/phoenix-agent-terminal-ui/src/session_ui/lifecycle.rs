use super::{
    attach_capabilities, attach_data_from_response, create_session, last_assistant_text_of, mpsc,
    reconstruct, resume_hint_from_stats, ActivityUpdates, AgentView, AttachData, BTreeMap, ChatEntry,
    CompactionAbortNote, Context, DaemonClient, DaemonCommand, DockFold, Duration, GoalView,
    HashSet, InteractiveOptions, LoaderTokenTracker, Map, ModelCatalogUpdate, PromptOrder,
    PromptSubmitNote, ReattachOutcome, RebuildKind, RecoveryKind, ReloadNote, Result, ResyncBash,
    SessionSelection, SessionUi, SessionUiChannels, ShareNote, TranscriptPageNote, UpdateNote,
    Value, EXIT_DETACH_TIMEOUT_MS, EXIT_STATS_TIMEOUT_MS, UI_REQUEST_TIMEOUT_MS,
};

impl SessionUi {
    pub(crate) async fn open(
        client: DaemonClient,
        options: &InteractiveOptions,
        channels: SessionUiChannels,
    ) -> Result<SessionUi> {
        let SessionUiChannels {
            notes,
            compaction_abort_notes,
            prompt_notes,
            share_notes,
            reload_notes,
            update_notes,
            traces_upload_notes,
            catalog_updates,
            auth_panel_notes,
            activity_updates,
            page_notes,
        } = channels;
        let active_session_id = match &options.session {
            SessionSelection::New => create_session(&client, options, None).await?,
            SessionSelection::NewChild { rlm_depth, .. } => {
                let id = create_session(&client, options, None).await?;
                if let Some(telemetry) = options.telemetry.clone() {
                    let depth = *rlm_depth;
                    tokio::spawn(async move {
                        telemetry.scoped_agent_created(depth).await;
                    });
                }
                id
            }
            SessionSelection::Attach(id) => id.clone(),
            SessionSelection::Resume(_) => {
                create_session(&client, options, Some(&options.session)).await?
            }
        };
        let (orders_tx, orders_rx) = mpsc::unbounded_channel::<PromptOrder>();
        tokio::spawn(Self::prompt_submit_worker(orders_rx, prompt_notes.clone()));
        let mut session = SessionUi {
            client,
            active_session_id: String::new(),
            session_id: String::new(),
            attach_event_generation: String::new(),
            attach_event_sequence: 0,
            last_event_sequence: 0,
            attach_cursor_present: false,
            session_name: None,
            cwd: options.cwd.clone(),
            session_dir: options.session_dir.clone(),
            script_path: options.script_path.clone(),
            model_selection: options.model_selection.clone(),
            models: options.models.clone(),
            model_catalog: options.model_catalog.clone(),
            model_configured_providers: options.model_configured_providers.clone(),
            model_recent_models: options.model_recent_models.clone(),
            default_thinking_level: options.default_thinking_level.clone(),
            models_fetched_at: None,
            catalog_updates,
            heartbeat_updates: activity_updates.heartbeats,
            telemetry_disabled: options.telemetry_disabled,
            code_block_indent: options.code_block_indent.clone(),
            tree_filter_mode: crate::tree_list::filter_mode_from_str(&options.tree_filter_mode),
            branch_summary_skip_prompt: options.branch_summary_skip_prompt,
            last_status_index: None,
            show_images: options.show_images,
            fullscreen_mouse: options.fullscreen_mouse,
            service_tier: None,
            pending_model_fallback_message: None,
            pending_replay_notice: None,
            speed_display_enabled: false,
            speed_stats: None,
            client_settings: options.client_settings.clone(),
            anthropic_subscription_warning_shown: false,
            anthropic_warning_mark_pending: std::sync::Arc::default(),
            active_side_question_id: None,
            side_question_counter: 0,
            share: None,
            reload: None,
            reload_notes,
            share_notes,
            trace_upload: None,
            traces_upload_notes,
            pending_traces_login: None,
            traces_login_run: None,
            traces_login_gen: 0,
            pasted_images: BTreeMap::default(),
            next_image_marker_id: 1,
            pending_snapshot: None,
            stream_snapshot: None,
            trim_after_frame: false,
            pending_model: None,
            pending_model_provider: None,
            pending_thinking_suffix: None,
            pending_queue: None,
            queue_selection: crate::queued::QueueSelection::default(),
            context: None,
            list_rows: Vec::new(),
            turn_active: false,
            turn_ends_seen: 0,
            last_prompt_turn_end: 0,
            steering_mode: "all".to_string(),
            streaming_index: None,
            working_tokens: LoaderTokenTracker::default(),
            turn_error_shown: false,
            pending_tools: HashSet::default(),
            aborted_tools: HashSet::default(),
            last_assistant_text: None,
            osc_sink: crate::clipboard::OscSink::Stdout,
            pending_confirm: None,
            traces: options.traces.clone(),
            provider_auth: options.provider_auth.clone(),
            pending_model_sign_in: None,
            auth_panel_notes,
            auth_panel_cancel: None,
            update_commands: options.update_commands.clone(),
            update_notes,
            update_in_flight: false,
            exit_requested: false,
            open_agents_view: false,
            scoped_agents_view: None,
            roster: Vec::new(),
            roster_error: None,
            heartbeat_catalog: Vec::new(),
            heartbeat_refresh_in_flight: false,
            heartbeat_refresh_queued: false,
            heartbeat_refresh_epoch: 0,
            command_updates: activity_updates.commands,
            command_refresh_epoch: 0,
            skill_commands_cache: Vec::new(),
            bash_activities: serde_json::json!({"activities": []}),
            bash_list_epoch: 0,
            bash_updates: activity_updates.bash,
            factory_graph: serde_json::json!({"runs": []}),
            factory_view_session: None,
            factory_refresh_in_flight: false,
            factory_refresh_queued: false,
            factory_list_epoch: 0,
            factory_updates: activity_updates.factory,
            factory_selected_run: None,
            subagents_focused: false,
            activity_group: crate::chrome::ActivityGroup::Subagents,
            subagent_counts: crate::subagents::SubagentCounts::default(),
            session_file: None,
            pending_selection: None,
            return_to_agents_view: !options.no_session,
            panel_returns_to_agents_view: false,
            client_auth: options.client_auth.clone(),
            keybindings: options.keybindings.clone(),
            prompt_stash: options.prompt_stash.clone(),
            stash_session_id: String::new(),
            dirty: true,
            ctrl_c_hint_until: None,
            goal_view: GoalView::new(),
            notes,
            compaction_abort_notes,
            prompt_orders: orders_tx,
            input_submission_generation: 0,
            prompt_in_flight: 0,
            compaction_settled: false,
            window: super::window::TranscriptWindow::default(),
            page_notes,
            telemetry: options.telemetry.clone(),
            scroll_adoption_emitted: false,
            exit_reason: "daemon_closed",
            reconnect: None,
            daemon_closing_notice: None,
            transport_lost: None,
            pending_rebind: None,
            reconnection_failed: None,
            exit_guard: crate::exit_guard::ExitGuard::new(),
            escape_repeat_action: None,
            escape_repeat_until: None,
            escape_tree_shortcut_spent: false,
            user_bash_running: false,
            user_bash_card: None,
            user_bash_started_at: None,
            user_bash_counter: 0,
            resync_bash: None,
            loader_anchor_ms: None,
            side_bash: None,
            side_bash_discarded: None,
            side_bash_counter: 0,
            suspend_requested: false,
            external_editor_request: None,
            pending_mcp_auth: None,
            picker_restored_draft: false,
            suspend_adoption_emitted: false,
            selection_auto_scroll: None,
            selection_adoption_emitted: false,
            copies: Vec::new(),
            pressed_hyperlink: None,
            left_mouse_dragged: false,
            opened_urls: Vec::new(),
            pressed_click: None,
            click_adoption_emitted: false,
        };
        session
            .attach_session(&active_session_id, DockFold::FirstFrame)
            .await
            .with_context(|| format!("attaching session {active_session_id}"))?;
        session.subagents_focused = options.restore_dock_focus;
        Ok(session)
    }

    pub(crate) async fn reattach_after_recovery(
        &mut self,
        client: DaemonClient,
        view: &mut AgentView,
        kind: RecoveryKind,
    ) -> Result<ReattachOutcome> {
        const REATTACH_BUDGET: Duration = Duration::from_secs(30);
        let hello_resume = client
            .hello()
            .get("updateResume")
            .cloned()
            .unwrap_or(Value::Null);
        let complete = hello_resume.get("complete").and_then(Value::as_bool);
        let update_id = hello_resume
            .get("updateId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        self.client = client;
        let durable = self.session_id.clone();
        if durable.is_empty() {
            self.client.hard_close();
            anyhow::bail!("the session's durable id is unknown; cannot reattach");
        }
        let anchor = self.reader_anchor(view);
        let attach = tokio::time::timeout(
            REATTACH_BUDGET,
            self.attach_session(&durable, DockFold::Held),
        )
        .await;
        match attach {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                self.client.hard_close();
                let what = match kind {
                    RecoveryKind::Update => "after the update",
                    RecoveryKind::Lost | RecoveryKind::Shutdown => "after the restart",
                };
                return Err(error.context(format!("reattaching session {durable} {what}")));
            }
            Err(_) => {
                self.client.hard_close();
                return Ok(ReattachOutcome::AttachBudgetExceeded);
            }
        }
        self.resync_view(anchor, view).await;
        match kind {
            RecoveryKind::Update => match complete {
                Some(false) => view.push_entry(crate::chat::ChatEntry::Status {
                    text: "Reconnected — the daemon is finishing its restore; queued work resumes when the session comes up.".to_string(),
                    kind: crate::chat::StatusKind::Info,
                }),
                _ => view.push_entry(crate::chat::ChatEntry::Status {
                    text: format!(
                        "Reconnected to Phoenix (update {update_id}) — your session and queued work resumed."
                    ),
                    kind: crate::chat::StatusKind::Info,
                }),
            },
            RecoveryKind::Lost | RecoveryKind::Shutdown => {
                let daemon_version = self
                    .client
                    .hello()
                    .get("appVersion")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let (text, status_kind) = crate::daemon_reconnect::reconnect_banner(
                    daemon_version.as_deref(),
                    env!("CARGO_PKG_VERSION"),
                );
                view.push_entry(crate::chat::ChatEntry::Status {
                    text,
                    kind: status_kind,
                });
            }
        }
        self.dirty = true;
        Ok(ReattachOutcome::Attached)
    }

    pub(crate) async fn attach_session(
        &mut self,
        active_session_id: &str,
        dock_fold: DockFold,
    ) -> Result<()> {
        let previous = self.active_session_id.clone();
        if self
            .client
            .direct_session_id()
            .is_some_and(|direct| direct != active_session_id)
        {
            self.client.drop_direct();
        }
        let client_env = {
            let env = phoenix_agent_types::daemon::herdr_env::collect_client_env(|key| {
                std::env::var(key).ok()
            });
            (!env.is_empty()).then_some(env)
        };
        let attach_command = |session_id: &str| DaemonCommand::Attach {
            id: None,
            active_session_id: session_id.to_string(),
            client_id: None,
            capabilities: Some(attach_capabilities()),
            resume_cursor: None,
            telemetry_disabled: self.telemetry_disabled.filter(|disabled| *disabled),
            recovery_config: None,
            env: client_env.clone(),
            launch_env: None,
            rest: Map::default(),
        };
        let direct_attached = self
            .client
            .upgrade_direct(active_session_id)
            .await
            .unwrap_or(false);
        let attached = match self
            .client
            .request_ok(attach_command(active_session_id))
            .await
        {
            Ok(data) => data,
            Err(error) => {
                if !direct_attached {
                    return Err(error);
                }
                self.client.drop_direct();
                self.client
                    .request_ok(attach_command(active_session_id))
                    .await?
            }
        };
        let data = attached;
        let attach = attach_data_from_response(data)?;
        let state = attach.snapshot.get("state");
        let resync_bash = ResyncBash {
            was_running: self.user_bash_running,
            snap_running: state
                .and_then(|state| state.get("isBashRunning"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            snap_streaming: state
                .and_then(|state| state.get("isStreaming"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        };
        self.user_bash_running = resync_bash.snap_running;
        self.resync_bash = Some(resync_bash);
        let mounted_session_changes = previous != attach.active_session_id;
        self.active_session_id = attach.active_session_id.clone();
        if !previous.is_empty() && previous != self.active_session_id {
            let _ = self
                .bounded_request(
                    Duration::from_millis(UI_REQUEST_TIMEOUT_MS),
                    DaemonCommand::Detach {
                        id: None,
                        active_session_id: Some(previous),
                        rest: Map::default(),
                    },
                )
                .await;
        }
        if mounted_session_changes {
            self.turn_ends_seen = 0;
            self.last_prompt_turn_end = 0;
        }
        self.stage_attach_data(&attach);
        self.roster.clear();
        self.subagents_focused = false;
        self.subscribe_roster().await;
        match dock_fold {
            DockFold::FirstFrame | DockFold::Fresh => self.heartbeat_catalog.clear(),
            DockFold::Held => {}
        }
        match dock_fold {
            DockFold::FirstFrame => self.fetch_heartbeat_catalog().await,
            DockFold::Fresh | DockFold::Held => self.spawn_heartbeat_refresh(),
        }
        self.spawn_command_catalog_refresh();
        match dock_fold {
            DockFold::FirstFrame | DockFold::Fresh => {
                self.bash_activities = serde_json::json!({"activities": []});
                self.factory_graph = serde_json::json!({"runs": []});
            }
            DockFold::Held => {}
        }
        self.activity_group = crate::chrome::ActivityGroup::Subagents;
        match dock_fold {
            DockFold::FirstFrame => self.fetch_bash_activities().await,
            DockFold::Fresh | DockFold::Held => self.spawn_bash_activity_refresh(),
        }
        self.spawn_factory_refresh();
        Ok(())
    }

    /// Stage a decoded attach answer into the pending state consumed by
    /// [`Self::rebuild_view`]. Shared by the attach request and by the
    /// attach/resync frames the daemon pushes.
    pub(crate) fn stage_attach_data(&mut self, attach: &AttachData) {
        let reconstructed = reconstruct(attach);
        self.stream_snapshot = None;
        self.session_id = reconstructed.session_id;
        self.attach_event_generation
            .clone_from(&reconstructed.event_generation);
        self.attach_event_sequence = reconstructed.last_event_sequence;
        self.last_event_sequence = reconstructed.last_event_sequence;
        self.attach_cursor_present = reconstructed.cursor_present;
        self.daemon_closing_notice = None;
        self.session_name.clone_from(&reconstructed.session_name);
        self.service_tier.clone_from(&reconstructed.service_tier);
        self.pending_model_fallback_message = reconstructed.model_fallback_message;
        self.pending_replay_notice = attach.replay_gap_notice();
        self.session_file = attach
            .snapshot
            .get("state")
            .and_then(|state| state.get("sessionFile"))
            .and_then(Value::as_str)
            .filter(|file| !file.is_empty())
            .map(str::to_string);
        self.pending_model = reconstructed.model_id;
        self.pending_model_provider = reconstructed.model_provider;
        self.pending_thinking_suffix = reconstructed.thinking_suffix;
        self.context = reconstructed.context_usage;
        self.last_assistant_text = last_assistant_text_of(&reconstructed.chat);
        self.pending_queue = Some(reconstructed.queued);
        self.pending_snapshot = Some(reconstructed.chat);
        self.loader_anchor_ms = reconstructed.last_user_prompt_ms;
        self.goal_view.seed(reconstructed.goal.unwrap_or_default());
        let streaming = attach.snapshot.get("state").is_some_and(|state| {
            ["isStreaming", "isCompacting"]
                .iter()
                .any(|flag| state.get(flag).and_then(Value::as_bool).unwrap_or(false))
        });
        self.turn_active = streaming;
        self.streaming_index = None;
        let stash_session_id = self.session_id.clone();
        self.bind_prompt_stash_session(&stash_session_id);
        phoenix_agent_types::memory_release::trim_freed_heap();
        self.trim_after_frame = true;
        self.window.reset(
            attach.snapshot["state"]["leafId"]
                .as_str()
                .map(str::to_owned),
            reconstructed.history_before_entry_id,
            reconstructed.backfill_seam,
        );
    }

    pub(super) fn loader_anchor_instant(prompt_ms: u64) -> Option<std::time::Instant> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_millis() as u64)
            .unwrap_or_default();
        let age = now_ms.checked_sub(prompt_ms)?;
        std::time::Instant::now().checked_sub(std::time::Duration::from_millis(age))
    }

    pub(crate) fn replace_transcript(&mut self, entries: Vec<ChatEntry>, view: &mut AgentView) {
        view.clear_chat();
        self.last_status_index = None;
        self.pressed_click = None;
        self.pending_tools.clear();
        self.aborted_tools.clear();
        for entry in entries {
            view.push_entry(entry);
        }
        for entry in &view.chat {
            if let ChatEntry::Tool(card) = entry {
                if card.result.is_none() || card.result_partial {
                    self.pending_tools.insert(card.id.clone());
                }
            }
        }
    }

    pub(crate) fn rebuild_view(&mut self, view: &mut AgentView, kind: &RebuildKind) {
        let resync_bash = self.resync_bash.take();
        let held_bash = matches!(kind, RebuildKind::Resync)
            .then(|| std::mem::take(&mut view.pending_bash))
            .unwrap_or_default();
        if matches!(kind, RebuildKind::Rebind) {
            view.bash_view = None;
            if self
                .factory_view_session
                .as_deref()
                .is_some_and(|session| session != self.session_id)
            {
                view.factory_view = None;
                self.factory_selected_run = None;
                self.factory_view_session = None;
                self.factory_graph = serde_json::json!({"runs": []});
            }
            self.panel_returns_to_agents_view &= view.factory_view.is_some();
            view.goal_panel = None;
            view.info_panel = None;
            self.speed_stats = None;
            view.chrome.speed_text = None;
        }
        let snapshot = self.pending_snapshot.take().unwrap_or_default();
        self.replace_transcript(snapshot, view);
        if let Some(message) = self.pending_model_fallback_message.take() {
            view.push_entry(ChatEntry::Status {
                text: format!("\u{26a0} {message}"),
                kind: crate::chat::StatusKind::Warning,
            });
            self.last_status_index = None;
        }
        if let Some(message) = self.pending_replay_notice.take() {
            view.push_entry(ChatEntry::Status {
                text: message,
                kind: crate::chat::StatusKind::Warning,
            });
            self.last_status_index = None;
        }
        if let Some(error) = self.roster_error.clone() {
            view.push_entry(ChatEntry::Status {
                text: format!(
                    "\u{26a0} The subagent roster is unavailable ({error}). Subagent counts and cost are unknown, not zero."
                ),
                kind: crate::chat::StatusKind::Warning,
            });
            self.last_status_index = None;
        }
        if let Some(model) = self.pending_model.take() {
            view.chrome.model_id = Some(model);
            view.chrome.model_provider = self.pending_model_provider.take();
        }
        view.chrome.service_tier.clone_from(&self.service_tier);
        view.chrome.thinking_suffix = self.pending_thinking_suffix.take();
        view.queued = self.pending_queue.take().unwrap_or_default();
        let _ = self.queue_selection.reset();
        view.queue_selected = None;
        view.chrome.chat_name = self.session_display();
        view.chrome.context = self.context;
        self.goal_view.reset_row_tracking();
        self.sync_goal_tray(view);
        self.sync_activity_dock(view);
        view.pending_bash = held_bash;
        match kind {
            RebuildKind::Rebind => {
                self.user_bash_card = None;
                self.user_bash_started_at = None;
            }
            RebuildKind::Resync => {
                if let Some(resync) = resync_bash {
                    let bash_finished = resync.was_running && !resync.snap_running;
                    if bash_finished {
                        if let Some(card_id) = self.user_bash_card.take() {
                            if let Some(index) = view.chat.iter().position(|entry| {
                                matches!(entry, ChatEntry::BashExecution(card) if card.id == card_id)
                            }) {
                                if let Some(ChatEntry::BashExecution(card)) =
                                    view.chat.get_mut(index)
                                {
                                    card.set_complete(None, false, false, None);
                                }
                                view.mark_entry_stale(index);
                            } else if let Some(card) = view
                                .pending_bash
                                .iter_mut()
                                .find(|card| card.id == card_id)
                            {
                                card.set_complete(None, false, false, None);
                            }
                            self.user_bash_started_at = None;
                            if !resync.snap_streaming {
                                Self::flush_pending_bash(view);
                            }
                        }
                        if self.side_bash.take().is_some() {
                            if let Some(pane) = view.side_pane.as_mut() {
                                if let Some(bash) = pane.bash.as_mut() {
                                    bash.running = false;
                                }
                            }
                        }
                        self.side_bash_discarded = None;
                    }
                }
            }
        }
        if self.turn_active {
            let anchor = self
                .loader_anchor_ms
                .and_then(Self::loader_anchor_instant)
                .unwrap_or_else(std::time::Instant::now);
            self.start_loader_at(view, anchor);
        } else {
            view.working = None;
        }
        view.follow();
        if let Some(picker) = view.heartbeats_picker.as_mut() {
            picker.apply_catalog(self.heartbeat_catalog.clone(), None);
        }
        view.splash_suppressed = !view.chat.is_empty();
        self.dirty = true;
    }

    pub(crate) async fn refresh_stats(&mut self) {
        let Ok(data) = self
            .bounded_request(
                Duration::from_millis(UI_REQUEST_TIMEOUT_MS),
                DaemonCommand::GetSessionStats {
                    id: None,
                    active_session_id: self.active_session_id.clone(),
                    rest: Map::default(),
                },
            )
            .await
        else {
            return;
        };
        self.context = data
            .get("contextUsage")
            .and_then(crate::chrome::ContextUsage::from_wire);
        self.dirty = true;
    }

    pub(crate) fn detach_for_handoff(&self) {
        let client = self.client.clone();
        let active_session_id = self.active_session_id.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(
                Duration::from_millis(EXIT_DETACH_TIMEOUT_MS),
                client.request_ok(DaemonCommand::Detach {
                    id: None,
                    active_session_id: Some(active_session_id),
                    rest: Map::default(),
                }),
            )
            .await;
            client.close();
        });
    }

    pub(crate) async fn detach_for_exit(&self) {
        let _ = tokio::time::timeout(
            Duration::from_millis(EXIT_DETACH_TIMEOUT_MS),
            self.client.request_ok(DaemonCommand::Detach {
                id: None,
                active_session_id: Some(self.active_session_id.clone()),
                rest: Map::default(),
            }),
        )
        .await;
    }

    pub(crate) async fn exit_resume_hint(&self) -> Option<String> {
        let stats = tokio::time::timeout(
            Duration::from_millis(EXIT_STATS_TIMEOUT_MS),
            self.client.request_ok(DaemonCommand::GetSessionStats {
                id: None,
                active_session_id: self.active_session_id.clone(),
                rest: Map::default(),
            }),
        )
        .await;
        resume_hint_from_stats(&stats.ok()?.ok()?)
    }
}

#[cfg(all(test, unix))]
mod backfill_tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    async fn mock_session(
        socket: &std::path::Path,
        backfill_tx: mpsc::UnboundedSender<TranscriptPageNote>,
    ) -> (SessionUi, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::UnixListener::bind(socket).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            write.write_all(b"{\"type\":\"daemon_hello\",\"protocol\":{\"name\":\"phoenix-agent.daemon\",\"version\":7},\"serverCapabilities\":[],\"clientId\":\"mock\"}\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                let request: Value = serde_json::from_str(&line).unwrap();
                let kind = request["command"]["type"].as_str().unwrap();
                let data = match kind {
                    "attach" => json!({
                        "activeSessionId": "s1", "snapshot": {
                            "activeSessionId": "s1", "summary": {"id": "s1", "cwd": "/tmp"},
                            "state": {"sessionId": "s1", "cwd": "/tmp", "isStreaming": false},
                            "messages": [], "historyBefore": 1, "lastEventSequence": 0,
                        }, "replay": {"status": "complete", "toSequence": 0},
                        "lastEventSequence": 0,
                    }),
                    "get_messages" => {
                        json!({"messages": [{"role": "user", "content": "rebuilt transcript", "timestamp": 1}]})
                    }
                    _ => json!({}),
                };
                let mut reply = serde_json::to_vec(&json!({
                    "type": "response", "id": request["id"], "command": kind,
                    "success": true, "data": data,
                }))
                .unwrap();
                reply.push(b'\n');
                write.write_all(&reply).await.unwrap();
            }
        });
        let mut options =
            crate::interactive::tests::options(crate::interactive::ModelSelection::default());
        options.socket_path = socket.to_path_buf();
        options.session = SessionSelection::Attach("s1".to_string());
        let (client, _events) = DaemonClient::connect(socket).await.unwrap();
        let session = SessionUi::open(
            client,
            &options,
            SessionUiChannels {
                notes: mpsc::unbounded_channel().0,
                compaction_abort_notes: mpsc::unbounded_channel().0,
                prompt_notes: mpsc::unbounded_channel().0,
                share_notes: mpsc::unbounded_channel().0,
                reload_notes: mpsc::unbounded_channel().0,
                update_notes: mpsc::unbounded_channel().0,
                traces_upload_notes: mpsc::unbounded_channel().0,
                catalog_updates: mpsc::unbounded_channel().0,
                auth_panel_notes: mpsc::unbounded_channel().0,
                activity_updates: ActivityUpdates {
                    heartbeats: mpsc::unbounded_channel().0,
                    bash: mpsc::unbounded_channel().0,
                    factory: mpsc::unbounded_channel().0,
                    commands: mpsc::unbounded_channel().0,
                },
                page_notes: backfill_tx,
            },
        )
        .await
        .unwrap();
        (session, server)
    }

    #[tokio::test]
    async fn a_rebind_drops_the_agents_view_panel_return() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("panel.sock");
            let (mut session, server) = mock_session(&socket, mpsc::unbounded_channel().0).await;
            let mut view = AgentView::new(crate::theme::Theme::builtin(
                "phoenix",
                crate::theme::ColorMode::TrueColor,
            ));
            session.open_agents_view_panel(
                crate::interactive::SessionPanel::Shells { shell_id: None },
                &mut view,
            );
            session.rebuild_view(&mut view, &RebuildKind::Rebind);
            assert!(view.bash_view.is_none(), "the rebind tore the panel down");
            session.open_bash_view(&mut view);
            let esc = crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc,
                crossterm::event::KeyModifiers::NONE,
            );
            session.handle_bash_view_key(esc, &mut view).unwrap();
            assert!(view.bash_view.is_none(), "Esc closed the dock's panel");
            assert!(
                !session.open_agents_view && !session.exit_requested,
                "the dock's panel closes to the dock"
            );
            drop(session);
            server.abort();
        })
        .await
        .expect("mock session open, rebind and panel close complete within ten seconds");
    }

    #[tokio::test]
    async fn an_agents_view_shell_open_selects_its_shell() {
        tokio::time::timeout(Duration::from_secs(10), async {
            let dir = tempfile::tempdir().unwrap();
            let socket = dir.path().join("shell.sock");
            let (mut session, server) = mock_session(&socket, mpsc::unbounded_channel().0).await;
            let shells = json!({"activities": [
                {"id": "a", "command": "cargo build", "status": "running"},
                {"id": "s2", "command": "sleep 600", "status": "running"},
            ]});
            for preloaded in [true, false] {
                let theme =
                    || crate::theme::Theme::builtin("phoenix", crate::theme::ColorMode::TrueColor);
                let mut view = AgentView::new(theme());
                session.bash_activities = if preloaded {
                    shells.clone()
                } else {
                    json!({"activities": []})
                };
                session.open_agents_view_panel(
                    crate::interactive::SessionPanel::Shells {
                        shell_id: Some("s2".to_string()),
                    },
                    &mut view,
                );
                if !preloaded {
                    session.apply_bash_activity(
                        crate::session_ui::bash::BashActivityUpdate::List {
                            session: session.active_session_id.clone(),
                            epoch: session.bash_list_epoch,
                            data: shells.clone(),
                        },
                        &mut view,
                    );
                }
                let lines = view.bash_view.as_ref().expect("the Bash panel").render(
                    &theme(),
                    80,
                    view.editor.keybindings(),
                );
                let selected = lines
                    .iter()
                    .map(|line| {
                        line.iter()
                            .map(|span| span.content.as_str())
                            .collect::<String>()
                    })
                    .find(|text| text.starts_with('\u{203a}'))
                    .expect("a selected row");
                assert!(
                    selected.contains("sleep 600"),
                    "preloaded {preloaded}: {selected}"
                );
            }
            drop(session);
            server.abort();
        })
        .await
        .expect("mock session open and both panel opens complete within ten seconds");
    }

    #[tokio::test]
    async fn an_attach_summary_model_fallback_warns_at_the_session_open() {
        tokio::time::timeout(Duration::from_secs(10), async {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("fallback.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            write.write_all(b"{\"type\":\"daemon_hello\",\"protocol\":{\"name\":\"phoenix-agent.daemon\",\"version\":7},\"serverCapabilities\":[],\"clientId\":\"mock\"}\n").await.unwrap();
            let mut lines = BufReader::new(read).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                let request: Value = serde_json::from_str(&line).unwrap();
                let kind = request["command"]["type"].as_str().unwrap();
                let data = match kind {
                    "attach" => json!({
                        "activeSessionId": "s1", "snapshot": {
                            "activeSessionId": "s1",
                            "summary": {
                                "id": "s1", "cwd": "/tmp",
                                "modelFallbackMessage":
                                    "Default model phoenix-inference/internal/glm-5.3-fast is not available. Using phoenix-inference/z-ai/glm-5.3",
                            },
                            "state": {"sessionId": "s1", "cwd": "/tmp", "isStreaming": false},
                            "messages": [], "lastEventSequence": 0,
                        }, "replay": {"status": "complete", "toSequence": 0},
                        "lastEventSequence": 0,
                    }),
                    _ => json!({}),
                };
                let mut reply = serde_json::to_vec(&json!({
                    "type": "response", "id": request["id"], "command": kind,
                    "success": true, "data": data,
                }))
                .unwrap();
                reply.push(b'\n');
                write.write_all(&reply).await.unwrap();
            }
        });
        let mut options =
            crate::interactive::tests::options(crate::interactive::ModelSelection::default());
        options.socket_path = socket.clone();
        options.session = SessionSelection::Attach("s1".to_string());
        let (client, _events) = DaemonClient::connect(&socket).await.unwrap();
        let mut session = SessionUi::open(
            client,
            &options,
            SessionUiChannels {
                notes: mpsc::unbounded_channel().0,
                compaction_abort_notes: mpsc::unbounded_channel().0,
                prompt_notes: mpsc::unbounded_channel().0,
                share_notes: mpsc::unbounded_channel().0,
                reload_notes: mpsc::unbounded_channel().0,
                update_notes: mpsc::unbounded_channel().0,
                traces_upload_notes: mpsc::unbounded_channel().0,
                catalog_updates: mpsc::unbounded_channel().0,
                auth_panel_notes: mpsc::unbounded_channel().0,
                activity_updates: ActivityUpdates {
                    heartbeats: mpsc::unbounded_channel().0,
                    bash: mpsc::unbounded_channel().0,
                    factory: mpsc::unbounded_channel().0,
                    commands: mpsc::unbounded_channel().0,
                },
                page_notes: mpsc::unbounded_channel().0,
            },
        )
        .await
        .unwrap();
        let mut view = AgentView::new(crate::theme::Theme::builtin(
            "phoenix",
            crate::theme::ColorMode::TrueColor,
        ));
        session.rebuild_view(&mut view, &RebuildKind::Rebind);
        let warnings: Vec<String> = view
            .chat
            .iter()
            .filter_map(|entry| match entry {
                ChatEntry::Status { text, kind } if *kind == crate::chat::StatusKind::Warning => {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            warnings,
            vec!["\u{26a0} Default model phoenix-inference/internal/glm-5.3-fast is not available. Using phoenix-inference/z-ai/glm-5.3".to_string()],
            "the startup fallback warns once at the open"
        );
        session.rebuild_view(&mut view, &RebuildKind::Resync);
        assert!(
            view.chat
                .iter()
                .all(|entry| !matches!(entry, ChatEntry::Status { kind: crate::chat::StatusKind::Warning, .. })),
            "a second rebuild adds no second warning"
        );
        drop(session);
        server.abort();
        }).await.expect("mock session open, warning rebuild complete within ten seconds");
    }
}
