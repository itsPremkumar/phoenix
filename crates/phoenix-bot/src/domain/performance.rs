//! Reputation metrics, evaluation tiers, and run attribution.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotPerformance {
    pub bot_id: String,
    pub bot_name: String,
    pub display_name: String,
    pub role: String,
    pub department: String,
    pub reputation_score: u32,
    pub reputation_tier: String,
    pub success_rate_percent: f64,
    pub total_runs: f64,
    pub completed_runs: f64,
    pub failed_runs: u64,
    pub avg_duration_seconds: f64,
    pub routine_runs: u64,
    pub routines: u64,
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
