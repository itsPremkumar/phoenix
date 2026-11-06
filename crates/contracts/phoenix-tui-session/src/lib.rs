//! The session contract between a Phoenix terminal UI and the host runtime.
//!
//! A terminal UI must not depend on CLI/server internals, and the host runtime
//! must stay replaceable behind a stable seam. This crate is that seam: one
//! object-safe [`TuiSession`] trait plus the event and record vocabulary a
//! transcript UI consumes. A host (today `phoenix-cli`'s TUI runtime adapter)
//! implements the trait over the real agent runtime; a UI drives it without
//! knowing what constructed it.
//!
//! The contract is versioned: [`SESSION_CONTRACT_VERSION`] is bumped on any
//! breaking change to the trait or the wire-visible types, so an adapter can
//! state which contract generation it speaks.
//!
//! # Event mapping
//!
//! The agent runtime's `AgentStreamEvent` maps onto [`TuiStreamEvent`] as
//! follows (every variant, including the drops):
//!
//! | Runtime event | Contract event |
//! |---|---|
//! | `Started { run_id }` | `Started { run_id }` |
//! | `TextDelta { run_id, text }` | `TextDelta { run_id, text }` |
//! | `ToolCallStarted { run_id, call_id, tool, .. }` | `ToolCallStarted { run_id, call_id, tool }` (arguments are runtime-internal; the transcript does not render them) |
//! | `ToolCallCompleted { run_id, call_id, tool, is_error, output, .. }` | `ToolCallCompleted { run_id, call_id, tool, is_error, output }` (item status and structured output are runtime-internal) |
//! | `TurnDiff { run_id, unified_diff }` | `TurnDiff { run_id, unified_diff }` |
//! | `Completed { message_id, run_id }` | `Completed { message_id, run_id }` |
//! | `Error { message, cancelled }` | `Error { message, cancelled }` |
//! | `ContextFragments { .. }` | dropped: request-assembly telemetry with no presentation meaning |

use async_trait::async_trait;
use phoenix_core::ThreadId;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedReceiver;

/// The contract generation this crate defines.
pub const SESSION_CONTRACT_VERSION: &str = "1";

/// One streamed turn event, in the order the runtime emits it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TuiStreamEvent {
    /// A turn started; `run_id` identifies the persisted run.
    Started { run_id: String },
    /// A delta of assistant text.
    TextDelta { run_id: String, text: String },
    /// A tool call began executing.
    ToolCallStarted {
        run_id: String,
        call_id: String,
        tool: String,
    },
    /// A tool call finished; `output` is the tool's text result.
    ToolCallCompleted {
        run_id: String,
        call_id: String,
        tool: String,
        is_error: bool,
        output: String,
    },
    /// The run's accumulated workspace diff changed. An empty diff means
    /// diff tracking became inexact for the rest of the run.
    TurnDiff {
        run_id: String,
        unified_diff: String,
    },
    /// The turn completed and its assistant message is persisted.
    Completed { message_id: String, run_id: String },
    /// The turn failed or was interrupted.
    Error {
        message: String,
        /// True when the run was cancelled before reaching a terminal event;
        /// a UI may render an interrupted turn differently from a failure.
        cancelled: bool,
    },
}

/// A tool call waiting for an operator decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiApprovalRequest {
    /// The approval id, parseable by the host's id type.
    pub id: String,
    /// The tool awaiting approval.
    pub tool: String,
    /// The serialized arguments, when the record carries them.
    pub args_json: Option<String>,
    /// The owning thread, when the approval is scoped to one.
    pub thread_id: Option<String>,
}

/// The record of an operator decision as it was persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiApprovalDecision {
    pub id: String,
    /// The persisted decision state (for example `approved` or `denied`).
    pub state: String,
}

/// The terminal and non-terminal states of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuiRunState {
    Completed,
    Failed,
    Cancelled,
    /// Any other state the storage layer reports, passed through verbatim so
    /// a UI can display it and the contract stays forward-compatible.
    Other(String),
}

impl TuiRunState {
    /// Whether the state ends a turn (matching the runtime's terminal run
    /// states: `completed`, `failed`, `cancelled`).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TuiRunState::Completed | TuiRunState::Failed | TuiRunState::Cancelled
        )
    }

    /// The persisted state string the runtime uses.
    pub fn as_str(&self) -> &str {
        match self {
            TuiRunState::Completed => "completed",
            TuiRunState::Failed => "failed",
            TuiRunState::Cancelled => "cancelled",
            TuiRunState::Other(other) => other,
        }
    }
}

/// The latest run state for a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuiRunSnapshot {
    pub run_id: String,
    pub state: TuiRunState,
}

/// Why a session call failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiSessionErrorKind {
    /// A store, model-router, or tooling failure.
    Runtime,
    /// A `/model`-style selection the runtime does not know.
    UnknownModel,
    /// A model selection that is not a usable name.
    InvalidModel,
}

/// An operator-safe session failure. The message is what a transcript shows;
/// detailed errors stay in the host's logs.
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

    /// A runtime failure with an operator-safe message.
    pub fn runtime(message: impl Into<String>) -> Self {
        Self::new(TuiSessionErrorKind::Runtime, message)
    }
}

/// The streamed event channel of one submitted turn.
pub type TuiEventStream = UnboundedReceiver<TuiStreamEvent>;

/// One live terminal session over the Phoenix runtime.
///
/// The trait is object-safe so a UI can hold a `Box<dyn TuiSession>`; async
/// methods go through `async-trait`. Implementations must keep approval
/// decisions on the host's ordinary authorization path — the trait carries the
/// decision, never the authority to bypass policy.
#[async_trait]
pub trait TuiSession: Send {
    /// The model ids and aliases a `/model`-style selection may name, empty
    /// when every name is acceptable (a configuration with no models).
    fn known_models(&self) -> Vec<String>;

    /// The configured default model, when one is set.
    fn default_model(&self) -> Option<String>;

    /// Apply the operator's model selection to the runtime before the next
    /// turn. Fails with [`TuiSessionErrorKind::UnknownModel`] when the name is
    /// not in [`TuiSession::known_models`] (and that list is non-empty).
    fn set_model(&mut self, model: &str) -> Result<(), TuiSessionError>;

    /// Start a turn on `thread_id` and return its event stream. The runtime
    /// persists the run; events carry the run identity.
    fn submit(
        &mut self,
        thread_id: ThreadId,
        prompt: String,
    ) -> Result<TuiEventStream, TuiSessionError>;

    /// Cancel the active turn started by the last [`TuiSession::submit`], if
    /// any. A cancelled turn ends in `TuiStreamEvent::Error { cancelled: true }`
    /// and a terminal run state.
    fn cancel(&self);

    /// The approvals waiting for a decision, oldest-first within `limit`.
    async fn pending_approvals(
        &self,
        limit: usize,
    ) -> Result<Vec<TuiApprovalRequest>, TuiSessionError>;

    /// Record an operator decision for one pending approval through the
    /// host's policy and audit path. `actor` names the deciding surface
    /// (the CLI transcript uses `"tui"`).
    async fn decide_approval(
        &self,
        id: &str,
        allow: bool,
        actor: &str,
    ) -> Result<TuiApprovalDecision, TuiSessionError>;

    /// The latest run state for a thread, when any run exists.
    async fn run_snapshot(
        &self,
        thread_id: ThreadId,
    ) -> Result<Option<TuiRunSnapshot>, TuiSessionError>;

    /// The operator-facing usage report lines for the whole journal or one
    /// run id. Rendering stays host-side; a UI prints the lines.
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
        // The persisted strings round-trip.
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
