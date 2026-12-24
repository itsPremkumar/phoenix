#![forbid(unsafe_code)]
use async_trait::async_trait;
use phoenix_core::ThreadId;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedReceiver;

pub const SESSION_CONTRACT_VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TuiStreamEvent {
    Started {
        run_id: String,
    },
    TextDelta {
        run_id: String,
        text: String,
    },
    ToolCallStarted {
        run_id: String,
        call_id: String,
        tool: String,
    },
    ToolCallCompleted {
        run_id: String,
        call_id: String,
        tool: String,
        is_error: bool,
        output: String,
    },
    TurnDiff {
        run_id: String,
        unified_diff: String,
    },
    Completed {
        message_id: String,
        run_id: String,
    },
    Error {
        message: String,
        cancelled: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiApprovalRequest {
    pub id: String,
    pub tool: String,
    pub args_json: Option<String>,
    pub thread_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiApprovalDecision {
    pub id: String,
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuiRunState {
    Completed,
    Failed,
    Cancelled,
    Other(String),
}

impl TuiRunState {
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TuiRunState::Completed | TuiRunState::Failed | TuiRunState::Cancelled
        )
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            TuiRunState::Completed => "completed",
            TuiRunState::Failed => "failed",
            TuiRunState::Cancelled => "cancelled",
            TuiRunState::Other(other) => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiRunSnapshot {
    pub run_id: String,
    pub state: TuiRunState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiSessionErrorKind {
    Runtime,
    UnknownModel,
    InvalidModel,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TuiSessionError {
    pub message: String,
    pub kind: TuiSessionErrorKind,
}

impl TuiSessionError {
    pub fn new(kind: TuiSessionErrorKind, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            kind,
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self::new(TuiSessionErrorKind::Runtime, message)
    }
}

pub type TuiEventStream = UnboundedReceiver<TuiStreamEvent>;

#[async_trait]
pub trait TuiSession: Send {
    fn known_models(&self) -> Vec<String>;

    fn default_model(&self) -> Option<String>;

    /// Apply a model selection to this session.
    ///
    /// # Errors
    ///
    /// Returns an error when the model id is unknown or cannot be applied.
    fn set_model(&mut self, model: &str) -> Result<(), TuiSessionError>;

    /// Start a run for `prompt` and return its event stream.
    ///
    /// # Errors
    ///
    /// Returns an error when the run cannot be started.
    fn submit(
        &mut self,
        thread_id: ThreadId,
        prompt: String,
    ) -> Result<TuiEventStream, TuiSessionError>;

    fn cancel(&self);

    async fn pending_approvals(
        &self,
        limit: usize,
    ) -> Result<Vec<TuiApprovalRequest>, TuiSessionError>;

    async fn decide_approval(
        &self,
        id: &str,
        allow: bool,
        actor: &str,
    ) -> Result<TuiApprovalDecision, TuiSessionError>;

    async fn run_snapshot(
        &self,
        thread_id: ThreadId,
    ) -> Result<Option<TuiRunSnapshot>, TuiSessionError>;

    async fn usage_report(
        &self,
        run: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, TuiSessionError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contract_version_is_stated() {
        assert_eq!(SESSION_CONTRACT_VERSION, "1");
    }

    #[test]
    fn run_states_match_the_runtime_terminal_states() {
        assert!(TuiRunState::Completed.is_terminal());
        assert!(TuiRunState::Failed.is_terminal());
        assert!(TuiRunState::Cancelled.is_terminal());
        assert!(!TuiRunState::Other("running".into()).is_terminal());
        assert_eq!(TuiRunState::Completed.as_str(), "completed");
        assert_eq!(TuiRunState::Failed.as_str(), "failed");
        assert_eq!(TuiRunState::Cancelled.as_str(), "cancelled");
        assert_eq!(TuiRunState::Other("queued".into()).as_str(), "queued");
    }

    #[test]
    fn stream_events_round_trip_through_the_wire_shape() {
        let event = TuiStreamEvent::ToolCallCompleted {
            run_id: "run_1".into(),
            call_id: "call_1".into(),
            tool: "shell_exec".into(),
            is_error: false,
            output: "ok".into(),
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"type\":\"tool_call_completed\""));
        let parsed: TuiStreamEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, event);
    }

    #[test]
    fn error_events_carry_the_cancelled_flag() {
        let event = TuiStreamEvent::Error {
            message: "interrupted".into(),
            cancelled: true,
        };
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("\"cancelled\":true"));
    }

    #[test]
    fn session_errors_render_their_operator_message() {
        let error = TuiSessionError::new(TuiSessionErrorKind::UnknownModel, "unknown model `x`");
        assert_eq!(error.to_string(), "unknown model `x`");
        assert_eq!(error.kind, TuiSessionErrorKind::UnknownModel);
    }
}
