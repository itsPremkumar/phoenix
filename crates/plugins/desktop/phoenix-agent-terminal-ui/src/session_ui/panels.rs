use super::{
    key_event_to_id, mpsc, paused_heartbeat_count, picker_viewport_rows, tray_goal_label,
    AgentView, BashActivityUpdate, CommandCatalogUpdate, DaemonCommand, DockFocusSource,
    FactoryUpdate, GoalPanel, HeartbeatsUpdate, InfoContent, InfoPanelAction, KeyEvent, Map,
    Result, SessionUi, Value,
};
use phoenix_agent_types::daemon::DaemonResponse;

/// How often a failed roster subscription is retried before it is reported.
const ROSTER_SUBSCRIBE_ATTEMPTS: u32 = 3;
const ROSTER_SUBSCRIBE_BACKOFF_MS: u64 = 200;

pub(crate) struct ActivityUpdates {
    pub heartbeats: mpsc::UnboundedSender<HeartbeatsUpdate>,
    pub bash: mpsc::UnboundedSender<BashActivityUpdate>,
    pub factory: mpsc::UnboundedSender<FactoryUpdate>,
    pub commands: mpsc::UnboundedSender<CommandCatalogUpdate>,
}

/// A subscribe answer is either a roster or a reason it is unknown.
fn roster_from_response(response: DaemonResponse) -> std::result::Result<Vec<Value>, String> {
    if !response.success {
        return Err(response
            .error
            .filter(|error| !error.is_empty())
            .unwrap_or_else(|| "the daemon refused the roster subscription".to_string()));
    }
    Ok(response
        .data
        .as_ref()
        .and_then(|data| data.get("roster"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

impl SessionUi {
    pub(super) async fn subscribe_roster(&mut self) {
        let mut last_error = None;
        for attempt in 1..=ROSTER_SUBSCRIBE_ATTEMPTS {
            if attempt > 1 {
                tokio::time::sleep(std::time::Duration::from_millis(
                    ROSTER_SUBSCRIBE_BACKOFF_MS * u64::from(attempt - 1),
                ))
                .await;
            }
            let answer = self
                .client
                .request(DaemonCommand::RosterSubscribe {
                    id: None,
                    rest: Map::default(),
                })
                .await;
            match answer {
                Ok(response) => match roster_from_response(response) {
                    Ok(roster) => {
                        self.roster = roster;
                        self.roster_error = None;
                        return;
                    }
                    Err(error) => last_error = Some(error),
                },
                Err(error) => last_error = Some(format!("{error:#}")),
            }
        }
        self.roster_error = last_error;
    }

    pub(super) fn apply_roster_update(
        &mut self,
        changed: Vec<Value>,
        removed: Vec<String>,
        resync: bool,
    ) {
        // A pushed roster frame proves the subscription is alive again.
        self.roster_error = None;
        if resync {
            self.roster.clear();
        }
        for entry in changed {
            let Some(agent_id) = entry.get("agentId").and_then(Value::as_str) else {
                continue;
            };
            if let Some(existing) = self
                .roster
                .iter_mut()
                .find(|row| row.get("agentId").and_then(Value::as_str) == Some(agent_id))
            {
                *existing = entry;
            } else {
                self.roster.push(entry);
            }
        }
        for agent_id in removed {
            self.roster.retain(|row| {
                row.get("agentId").and_then(Value::as_str) != Some(agent_id.as_str())
            });
        }
    }

    pub(super) fn update_subagent_summary(&mut self, view: &mut AgentView) {
        if self.roster_error.is_some() {
            // A failed roster read is not a measured zero: never show a cost
            // rollup for it. The transcript warning is rendered by the view
            // rebuild so it survives each rebuild of the transcript.
            view.chrome.cost_usd = None;
        } else {
            let identity = crate::subagents::SessionIdentity::new(
                (!self.active_session_id.is_empty()).then(|| self.active_session_id.clone()),
                (!self.session_id.is_empty()).then(|| self.session_id.clone()),
                self.session_file.clone(),
            );
            self.subagent_counts = crate::subagents::count_descendants(&self.roster, &identity);
            view.chrome.cost_usd = crate::subagents::family_cost(&self.roster, &identity);
        }
        let dock = self.activity_dock_state();
        if self.subagents_focused && !dock.groups().contains(&self.activity_group) {
            self.activity_group =
                dock.step(self.activity_group, crate::chrome::ActivityDirection::Prev);
        }
        view.chrome.activity = Some(crate::chrome::ActivityDock {
            selected: self.activity_group,
            focused: self.subagents_focused,
            ..dock
        });
        if let Some(bash_view) = view.bash_view.as_mut() {
            bash_view.apply_activities(crate::bash_view::parse_bash_activities(
                &self.bash_activities,
            ));
        }
    }

    pub(super) fn activity_dock_state(&self) -> crate::chrome::ActivityDock {
        let goal_label = tray_goal_label(&self.goal_view.goal);
        let shells = crate::bash_view::dock_shell_items(&crate::bash_view::parse_bash_activities(
            &self.bash_activities,
        ));
        let runs = crate::factory_view::parse_factory_runs(&self.factory_graph);
        let factory_runs = crate::factory_view::dock_factory_items(&runs);
        crate::chrome::ActivityDock {
            subagents_running_direct: self.subagent_counts.running_direct,
            subagents_running_nested: self.subagent_counts.running_nested,
            subagents_idle: self.subagent_counts.idle,
            subagents_inactive: self.subagent_counts.inactive,
            heartbeats: self.heartbeat_catalog.len(),
            heartbeats_active: crate::heartbeats_picker::dock_heartbeat_items(
                &self.heartbeat_catalog,
                crate::agents_view_state::now_ms(),
            ),
            heartbeats_paused: paused_heartbeat_count(&self.heartbeat_catalog),
            shells,
            factory_runs,
            factory_counts: crate::factory_view::FactoryRunCounts::of(&runs),
            factory_group: self.factory_activity_supported(),
            goal_label,
            selected: self.activity_group,
            focused: self.subagents_focused,
        }
    }

    pub(super) fn focus_subagents_summary(
        &mut self,
        source: &DockFocusSource,
        view: &mut AgentView,
    ) -> bool {
        if self.tray_override(view).is_some() {
            return false;
        }
        match source {
            DockFocusSource::PromptDown => {
                self.activity_group = crate::chrome::ActivityGroup::Subagents;
            }
            DockFocusSource::Shortcut => {}
        }
        self.subagents_focused = true;
        self.update_subagent_summary(view);
        true
    }

    pub(super) fn open_scoped_agents_view(&mut self, view: &mut AgentView) {
        self.subagents_focused = false;
        self.update_subagent_summary(view);
        if let Some(telemetry) = self.telemetry.clone() {
            let children_total = self.subagent_counts.total as u64;
            tokio::spawn(async move {
                telemetry.subagents_view_opened(children_total).await;
            });
        }
        self.scoped_agents_view = Some(crate::agents_view::AgentsViewScope {
            active_session_id: Some(self.active_session_id.clone()),
            session_id: Some(self.session_id.clone()),
            session_name: self.session_name.clone(),
        });
        self.open_agents_view = true;
        self.exit_requested = true;
        self.dirty = true;
    }

    fn emit_activity_opened(&self, kind: &'static str) {
        if let Some(telemetry) = self.telemetry.clone() {
            tokio::spawn(async move {
                telemetry.activity_opened(kind).await;
            });
        }
    }

    pub(crate) fn open_dock_group_from_click(
        &mut self,
        group: crate::chrome::ActivityGroup,
        view: &mut AgentView,
    ) {
        self.activity_group = group;
        self.subagents_focused = true;
        self.update_subagent_summary(view);
        self.open_dock_group_view(view);
    }

    pub(crate) fn open_agents_view_from_hint(&mut self, view: &mut AgentView) {
        if self.return_to_agents_view {
            self.open_agents_view = true;
            self.exit_requested = true;
        } else {
            self.note(
                "The agents view needs a daemon-hosted session; start normally (without --no-session) to browse sessions",
                view,
            );
        }
        self.dirty = true;
    }

    pub(crate) fn open_agents_view_panel(
        &mut self,
        panel: crate::interactive::SessionPanel,
        view: &mut AgentView,
    ) {
        match panel {
            crate::interactive::SessionPanel::Shells { shell_id } => {
                self.open_bash_view(view);
                if let (Some(id), Some(bash_view)) = (shell_id, view.bash_view.as_mut()) {
                    bash_view.select(&id);
                }
            }
            crate::interactive::SessionPanel::FactoryRuns => self.open_factory_page(view),
        }
        self.panel_returns_to_agents_view = view.bash_view.is_some() || view.factory_view.is_some();
    }

    pub(super) fn close_panel_to_agents_view(&mut self) -> bool {
        if !std::mem::take(&mut self.panel_returns_to_agents_view) {
            return false;
        }
        self.open_agents_view = true;
        self.exit_requested = true;
        true
    }

    pub(super) fn open_dock_group_view(&mut self, view: &mut AgentView) {
        match self.activity_group {
            crate::chrome::ActivityGroup::Subagents => {
                self.emit_activity_opened("subagents");
                if self.return_to_agents_view {
                    self.open_scoped_agents_view(view);
                } else {
                    self.subagents_focused = false;
                    self.update_subagent_summary(view);
                    self.note(
                        "The agents view needs a daemon-hosted session; start normally (without --no-session) to browse sessions",
                        view,
                    );
                }
            }
            crate::chrome::ActivityGroup::Heartbeats => {
                self.emit_activity_opened("heartbeats");
                self.open_heartbeats_view(view);
            }
            crate::chrome::ActivityGroup::Bash => {
                self.emit_activity_opened("bash");
                self.open_bash_view(view);
            }
            crate::chrome::ActivityGroup::Factory => {
                self.emit_activity_opened("factory");
                self.open_factory_page(view);
            }
            crate::chrome::ActivityGroup::Goal => {
                self.emit_activity_opened("goal");
                self.open_goal_panel(view);
            }
        }
    }

    fn open_goal_panel(&mut self, view: &mut AgentView) {
        view.goal_panel = Some(GoalPanel {
            goal: self.goal_view.goal.clone(),
            viewport_rows: picker_viewport_rows(view.terminal_rows()),
        });
        self.subagents_focused = false;
        self.update_subagent_summary(view);
        self.dirty = true;
    }

    pub(super) fn open_info_panel(
        &mut self,
        view: &mut AgentView,
        title: Option<String>,
        content: InfoContent,
    ) {
        view.info_panel = Some(crate::info_panel::InfoPanel::new(title, content));
        self.dirty = true;
    }

    pub(super) fn handle_goal_panel_key(
        &mut self,
        key: KeyEvent,
        view: &mut AgentView,
    ) -> Result<()> {
        let Some(id) = key_event_to_id(&key) else {
            return Ok(());
        };
        if id == "ctrl+c" {
            self.exit_guard.note_ctrl_c_handled();
        }
        if view.editor.keybindings().matches(&id, "tui.select.cancel")
            || view.editor.keybindings().matches(&id, "app.modal.back")
            || view.editor.keybindings().matches(&id, "app.clear")
        {
            view.goal_panel = None;
            self.focus_activity_dock(view);
            self.dirty = true;
        }
        Ok(())
    }

    pub(super) fn handle_info_panel_key(
        &mut self,
        key: KeyEvent,
        view: &mut AgentView,
    ) -> Result<()> {
        let Some(id) = key_event_to_id(&key) else {
            return Ok(());
        };
        if id == "ctrl+c" {
            self.exit_guard.note_ctrl_c_handled();
        }
        if view.info_panel.as_mut().is_some_and(|panel| {
            panel.handle_key(&id, view.editor.keybindings()) == InfoPanelAction::Close
        }) {
            view.info_panel = None;
        }
        self.dirty = true;
        Ok(())
    }

    pub(crate) fn refresh_expanded_dock(&mut self, view: &mut AgentView) {
        if self.subagents_focused {
            self.sync_activity_dock(view);
        }
    }

    pub(crate) fn sync_activity_dock(&mut self, view: &mut AgentView) {
        let previous = view.chrome.activity.clone();
        self.update_subagent_summary(view);
        if previous != view.chrome.activity {
            self.dirty = true;
        }
    }
}

pub(crate) fn pop_superseded_attempt_row(view: &mut AgentView) -> bool {
    if view
        .chat
        .last()
        .is_some_and(crate::snapshot::is_superseded_attempt_row)
    {
        view.pop_chat_entry().is_some()
    } else {
        false
    }
}

#[cfg(test)]
mod activity_dock_counts_tests {
    use super::paused_heartbeat_count;
    use crate::heartbeats_picker::{parse_heartbeat_job, HeartbeatEntry};
    use serde_json::json;

    fn entry(job_json: &serde_json::Value) -> HeartbeatEntry {
        HeartbeatEntry {
            job: parse_heartbeat_job(job_json).expect("job parses"),
            session_name: None,
            first_message: None,
        }
    }

    fn job(id: &str, status: &str) -> serde_json::Value {
        json!({
            "id": id,
            "status": status,
            "source": "heartbeat",
            "activeSessionId": "live-1",
            "sessionId": "sess-1",
            "schedule": {"kind": "interval", "expression": "every 30m"},
        })
    }

    #[test]
    fn dock_counts_heartbeats_and_paused() {
        let labeled = entry(&job("labeled", "active"));
        let mut unlabeled = job("unlabeled", "active");
        unlabeled["label"] = serde_json::Value::Null;
        let unlabeled = entry(&unlabeled);
        let paused = entry(&job("b", "paused"));
        let catalog = vec![labeled, unlabeled, paused];
        assert_eq!(catalog.len(), 3);
        assert_eq!(paused_heartbeat_count(&catalog), 1);
        let active = vec![entry(&job("a", "active")), entry(&job("c", "active"))];
        assert_eq!(paused_heartbeat_count(&active), 0);
    }

    #[test]
    fn dock_heartbeats_scope_to_the_current_session_only() {
        let own = entry(&job("own", "active"));
        let mut child = job("child", "active");
        child["activeSessionId"] = json!("child-live");
        child["sessionId"] = json!("sess-child");
        let child = entry(&child);
        let scoped = crate::heartbeats_picker::scope_heartbeats(
            vec![own, child],
            Some("live-1"),
            Some("sess-1"),
            &[],
        );
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].job.id, "own");
    }

    #[test]
    fn dock_bash_counts_only_running_runs() {
        let activities = crate::bash_view::parse_bash_activities(&json!({"activities": [
            {"id":"a","command":"sleep 1","status":"running"},
            {"id":"b","command":"echo hi","status":"finished","exitCode":0},
            {"id":"c","command":"sleep 2","status":"running"},
        ]}));
        let running = activities
            .iter()
            .filter(|activity| activity.running())
            .count();
        assert_eq!(running, 2, "finished runs never inflate the indicator");
        assert_eq!(activities.len(), 3);
    }
}

#[cfg(test)]
mod roster_response_tests {
    use super::roster_from_response;
    use phoenix_agent_types::daemon::DaemonResponse;
    use serde_json::{json, Value};

    fn response(success: bool, data: Option<Value>, error: Option<&str>) -> DaemonResponse {
        DaemonResponse {
            id: None,
            command: "roster_subscribe".to_string(),
            success,
            data,
            error: error.map(str::to_string),
            error_info: None,
        }
    }

    #[test]
    fn a_successful_subscribe_yields_the_roster() {
        let roster = roster_from_response(response(
            true,
            Some(json!({"roster": [{"agentId": "a"}]})),
            None,
        ))
        .expect("a successful read");
        assert_eq!(roster, vec![json!({"agentId": "a"})]);
    }

    #[test]
    fn a_successful_subscribe_without_rows_is_an_empty_roster_not_a_failure() {
        assert!(roster_from_response(response(true, None, None))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_refusal_is_an_error_not_an_empty_roster() {
        let error = roster_from_response(response(false, None, Some("roster unavailable")))
            .expect_err("a refusal must not read as zero subagents");
        assert_eq!(error, "roster unavailable");
        let error = roster_from_response(response(false, None, None)).unwrap_err();
        assert!(error.contains("refused"), "{error}");
    }
}

#[cfg(test)]
mod retry_collapse_tests {
    use super::pop_superseded_attempt_row;
    use crate::chat::{ChatEntry, StatusKind};
    use crate::theme::{ColorMode, Theme};
    use crate::view::AgentView;

    fn view_with(entries: Vec<ChatEntry>) -> AgentView {
        let mut view = AgentView::new(Theme::builtin("phoenix", ColorMode::TrueColor));
        for entry in entries {
            view.push_entry(entry);
        }
        view
    }

    fn failed_attempt(text: &str) -> ChatEntry {
        ChatEntry::Assistant(Box::new(crate::chat::AssistantMessage {
            blocks: Vec::new(),
            has_tool_calls: false,
            streaming: false,
            error: Some(format!("Error: {text}")),
            aborted: false,
        }))
    }

    fn aborted_attempt() -> ChatEntry {
        ChatEntry::Assistant(Box::new(crate::chat::AssistantMessage {
            blocks: Vec::new(),
            has_tool_calls: false,
            streaming: false,
            error: Some("Operation aborted".to_string()),
            aborted: true,
        }))
    }

    #[test]
    fn pops_only_the_superseded_failed_attempt() {
        let mut view = view_with(vec![
            ChatEntry::User {
                text: "hi".to_string(),
            },
            failed_attempt("429 Too many concurrent requests"),
        ]);
        assert!(pop_superseded_attempt_row(&mut view));
        assert_eq!(view.chat_len(), 1, "only the user row remains");
        assert!(!pop_superseded_attempt_row(&mut view));

        let mut view = view_with(vec![aborted_attempt()]);
        assert!(!pop_superseded_attempt_row(&mut view));

        let mut view = view_with(vec![ChatEntry::Assistant(Box::new(
            crate::chat::AssistantMessage {
                blocks: Vec::new(),
                has_tool_calls: true,
                streaming: false,
                error: Some("Error: mid-run failure".to_string()),
                aborted: false,
            },
        ))]);
        assert!(!pop_superseded_attempt_row(&mut view));

        let mut view = view_with(vec![ChatEntry::Status {
            text: "Recovered after 2 retries: provider down".to_string(),
            kind: StatusKind::Info,
        }]);
        assert!(!pop_superseded_attempt_row(&mut view));
    }
}
