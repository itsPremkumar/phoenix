//! Recovered backend-neutral contracts; no database implementation.

use chrono::{DateTime, Utc};

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct CronJobRow {
    pub id: String,
    pub owner_id: Option<String>,
    pub name: String,
    pub expression: String,
    pub timezone: String,
    pub prompt: String,
    pub session_mode: String,
    pub thread_id: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub enabled: bool,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub last_error: Option<String>,
    pub run_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

impl CronJobRow {
    pub fn next_run(&self) -> Option<DateTime<Utc>> {
        self.next_run_at
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde :: Serialize, serde :: Deserialize)]
pub struct CronJobRunRow {
    pub id: String,
    pub job_id: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewCronJob {
    pub name: String,
    pub expression: String,
    pub timezone: String,
    pub prompt: String,
    pub session_mode: String,
    pub thread_id: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub owner_id: Option<String>,
    pub next_run_at: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CronJobUpdate {
    pub name: Option<String>,
    pub expression: Option<String>,
    pub timezone: Option<String>,
    pub prompt: Option<String>,
    pub session_mode: Option<String>,
    pub model_id: Option<String>,
    pub deliver_to: Option<String>,
    pub enabled: Option<bool>,
    pub next_run_at: Option<Option<String>>,
}
