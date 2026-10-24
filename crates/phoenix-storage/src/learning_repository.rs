//! Backend-neutral persistence contract for the learning ledger and cache.

use async_trait::async_trait;
use phoenix_core::Result;

use crate::{
    FeedbackKind,
    feedback::{FeedbackEvent, FeedbackOpportunity, FeedbackStats, StoredBelief, StoredDecision},
};

#[async_trait]
pub trait LearningRepository: Send + Sync {
    async fn record_feedback(
        &self,
        kind: FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> Result<FeedbackEvent>;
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

#[async_trait]
impl LearningRepository for crate::Store {
    async fn record_feedback(
        &self,
        kind: FeedbackKind,
        tool: Option<&str>,
        success: Option<bool>,
        error_kind: Option<&str>,
        message: Option<&str>,
        run_id: Option<&str>,
        thread_id: Option<&str>,
        digest: Option<&str>,
    ) -> Result<FeedbackEvent> {
        crate::Store::record_feedback(
            self, kind, tool, success, error_kind, message, run_id, thread_id, digest,
        )
        .await
    }
    async fn list_feedback(&self, kind: Option<&str>, limit: usize) -> Result<Vec<FeedbackEvent>> {
        crate::Store::list_feedback(self, kind, limit).await
    }
    async fn feedback_stats(&self, since_days: u64) -> Result<FeedbackStats> {
        crate::Store::feedback_stats(self, since_days).await
    }
    async fn feedback_opportunities(&self, since_days: u64) -> Result<Vec<FeedbackOpportunity>> {
        crate::Store::feedback_opportunities(self, since_days).await
    }
    async fn store_decision(&self, decision: &StoredDecision) -> Result<()> {
        crate::Store::store_decision(self, decision).await
    }
    async fn list_decisions(&self, limit: usize) -> Result<Vec<StoredDecision>> {
        crate::Store::list_decisions(self, limit).await
    }
    async fn clear_decisions(&self) -> Result<usize> {
        crate::Store::clear_decisions(self).await
    }
    async fn store_belief(&self, belief: &StoredBelief) -> Result<()> {
        crate::Store::store_belief(self, belief).await
    }
    async fn list_stored_beliefs(
        &self,
        confidence: Option<&str>,
        limit: usize,
    ) -> Result<Vec<StoredBelief>> {
        crate::Store::list_stored_beliefs(self, confidence, limit).await
    }
    async fn touch_belief(&self, key: &str) -> Result<bool> {
        crate::Store::touch_belief(self, key).await
    }
}
