//! Row models for the brain agent's SurrealDB tables.
//!
//! Field shapes follow the upstream SQLite schema so the port stays
//! behavior-compatible: timestamps stay RFC 3339 strings (the SQL layer
//! wrote strings), counters stay integers, and optional columns map to
//! `Option`. `GoalState` round-trips through the engine and therefore
//! derives the SDK's `SurrealValue`; `Session` is constructed in Rust and
//! consumed by Wave-2 repositories, so it only needs serde for now.

use chrono::{DateTime, Utc};
// The derive and the trait share this name; importing it once makes the
// derive resolve under edition 2024's stricter path rules.
use surrealdb::types::SurrealValue;
use uuid::Uuid;

/// One session's goal, as the goal manager reads and writes it.
///
/// `record_id` is the goal's UUID. It is a plain field, not the record's
/// `id`: SurrealDB reserves `id` for the record id itself, and every typed
/// row in this codebase carries its UUID in a `record_id` column instead.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, SurrealValue)]
pub struct GoalState {
    pub record_id: String,
    pub session_id: String,
    pub goal_text: String,
    /// `active`, `paused` or `completed`.
    pub state: String,
    pub turns_used: i64,
    pub max_turns: u32,
    pub consecutive_parse_failures: i64,
    pub judge_verdict: Option<String>,
    pub judge_reason: Option<String>,
    pub channel: Option<String>,
    pub channel_chat_id: Option<String>,
    /// RFC 3339, matching the SQL layer's text timestamps.
    pub created_at: String,
    pub updated_at: String,
}

impl GoalState {
    /// A fresh active goal with zeroed counters and current timestamps.
    pub fn new(
        session_id: Uuid,
        goal_text: String,
        channel: Option<String>,
        channel_chat_id: Option<String>,
        max_turns: Option<u32>,
    ) -> Self {
        let now = Utc::now().to_rfc3339();
        Self {
            record_id: Uuid::new_v4().to_string(),
            session_id: session_id.to_string(),
            goal_text,
            state: "active".to_string(),
            turns_used: 0,
            max_turns: max_turns.unwrap_or(20),
            consecutive_parse_failures: 0,
            judge_verdict: None,
            judge_reason: None,
            channel,
            channel_chat_id,
            created_at: now.clone(),
            updated_at: now,
        }
    }
}

/// One chat session, as the session service creates it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub title: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
    pub model: Option<String>,
    pub provider_name: Option<String>,
    pub token_count: i64,
    pub total_cost: f64,
    pub working_directory: Option<String>,
    pub auto_title_attempted: bool,
    pub project_id: Option<String>,
    pub channel_chat_key: Option<String>,
}

/// One tracked project grouping sessions and files.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub repo_remote: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Project {
    /// A fresh project with current timestamps.
    pub fn new(name: String, description: Option<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name,
            description,
            repo_remote: None,
            created_at: now,
            updated_at: now,
        }
    }
}

/// One tracked file belonging to a session.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct File {
    pub id: Uuid,
    pub session_id: Uuid,
    pub path: String,
    pub content: String,
    pub size: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One chat message inside a session's transcript.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub session_id: Uuid,
    /// `"user"` or `"assistant"`.
    pub role: String,
    pub content: String,
    pub sequence: i64,
    pub created_at: DateTime<Utc>,
    pub token_count: Option<i64>,
    pub cost: Option<f64>,
    pub input_tokens: Option<i64>,
    pub cache_creation_tokens: Option<i64>,
    pub cache_read_tokens: Option<i64>,
    pub thinking: Option<String>,
    pub duration_secs: Option<f64>,
}

/// One scheduled cron job.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CronJob {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub prompt: String,
    pub cron_expr: String,
    pub timezone: String,
    pub deliver_to: Option<String>,
    pub deliver_api_key: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub profile_name: String,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

impl CronJob {
    /// The engine-side column list shared by every job SELECT.
    pub const FIELD_LIST: &'static str = "record_id, name, enabled, prompt, cron_expr, \
         timezone, deliver_to, deliver_api_key, provider, model, profile_name, \
         last_run_at, next_run_at, created_at";
}

/// One recorded cron job run.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, surrealdb::types::SurrealValue)]
pub struct CronJobRun {
    pub job_id: String,
    pub status: String,
    pub detail: Option<String>,
    /// RFC 3339, matching the engine-side text timestamps.
    pub ran_at: String,
}

/// A partial cron-job update. `Some(None)` clears a field back to NULL;
/// `None` leaves it untouched.
#[derive(Debug, Clone, Default)]
pub struct CronJobPatch {
    pub provider: Option<Option<String>>,
    pub model: Option<Option<String>>,
    pub deliver_to: Option<Option<String>>,
    pub deliver_api_key: Option<Option<String>>,
    pub prompt: Option<String>,
    pub cron_expr: Option<String>,
    pub timezone: Option<String>,
    pub enabled: Option<bool>,
}
