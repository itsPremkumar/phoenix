//! Owner-scoped turn review verdicts and measured efficacy repository contract.

use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScorecardVerdict {
    Effective,
    Partial,
    Ineffective,
}

impl ScorecardVerdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScorecardVerdict::Effective => "effective",
            ScorecardVerdict::Partial => "partial",
            ScorecardVerdict::Ineffective => "ineffective",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "effective" => ScorecardVerdict::Effective,
            "partial" => ScorecardVerdict::Partial,
            "ineffective" => ScorecardVerdict::Ineffective,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnScorecard {
    #[serde(default)]
    pub id: Option<String>,
    pub run_id: String,
    pub thread_id: String,
    #[serde(default)]
    pub turn: u32,
    pub verdict: ScorecardVerdict,
    pub goal_adherence: u8,
    pub tool_efficiency: u8,
    pub verification_evidence: u8,
    #[serde(default)]
    pub what_worked: String,
    #[serde(default)]
    pub what_failed: String,
    #[serde(default)]
    pub next_turn_improvement: String,
    #[serde(default)]
    pub proposals: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScorecardAverages {
    pub turns: u64,
    pub goal_adherence: f64,
    pub tool_efficiency: f64,
    pub verification_evidence: f64,
    pub effective_rate_bp: f64,
}

#[async_trait]
pub trait ScorecardRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScorecardRepository>;
    async fn record_scorecard(&self, scorecard: &TurnScorecard) -> Result<String>;
    async fn list_thread_scorecards(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<TurnScorecard>>;
    async fn recent_scorecards(&self, limit: usize) -> Result<Vec<TurnScorecard>>;
    async fn average_scores(&self, limit: usize) -> Result<ScorecardAverages>;
}
