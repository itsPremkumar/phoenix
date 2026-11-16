use super::{AgentView, SessionUi};

pub enum UiMode {
    Terminal,
    Headless(HeadlessPlan),
}

#[derive(Debug, Clone)]
pub struct HeadlessPlan {
    pub steps: Vec<HeadlessStep>,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone)]
pub enum HeadlessStep {
    Submit(String),
    SubmitAndSettle { text: String, timeout_ms: u64 },
    Type(String),
    Paste(String),
    SettleIdle,
    WaitIdle { timeout_ms: u64 },
    WaitRender { needle: String, timeout_ms: u64 },
    WaitGone { needle: String, timeout_ms: u64 },
    WaitMs(u64),
    ScrollTop,
    Mouse(String),
    Timestamp(std::sync::mpsc::Sender<(std::time::Instant, usize)>),
    Key(crossterm::event::KeyEvent),
}

#[derive(Debug, Default)]
pub(super) struct HeadlessSettle {
    pub(super) pending_inputs: usize,
    pub(super) turn_active: bool,
    pub(super) submits_in_flight: usize,
    pub(super) queued: usize,
    pub(super) idle_barrier: bool,
    pub(super) dirty: bool,
    pub(super) share_pending: bool,
    pub(super) reload_pending: bool,
    pub(super) traces_upload_pending: bool,
    pub(super) auth_panel_open: bool,
    pub(super) traces_login_pending: bool,
    pub(super) mcp_auth_pending: bool,
    pub(super) anthropic_warning_mark_pending: bool,
}

impl HeadlessSettle {
    pub(super) fn snapshot(
        session: &SessionUi,
        view: &AgentView,
        pending_inputs: usize,
        idle_barrier: bool,
    ) -> Self {
        Self {
            pending_inputs,
            turn_active: session.turn_active,
            submits_in_flight: session.prompt_submits_in_flight(),
            queued: view.queued.steering.len() + view.queued.follow_ups.len(),
            idle_barrier,
            dirty: session.dirty,
            share_pending: session.share_pending(),
            reload_pending: session.reload_pending(),
            traces_upload_pending: session.traces_upload_pending(),
            auth_panel_open: view.auth_panel.is_some(),
            traces_login_pending: session.pending_traces_login(),
            mcp_auth_pending: session.pending_mcp_auth(),
            anthropic_warning_mark_pending: session.anthropic_warning_mark_pending(),
        }
    }

    pub(super) fn settled(&self) -> bool {
        self.blockers().is_empty()
    }

    pub(super) fn blockers(&self) -> Vec<String> {
        let mut blockers = Vec::new();
        if self.pending_inputs > 0 {
            blockers.push(format!(
                "{} queued plan input(s) behind a barrier",
                self.pending_inputs
            ));
        }
        if self.turn_active {
            blockers.push("a turn still active".to_string());
        }
        if self.submits_in_flight > 0 {
            blockers.push(format!(
                "{} prompt submit(s) without an ack",
                self.submits_in_flight
            ));
        }
        if self.queued > 0 {
            blockers.push(format!("{} queued message(s) undelivered", self.queued));
        }
        if self.idle_barrier {
            blockers.push("an idle barrier waiting out its deadline".to_string());
        }
        if self.dirty {
            blockers.push("an unpainted frame".to_string());
        }
        if self.share_pending {
            blockers.push("a share upload in flight".to_string());
        }
        if self.reload_pending {
            blockers.push("a reload in flight".to_string());
        }
        if self.traces_upload_pending {
            blockers.push("a traces upload in flight".to_string());
        }
        if self.auth_panel_open {
            blockers.push("the inline auth panel open".to_string());
        }
        if self.traces_login_pending {
            blockers.push("a pending traces login".to_string());
        }
        if self.mcp_auth_pending {
            blockers.push("a pending MCP auth flow".to_string());
        }
        if self.anthropic_warning_mark_pending {
            blockers.push("the Anthropic warning's mark write in flight".to_string());
        }
        blockers
    }
}
