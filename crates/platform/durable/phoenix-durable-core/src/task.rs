use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entry::Entry;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceCarrier {
    pub trace: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ownership {
    Conversation { id: String },
    Task { id: String },
    Ownerless,
}

impl Ownership {
    pub fn conversation(id: impl Into<String>) -> Self {
        Self::Conversation { id: id.into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRecord {
    pub id: String,
    pub kind: String,
    pub kind_version: u32,
    pub owner: Ownership,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    pub status: TaskStatus,
    pub checkpoint: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_phase: Option<String>,
    #[serde(default)]
    pub background: bool,
    #[serde(default)]
    pub abandon_on_restart: bool,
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
    Pending,
    Running,
    Sleeping { until: i64 },
    Waiting { on: Vec<String> },
    Parked { reason: String },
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

#[derive(Debug, Clone, Default)]
pub struct TaskOptions {
    pub background: bool,
    pub abandon_on_restart: bool,
    pub trace: Option<TraceCarrier>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Submission {
    pub id: String,
    pub conversation_id: String,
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
    Input {
        content: String,
        #[serde(default)]
        attachments: Vec<Value>,
    },
    Write {
        entry: Entry,
    },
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationRow {
    pub id: String,
    pub ownership: Ownership,
    pub created_at: i64,
}
