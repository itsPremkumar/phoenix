//! Tasks, submissions, ownership — the durable work records.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::Entry;

/// Opaque trace carrier (e.g. a W3C `traceparent`) restored across restarts so
/// post-crash work re-joins the original trace. Attributes carry IDs only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceCarrier {
    pub trace: String,
}

/// Who owns a task or conversation — the abort-propagation graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ownership {
    /// Owned by a conversation (the normal case; aborting the conversation's
    /// run aborts conversation-owned tasks).
    Conversation { id: String },
    /// Owned by another task (child tasks; aborts cascade bottom-up).
    Task { id: String },
    /// No owner: background machinery only.
    Ownerless,
}

impl Ownership {
    pub fn conversation(id: impl Into<String>) -> Self {
        Self::Conversation { id: id.into() }
    }
}

/// A durable state machine record. A checkpoint is saved data, not a stack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    /// `px.generation`, `px.tool`, `px.compaction`, or a custom kind.
    pub kind: String,
    /// Checkpoint schema version — must match the definition's version.
    pub kind_version: u32,
    pub owner: Ownership,
    /// The conversation whose transcript the task affects (if any).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    pub status: TaskStatus,
    pub checkpoint: Value,
    /// The phase the task is currently in (None = not started).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_phase: Option<String>,
    /// Background tasks are abort boundaries: a parent's abort does not cross them.
    #[serde(default)]
    pub background: bool,
    /// Abort with reason `restart` when a later harness finds this task live.
    #[serde(default)]
    pub abandon_on_restart: bool,
    /// Consecutive cut-offs (crash-loop counter); reset on successful progress.
    #[serde(default)]
    pub restarts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<TaskOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<TraceCarrier>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskStatus {
    /// Committed; the scheduler will run it.
    Pending,
    /// Claimed by the live scheduler.
    Running,
    /// Persisted sleep — survives restarts; resumes when the clock reaches `until`.
    Sleeping { until: i64 },
    /// Suspended until all `on` task outcomes are terminal.
    Waiting { on: Vec<String> },
    /// Blocked by a crash loop or operator; needs `retry_task` / `abort_task`.
    Parked { reason: String },
    /// Terminal; `outcome` carries the value.
    Terminal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskOutcome {
    Completed { value: Value },
    Failed { error: String },
    Aborted { reason: AbortReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbortReason {
    Requested,
    ParentAborted,
    Restart,
    Superseded,
    Expired,
}

/// Options applied when creating a task.
#[derive(Debug, Clone, Default)]
pub struct TaskOptions {
    pub background: bool,
    pub abandon_on_restart: bool,
    pub trace: Option<TraceCarrier>,
}

/// An admitted input or write that can be waited on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Submission {
    pub id: String,
    pub conversation_id: String,
    /// Caller-chosen idempotency key. Re-submitting the same key returns the
    /// existing submission; enforced by a UNIQUE index in storage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    pub payload: SubmissionPayload,
    pub status: SubmissionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<TraceCarrier>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SubmissionPayload {
    /// Model input: starts (or steers into) a run.
    Input {
        content: String,
        #[serde(default)]
        attachments: Vec<Value>,
    },
    /// A write: appends an entry without any model invocation.
    Write { entry: Entry },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SubmissionStatus {
    Pending,
    Done {
        answer: Value,
    },
    Unanswered {
        reason: UnansweredReason,
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnansweredReason {
    RunFailed,
    Reset,
    Stale,
    Withdrawn,
    InvalidRequest,
}

/// A conversation record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRow {
    pub id: String,
    pub ownership: Ownership,
    pub created_at: i64,
}
