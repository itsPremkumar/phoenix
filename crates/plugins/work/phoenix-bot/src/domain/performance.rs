use serde::{Deserialize, Serialize};

/// What this build can honestly say about one bot's record.
///
/// Every count that has a real source is a number; every count this build
/// cannot measure is `None`, which the client renders as "not reported"
/// instead of a zero or a perfect rate. `basis` travels with the answer and
/// says exactly which is which.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotPerformance {
    pub bot_id: String,
    pub bot_name: String,
    pub display_name: String,
    pub role: String,
    pub department: String,
    /// No reputation model is measured in this build; `None`, never a score
    /// derived from token volume.
    pub reputation_score: Option<u32>,
    pub reputation_tier: String,
    /// `None` when no per-run outcome is recorded; never a literal 100%.
    pub success_rate_percent: Option<f64>,
    pub total_runs: f64,
    pub completed_runs: Option<f64>,
    pub failed_runs: Option<u64>,
    pub avg_duration_seconds: Option<f64>,
    pub routine_runs: Option<u64>,
    pub routines: Option<u64>,
    pub basis: String,
    pub usage: BotUsage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BotUsage {
    pub runs: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_micros: u64,
}
