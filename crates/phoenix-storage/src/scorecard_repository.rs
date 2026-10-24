//! The turn scorecard contract.
//!
//! Beyond Hermes: its review fork only asks "what should I save from this
//! turn?" and never "how well did this turn go?" — there is no structured
//! post-turn verdict anywhere upstream, and its persistence is file-shaped
//! JSON sidecars. Phoenix scores every turn it reviews on three dimensions
//! (goal adherence, tool efficiency, verification evidence), records what
//! worked, what failed, and the one improvement the next turn should attempt.
//!
//! # Storage rule
//!
//! **SurrealDB is the database for scorecards** — the adapter lives in
//! `phoenix-storage-surrealdb` over the `review_scorecard` table. Per the
//! project's standing storage rule, a native Phoenix store is built *only*
//! where SurrealDB genuinely cannot support the data; scorecards are plain
//! owner-scoped rows SurrealDB serves natively, so no second implementation
//! exists here. Without a SurrealDB repository configured, scorecards are
//! judged but not recorded (fail-closed), never silently rerouted to another
//! store.
//!
//! The scores feed the self-awareness surface (`/api/self/status`) and are the
//! outcome signal the evolution engine and the skill curator can correlate
//! against skill usage — the linkage Hermes lacks entirely.

use async_trait::async_trait;
use phoenix_core::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The self-review verdict for one turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScorecardVerdict {
    /// The turn did what it set out to do, with evidence.
    Effective,
    /// The turn made progress but left gaps.
    Partial,
    /// The turn did not advance the work.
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

/// One turn's self-review: the scorecard the review fork files after a turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnScorecard {
    /// The row id, assigned by the store on write.
    #[serde(default)]
    pub id: Option<String>,
    /// The run that produced the turn.
    pub run_id: String,
    /// The thread the turn belongs to.
    pub thread_id: String,
    /// The zero-based turn index within the run, when known.
    #[serde(default)]
    pub turn: u32,
    /// The self-review verdict.
    pub verdict: ScorecardVerdict,
    /// Did the turn serve the user's actual ask? 0..=100.
    pub goal_adherence: u8,
    /// Were tool calls purposeful and few? 0..=100.
    pub tool_efficiency: u8,
    /// Was the answer grounded in verified evidence? 0..=100.
    pub verification_evidence: u8,
    /// What concretely worked, one sentence.
    #[serde(default)]
    pub what_worked: String,
    /// What concretely failed or stalled, one sentence.
    #[serde(default)]
    pub what_failed: String,
    /// The one improvement the next turn should attempt.
    #[serde(default)]
    pub next_turn_improvement: String,
    /// The skill or memory proposals this turn's review staged, by name.
    #[serde(default)]
    pub proposals: Vec<String>,
    /// The reviewing model.
    #[serde(default)]
    pub model: Option<String>,
    /// How long the self-review took.
    #[serde(default)]
    pub duration_ms: u64,
    /// When the row was written (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
}

/// The rolling efficacy signal over recent scorecards.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScorecardAverages {
    /// How many scorecards the averages cover.
    pub turns: u64,
    pub goal_adherence: f64,
    pub tool_efficiency: f64,
    pub verification_evidence: f64,
    /// The share of turns scored effective, in basis points 0..=10 000.
    pub effective_rate_bp: f64,
}

/// Owner-scoped persistence for turn scorecards.
///
/// Implemented only by the SurrealDB adapter
/// (`phoenix-storage-surrealdb::SurrealScorecardRepository`), per the storage
/// rule: SurrealDB is the database, and a native Phoenix store is built only
/// where SurrealDB cannot support the data.
#[async_trait]
pub trait ScorecardRepository: Send + Sync {
    /// A copy of this repository bound to another owner.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn ScorecardRepository>;

    /// Append one scorecard; returns the assigned id.
    async fn record_scorecard(&self, scorecard: &TurnScorecard) -> Result<String>;

    /// One thread's scorecards, oldest first.
    async fn list_thread_scorecards(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<TurnScorecard>>;

    /// The most recent scorecards across threads, newest first.
    async fn recent_scorecards(&self, limit: usize) -> Result<Vec<TurnScorecard>>;

    /// The rolling averages over the most recent `limit` scorecards.
    async fn average_scores(&self, limit: usize) -> Result<ScorecardAverages>;
}
