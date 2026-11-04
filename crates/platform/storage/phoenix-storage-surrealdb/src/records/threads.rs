//! Thread state, history, branches, artifacts, feedback, and roster record types.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadStateRow {
    pub thread_id: String,
    pub key: String,
    pub value: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadHistoryRow {
    pub id: String,
    pub thread_id: String,
    pub seq: i64,
    pub kind: String,
    pub payload: String,
    pub previous_message_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadBranchRow {
    pub id: String,
    pub thread_id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub state: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadFeedbackRow {
    pub id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub category: String,
    pub rating: i64,
    pub comment: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadUploadRow {
    pub id: String,
    pub thread_id: String,
    pub filename: String,
    pub path: String,
    pub bytes: i64,
    pub content_type: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadArtifactRow {
    pub id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub path: String,
    pub kind: Option<String>,
    pub bytes: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSuggestionRow {
    pub id: String,
    pub thread_id: String,
    pub kind: String,
    pub text: String,
    pub used: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadScheduledTaskRow {
    pub id: String,
    pub thread_id: String,
    pub kind: String,
    pub spec: String,
    pub state: String,
    pub due_at: Option<String>,
    pub last_run_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadAgentMessageRow {
    pub id: String,
    pub thread_id: String,
    pub from_agent: String,
    pub to_agent: Option<String>,
    pub kind: String,
    pub content: String,
    pub status: String,
    pub read_at: Option<String>,
    pub acked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadAgentRosterRow {
    pub thread_id: String,
    pub agent_name: String,
    pub role: Option<String>,
    pub status: String,
    pub updated_at: String,
}
