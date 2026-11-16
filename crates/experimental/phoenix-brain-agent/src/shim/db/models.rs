use chrono::{DateTime, Utc};
use surrealdb::types::SurrealValue;
use uuid::Uuid;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, SurrealValue)]
pub struct GoalState {
    pub record_id: String,
    pub session_id: String,
    pub goal_text: String,
    pub state: String,
    pub turns_used: i64,
    pub max_turns: u32,
    pub consecutive_parse_failures: i64,
    pub judge_verdict: Option<String>,
    pub judge_reason: Option<String>,
    pub channel: Option<String>,
    pub channel_chat_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl GoalState {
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Message {
    pub id: Uuid,
    pub session_id: Uuid,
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
    pub const FIELD_LIST: &'static str = "record_id, name, enabled, prompt, cron_expr, \
         timezone, deliver_to, deliver_api_key, provider, model, profile_name, \
         last_run_at, next_run_at, created_at";
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, surrealdb::types::SurrealValue)]
pub struct CronJobRun {
    pub job_id: String,
    pub status: String,
    pub detail: Option<String>,
    pub ran_at: String,
}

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
