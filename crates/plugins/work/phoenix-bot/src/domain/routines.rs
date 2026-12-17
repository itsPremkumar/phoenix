use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotRoutine {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub description: Option<String>,
    pub cron_expression: Option<String>,
    pub interval_seconds: Option<u64>,
    pub enabled: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub total_runs: u64,
    /// The ordered steps the routine delivers, decoded from the stored row.
    #[serde(default)]
    pub steps: Vec<String>,
    /// The schedule trigger exactly as stored (the consumer owns its shape).
    #[serde(default)]
    pub trigger: serde_json::Value,
    /// The stored routine state verbatim (`active`, `paused`, ...).
    #[serde(default)]
    pub state: String,
}
