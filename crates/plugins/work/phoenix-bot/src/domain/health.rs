use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const HEARTBEAT_STALE_SECONDS: i64 = 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotHealthRow {
    pub bot_name: String,
    pub status: String,
    pub liveness: String,
    pub is_responsive: bool,
    pub seconds_since_heartbeat: Option<i64>,
    pub last_heartbeat: Option<DateTime<Utc>>,
    pub active_task_id: Option<String>,
    pub lease_expired: bool,
    pub heartbeat_parse_error: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HealthSummary {
    pub total: usize,
    pub healthy: usize,
    pub stale: usize,
    pub stalled: usize,
    pub dead: usize,
    pub sleeping: usize,
    pub suspended: usize,
    pub archived: usize,
    #[serde(default)]
    pub paused: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetHealthOverview {
    pub timestamp: DateTime<Utc>,
    pub summary: HealthSummary,
    pub fleet_health_score: f64,
    pub bots: Vec<BotHealthRow>,
    pub stalled_workers: Vec<String>,
    pub kill_switch: bool,
}
