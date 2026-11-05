//! Multi-Agent Independent Council & Cross-Examination Protocol.
//!
//! Provides adversarial check-and-balance verification for high-stakes tasks,
//! critical code mutations, and security-sensitive operations. Multiple autonomous
//! personas examine proposals independently and vote or critique before execution.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CouncilRole {
    SecurityAuditor,
    PerformanceArchitect,
    DomainExpert,
    AdversarialSkeptic,
    SafetyEthics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CouncilVerdict {
    Approve,
    ApproveWithConditions,
    RequestRevision,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouncilOpinion {
    pub reviewer_id: String,
    pub role: CouncilRole,
    pub verdict: CouncilVerdict,
    pub confidence_score: f32, // 0.0 to 1.0
    pub critique: String,
    pub conditions: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouncilReviewSession {
    pub session_id: String,
    pub task_id: String,
    pub proposal_summary: String,
    pub opinions: Vec<CouncilOpinion>,
    pub required_consensus_threshold: f32, // e.g. 0.75
    pub final_verdict: Option<CouncilVerdict>,
    pub resolved_at: Option<DateTime<Utc>>,
}

impl CouncilReviewSession {
    pub fn new(
        task_id: impl Into<String>,
        proposal_summary: impl Into<String>,
        threshold: f32,
    ) -> Self {
        Self {
            session_id: format!("council_{}", uuid::Uuid::new_v4().simple()),
            task_id: task_id.into(),
            proposal_summary: proposal_summary.into(),
            opinions: Vec::new(),
            required_consensus_threshold: threshold.clamp(0.5, 1.0),
            final_verdict: None,
            resolved_at: None,
        }
    }

    pub fn submit_opinion(&mut self, opinion: CouncilOpinion) {
        self.opinions.push(opinion);
    }

    /// Evaluates all gathered opinions against consensus criteria.
    pub fn evaluate_verdict(&mut self) -> CouncilVerdict {
        if self.opinions.is_empty() {
            let v = CouncilVerdict::RequestRevision;
            self.final_verdict = Some(v);
            return v;
        }

        let mut approval_weight = 0.0f32;
        let mut total_weight = 0.0f32;
        let mut has_hard_reject = false;

        for op in &self.opinions {
            let weight = op.confidence_score.clamp(0.1, 1.0);
            total_weight += weight;

            match op.verdict {
                CouncilVerdict::Approve => {
                    approval_weight += weight;
                }
                CouncilVerdict::ApproveWithConditions => {
                    approval_weight += weight * 0.8;
                }
                CouncilVerdict::RequestRevision => {
                    approval_weight += weight * 0.2;
                }
                CouncilVerdict::Reject => {
                    has_hard_reject = true;
                }
            }
        }

        let consensus_score = if total_weight > 0.0 {
            approval_weight / total_weight
        } else {
            0.0
        };

        let verdict = if has_hard_reject && consensus_score < 0.9 {
            CouncilVerdict::Reject
        } else if consensus_score >= self.required_consensus_threshold {
            let has_conditions = self.opinions.iter().any(|op| !op.conditions.is_empty());
            if has_conditions {
                CouncilVerdict::ApproveWithConditions
            } else {
                CouncilVerdict::Approve
            }
        } else if consensus_score >= 0.4 {
            CouncilVerdict::RequestRevision
        } else {
            CouncilVerdict::Reject
        };

        self.final_verdict = Some(verdict);
        self.resolved_at = Some(Utc::now());
        verdict
    }

    pub fn is_approved(&self) -> bool {
        matches!(
            self.final_verdict,
            Some(CouncilVerdict::Approve) | Some(CouncilVerdict::ApproveWithConditions)
        )
    }
}
