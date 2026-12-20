//! Owner-scoped durable records for the desktop embodiment domain.
//!
//! Sessions, observation metadata, actions, approvals and annotations are
//! written through this contract. Observations carry only metadata - bounds,
//! monitor layout, window title and an `artifact_ref` pointer to a recorded
//! artifact - never frame bytes. Every method is scoped to the owner the
//! repository was built with; `scoped_to` returns a handle for another owner.

use crate::desktop::{
    DesktopActionRow, DesktopAnnotationRow, DesktopApprovalRow, DesktopObservationRow,
    DesktopSessionRow,
};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait DesktopRepository: Send + Sync {
    /// A handle over the same store scoped to `owner_id`.
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn DesktopRepository>;

    /// Create a session row. A duplicate `session_id` is rejected.
    async fn start_session(
        &self,
        session_id: &str,
        platform: &str,
        backend: &str,
        model_roles: &serde_json::Value,
    ) -> Result<DesktopSessionRow>;

    async fn session(&self, session_id: &str) -> Result<Option<DesktopSessionRow>>;

    /// Move a session to another lifecycle state.
    async fn update_session_status(
        &self,
        session_id: &str,
        status: &str,
    ) -> Result<DesktopSessionRow>;

    /// Terminate a session, stamping `ended_at` once.
    async fn end_session(&self, session_id: &str) -> Result<DesktopSessionRow>;

    async fn list_sessions(&self, limit: usize) -> Result<Vec<DesktopSessionRow>>;

    /// Record one observation envelope's metadata against an owned session.
    ///
    /// `bounds` is a JSON object, `monitors` a JSON array of monitor objects,
    /// and `artifact_ref` an optional bounded pointer to a recorded artifact.
    async fn record_observation(
        &self,
        session_id: &str,
        observation_id: i64,
        bounds: &serde_json::Value,
        monitors: &serde_json::Value,
        window: Option<&str>,
        artifact_ref: Option<&str>,
    ) -> Result<DesktopObservationRow>;

    async fn list_observations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopObservationRow>>;

    /// Record one action, its optional target and outcome against an owned
    /// session.
    async fn record_action(
        &self,
        session_id: &str,
        observation_id: i64,
        action: &serde_json::Value,
        target: Option<&serde_json::Value>,
        outcome: &str,
        latency_ms: Option<i64>,
    ) -> Result<DesktopActionRow>;

    async fn list_actions(&self, session_id: &str, limit: usize) -> Result<Vec<DesktopActionRow>>;

    /// Open a review-gate request in the `pending` state.
    async fn request_approval(
        &self,
        session_id: &str,
        review_id: i64,
        summary: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow>;

    /// Decide a pending request exactly once.
    ///
    /// `decision` is one of `approved`, `denied` or `cancelled`. A request
    /// that was already decided is a conflict, not a second transition.
    async fn decide_approval(
        &self,
        session_id: &str,
        review_id: i64,
        decision: &str,
        principal: &str,
    ) -> Result<DesktopApprovalRow>;

    async fn approval(
        &self,
        session_id: &str,
        review_id: i64,
    ) -> Result<Option<DesktopApprovalRow>>;

    async fn list_approvals(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopApprovalRow>>;

    /// Record one batch of HUD annotation shapes against an owned session.
    async fn record_annotation(
        &self,
        session_id: &str,
        shapes: &serde_json::Value,
    ) -> Result<DesktopAnnotationRow>;

    async fn list_annotations(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<DesktopAnnotationRow>>;
}
