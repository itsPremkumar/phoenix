use crate::{
    feedback::{FeedbackEvent, FeedbackOpportunity, FeedbackStats, StoredBelief, StoredDecision},
    FeedbackKind,
};
use async_trait::async_trait;
use phoenix_core::Result;

/// A feedback event to persist.
#[derive(Debug, Clone)]
pub struct FeedbackSubmission<'a> {
    pub kind: FeedbackKind,
    pub tool: Option<&'a str>,
    pub success: Option<bool>,
    pub error_kind: Option<&'a str>,
    pub message: Option<&'a str>,
    pub run_id: Option<&'a str>,
    pub thread_id: Option<&'a str>,
    pub digest: Option<&'a str>,
}

#[async_trait]
pub trait LearningRepository: Send + Sync {
    async fn record_feedback(&self, feedback: FeedbackSubmission<'_>) -> Result<FeedbackEvent>;
    async fn list_feedback(&self, kind: Option<&str>, limit: usize) -> Result<Vec<FeedbackEvent>>;
    async fn feedback_stats(&self, since_days: u64) -> Result<FeedbackStats>;
    async fn feedback_opportunities(&self, since_days: u64) -> Result<Vec<FeedbackOpportunity>>;
    async fn store_decision(&self, decision: &StoredDecision) -> Result<()>;
    async fn list_decisions(&self, limit: usize) -> Result<Vec<StoredDecision>>;
    async fn clear_decisions(&self) -> Result<usize>;
    async fn store_belief(&self, belief: &StoredBelief) -> Result<()>;
    async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredBelief>>;
    async fn touch_belief(&self, key: &str) -> Result<bool>;
}
