//! Episodic Memory & Trajectory Logging.
//!
//! Preserves detailed execution episodes, decision points, tool call inputs/outputs,
//! and outcomes to allow trajectory inspection, retrospective post-mortems, and replay.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeOutcome {
    Success,
    PartialSuccess,
    Failed,
    Aborted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrajectoryStep {
    pub step_index: usize,
    pub timestamp: DateTime<Utc>,
    pub thought: Option<String>,
    pub action_type: String,
    pub action_input: Value,
    pub action_output: Value,
    pub error: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionEpisode {
    pub episode_id: String,
    pub ticket_id: String,
    pub domain: String,
    pub intent: String,
    pub steps: Vec<TrajectoryStep>,
    pub outcome: EpisodeOutcome,
    pub summary: String,
    pub lessons_learned: Vec<String>,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

impl ExecutionEpisode {
    pub fn new(
        ticket_id: impl Into<String>,
        domain: impl Into<String>,
        intent: impl Into<String>,
    ) -> Self {
        Self {
            episode_id: format!("ep_{}", uuid::Uuid::new_v4().simple()),
            ticket_id: ticket_id.into(),
            domain: domain.into(),
            intent: intent.into(),
            steps: Vec::new(),
            outcome: EpisodeOutcome::Success,
            summary: String::new(),
            lessons_learned: Vec::new(),
            started_at: Utc::now(),
            completed_at: None,
        }
    }

    pub fn record_step(
        &mut self,
        thought: Option<String>,
        action_type: impl Into<String>,
        action_input: Value,
        action_output: Value,
        error: Option<String>,
        duration_ms: u64,
    ) {
        let step = TrajectoryStep {
            step_index: self.steps.len(),
            timestamp: Utc::now(),
            thought,
            action_type: action_type.into(),
            action_input,
            action_output,
            error,
            duration_ms,
        };
        self.steps.push(step);
    }

    pub fn finish(
        &mut self,
        outcome: EpisodeOutcome,
        summary: impl Into<String>,
        lessons: Vec<String>,
    ) {
        self.outcome = outcome;
        self.summary = summary.into();
        self.lessons_learned = lessons;
        self.completed_at = Some(Utc::now());
    }

    pub fn total_steps(&self) -> usize {
        self.steps.len()
    }
}
