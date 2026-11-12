//! Bot liveness, heartbeat tracking, and fleet-wide health summaries.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// How long a bot may go without a heartbeat before the fleet calls it dead.
///
/// A worker that says hello every few seconds has gone quiet for a minute
/// because something is wrong with it, not because it is busy.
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
    /// The bots the operator paused. Pausing is a flag, not a state, so it has
    /// a count of its own.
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
