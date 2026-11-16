use super::{mpsc, AgentView, DaemonClient, DaemonClientEvent, Duration, RecoveryKind, SessionUi};

pub(super) type ReconnectConnect = tokio::sync::oneshot::Receiver<
    anyhow::Result<(DaemonClient, mpsc::UnboundedReceiver<DaemonClientEvent>)>,
>;

const RECONNECT_WINDOW: Duration = Duration::from_mins(10);

const RECONNECT_BACKOFF_MAX: Duration = Duration::from_secs(10);

pub(super) const DAEMON_SHUTDOWN_RECONNECT_WINDOW: Duration = Duration::from_secs(60);

pub(super) const SHUTDOWN_RECONNECT_RETRY: Duration = Duration::from_millis(100);

const SESSION_RECONNECT_WINDOW: Duration = Duration::from_mins(1);
const SESSION_RECONNECT_BACKOFF_MAX: Duration = Duration::from_secs(2);
pub(super) const SESSION_RECONNECT_ATTEMPT_TIMEOUT_S: u64 = 10;

pub(super) struct SessionReconnect {
    pub(super) active_session_id: String,
    pub(super) deadline: tokio::time::Instant,
    pub(super) next_attempt: tokio::time::Instant,
    delay: Duration,
    pub(super) last_error: String,
}

impl SessionReconnect {
    pub(super) fn start(active_session_id: &str) -> Self {
        SessionReconnect {
            active_session_id: active_session_id.to_string(),
            deadline: tokio::time::Instant::now() + SESSION_RECONNECT_WINDOW,
            next_attempt: tokio::time::Instant::now(),
            delay: Duration::from_millis(100),
            last_error: String::new(),
        }
    }

    pub(super) fn next_attempt(mut self) -> Self {
        self.delay = (self.delay * 2).min(SESSION_RECONNECT_BACKOFF_MAX);
        self.next_attempt = tokio::time::Instant::now() + self.delay;
        self
    }
}

pub(super) struct ReconnectLoop {
    pub(super) deadline: tokio::time::Instant,
    pub(super) next_attempt: tokio::time::Instant,
    pub(super) delay: Duration,
    pub(super) kind: RecoveryKind,
}

impl ReconnectLoop {
    pub(super) fn start(_update: &crate::daemon_client::DaemonClosingUpdate) -> Self {
        let delay = Duration::from_secs(1);
        ReconnectLoop {
            deadline: tokio::time::Instant::now() + RECONNECT_WINDOW,
            next_attempt: tokio::time::Instant::now() + delay,
            delay,
            kind: RecoveryKind::Update,
        }
    }

    pub(super) fn start_lost() -> Self {
        let delay = Duration::from_secs(1);
        ReconnectLoop {
            deadline: tokio::time::Instant::now() + RECONNECT_WINDOW,
            next_attempt: tokio::time::Instant::now() + delay,
            delay,
            kind: RecoveryKind::Lost,
        }
    }

    pub(super) fn start_shutdown() -> Self {
        ReconnectLoop {
            deadline: tokio::time::Instant::now() + DAEMON_SHUTDOWN_RECONNECT_WINDOW,
            next_attempt: tokio::time::Instant::now() + SHUTDOWN_RECONNECT_RETRY,
            delay: SHUTDOWN_RECONNECT_RETRY,
            kind: RecoveryKind::Shutdown,
        }
    }

    pub(super) fn next_attempt(mut self) -> Self {
        if !matches!(self.kind, RecoveryKind::Shutdown) {
            self.delay = (self.delay * 2).min(RECONNECT_BACKOFF_MAX);
        }
        self.next_attempt = tokio::time::Instant::now() + self.delay;
        self
    }
}

pub(super) fn arm_shutdown_recovery(
    session: &mut SessionUi,
    view: &mut AgentView,
    reconnect: &mut Option<ReconnectLoop>,
    session_reconnect: &mut Option<SessionReconnect>,
) -> bool {
    if reconnect.is_some() || session.daemon_closing_notice.as_deref() != Some("shutdown") {
        return false;
    }
    session.note_as(
        "the Prime Agent daemon shut down; waiting for it to come back…",
        crate::chat::StatusKind::Warning,
        view,
    );
    *session_reconnect = None;
    *reconnect = Some(ReconnectLoop::start_shutdown());
    session.dirty = true;
    true
}
