use super::{
    key_event_to_id, parse_heartbeats, picker_viewport_rows, scope_heartbeats, sort_heartbeats,
    AgentView, DaemonCommand, Duration, HeartbeatAction, HeartbeatEntry, HeartbeatsPicker,
    HeartbeatsPickerAction, KeyEvent, Map, Result, SessionUi, Value, UI_REQUEST_TIMEOUT_MS,
};

pub(crate) struct HeartbeatsUpdate {
    pub epoch: u64,
    pub heartbeats: Vec<HeartbeatEntry>,
    pub fetch_error: Option<String>,
}

impl SessionUi {
    pub(crate) async fn handle_heartbeats_picker_key(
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
        let action = view
            .heartbeats_picker
            .as_mut()
            .map(|picker| picker.handle_key(&id, view.editor.keybindings()));
        match action {
            Some(HeartbeatsPickerAction::None) => {
                self.dirty = true;
            }
            Some(HeartbeatsPickerAction::Close) => {
                view.heartbeats_picker = None;
                self.focus_activity_dock(view);
                self.dirty = true;
            }
            Some(HeartbeatsPickerAction::Manage {
                active_session_id,
                job_id,
                action,
            }) => {
                self.run_heartbeat_manage(active_session_id, job_id, action, view)
                    .await;
            }
            None => {}
        }
        Ok(())
    }

    async fn run_heartbeat_manage(
        &mut self,
        active_session_id: String,
        job_id: String,
        action: HeartbeatAction,
        view: &mut AgentView,
    ) {
        let request = DaemonCommand::HeartbeatManage {
            id: None,
            active_session_id,
            job_id,
            action: Value::String(action.as_wire().to_string()),
            rest: Map::default(),
        };
        match self
            .bounded_request(Duration::from_millis(UI_REQUEST_TIMEOUT_MS), request)
            .await
        {
            Ok(data) => {
                match data
                    .get("heartbeat")
                    .and_then(crate::heartbeats_picker::parse_heartbeat_job)
                {
                    Some(job) => {
                        let stopped = action == HeartbeatAction::Stop;
                        let job_id = job.id.clone();
                        if let Some(picker) = view.heartbeats_picker.as_mut() {
                            picker.apply_managed_job(job.clone(), stopped);
                        }
                        if stopped {
                            self.heartbeat_catalog
                                .retain(|entry| entry.job.id != job_id);
                        } else if let Some(entry) = self
                            .heartbeat_catalog
                            .iter_mut()
                            .find(|entry| entry.job.id == job_id)
                        {
                            entry.job = job;
                        }
                    }
                    None => {
                        if let Some(picker) = view.heartbeats_picker.as_mut() {
                            picker.back_to_list();
                        }
                    }
                }
                self.sync_activity_dock(view);
                self.spawn_heartbeat_refresh();
                self.dirty = true;
            }
            Err(error) => {
                if let Some(picker) = view.heartbeats_picker.as_mut() {
                    picker.set_action_error(format!("{error:#}"));
                }
                self.dirty = true;
            }
        }
    }

    fn scope_heartbeats(&self, heartbeats: Vec<HeartbeatEntry>) -> Vec<HeartbeatEntry> {
        scope_heartbeats(
            heartbeats,
            (!self.active_session_id.is_empty()).then_some(self.active_session_id.as_str()),
            (!self.session_id.is_empty()).then_some(self.session_id.as_str()),
            &[],
        )
    }

    pub(crate) async fn fetch_heartbeat_catalog(&mut self) {
        self.heartbeat_refresh_epoch += 1;
        let Ok(data) = self
            .bounded_request(
                Duration::from_millis(UI_REQUEST_TIMEOUT_MS),
                DaemonCommand::HeartbeatsList {
                    id: None,
                    active_session_id: None,
                    rest: Map::default(),
                },
            )
            .await
        else {
            return;
        };
        let mut heartbeats = self.scope_heartbeats(parse_heartbeats(&data));
        sort_heartbeats(&mut heartbeats);
        self.heartbeat_catalog = heartbeats;
    }

    pub(crate) fn spawn_heartbeat_refresh(&mut self) {
        if self.heartbeat_refresh_in_flight {
            self.heartbeat_refresh_queued = true;
            return;
        }
        self.heartbeat_refresh_in_flight = true;
        let updates = self.heartbeat_updates.clone();
        let client = self.client.clone();
        let epoch = self.heartbeat_refresh_epoch;
        tokio::spawn(async move {
            let request = DaemonCommand::HeartbeatsList {
                id: None,
                active_session_id: None,
                rest: Map::default(),
            };
            let fetched = tokio::time::timeout(
                Duration::from_millis(UI_REQUEST_TIMEOUT_MS),
                client.request_ok(request),
            )
            .await;
            match fetched {
                Ok(Ok(data)) => {
                    let _ = updates.send(HeartbeatsUpdate {
                        epoch,
                        heartbeats: parse_heartbeats(&data),
                        fetch_error: None,
                    });
                }
                Ok(Err(error)) => {
                    let _ = updates.send(HeartbeatsUpdate {
                        epoch,
                        heartbeats: Vec::new(),
                        fetch_error: Some(format!("{error:#}")),
                    });
                }
                Err(_) => {
                    let _ = updates.send(HeartbeatsUpdate {
                        epoch,
                        heartbeats: Vec::new(),
                        fetch_error: Some(
                            "timed out waiting for the Prime Agent daemon response".to_string(),
                        ),
                    });
                }
            }
        });
    }

    pub(crate) fn apply_heartbeat_update(
        &mut self,
        update: HeartbeatsUpdate,
        view: &mut AgentView,
    ) {
        self.heartbeat_refresh_in_flight = false;
        let queued = std::mem::take(&mut self.heartbeat_refresh_queued);
        if update.epoch < self.heartbeat_refresh_epoch {
            if queued {
                self.spawn_heartbeat_refresh();
            }
            return;
        }
        if let Some(error) = update.fetch_error {
            if let Some(picker) = view.heartbeats_picker.as_mut() {
                picker.set_fetch_error(Some(error));
            }
            self.dirty = true;
        } else {
            let mut heartbeats = self.scope_heartbeats(update.heartbeats);
            sort_heartbeats(&mut heartbeats);
            self.heartbeat_catalog.clone_from(&heartbeats);
            if let Some(picker) = view.heartbeats_picker.as_mut() {
                picker.apply_catalog(heartbeats, None);
            }
            self.sync_activity_dock(view);
            self.dirty = true;
        }
        if queued {
            self.spawn_heartbeat_refresh();
        }
    }

    pub(crate) fn open_heartbeats_view(&mut self, view: &mut AgentView) {
        self.subagents_focused = false;
        self.activity_group = crate::chrome::ActivityGroup::Heartbeats;
        view.heartbeats_picker = Some(HeartbeatsPicker::new(
            self.heartbeat_catalog.clone(),
            None,
            None,
            picker_viewport_rows(view.terminal_rows()),
        ));
        self.spawn_heartbeat_refresh();
        self.dirty = true;
    }
}

pub(super) fn paused_heartbeat_count(heartbeats: &[HeartbeatEntry]) -> usize {
    heartbeats
        .iter()
        .filter(|entry| entry.job.status == "paused")
        .count()
}
