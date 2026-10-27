//! Backend-neutral contract for the evidence-backed proactive agenda.
//!
//! New proactive state is persisted in Phoenix's primary SurrealDB through the repository
//! contract below. A missing adapter is an unavailable feature, never a silent SQLite write.

use async_trait::async_trait;
use chrono::DateTime;
use phoenix_core::{PhoenixError, Result};
use serde::{Deserialize, Serialize};

const MAX_TEXT_BYTES: usize = 4_000;
const MAX_EVIDENCE_ITEMS: usize = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveCandidate {
    pub id: String,
    pub owner_id: String,
    pub dedup_key: String,
    pub source: String,
    pub source_event_id: Option<String>,
    pub title: String,
    pub summary: String,
    pub evidence: serde_json::Value,
    pub confidence: f64,
    pub urgency: f64,
    pub impact: f64,
    pub risk: f64,
    pub priority: f64,
    pub rationale: String,
    pub status: String,
    pub goal_id: Option<String>,
    pub promoted_goal_id: Option<String>,
    pub decision_reason: Option<String>,
    pub snoozed_until: Option<String>,
    pub expires_at: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_seen_at: String,
    pub score_version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveCandidateInput {
    pub owner_id: String,
    pub dedup_key: String,
    pub source: String,
    pub source_event_id: Option<String>,
    pub title: String,
    pub summary: String,
    pub evidence: serde_json::Value,
    pub confidence: f64,
    pub urgency: f64,
    pub impact: f64,
    pub risk: f64,
    pub goal_id: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProactiveCandidateUpsert {
    pub candidate: Option<ProactiveCandidate>,
    pub deduplicated: bool,
    pub suppressed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProactiveCandidateDecision {
    Accept,
    Dismiss,
    Snooze,
    Unsnooze,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveCandidateEvent {
    pub id: String,
    pub candidate_id: String,
    pub event_type: String,
    pub from_status: Option<String>,
    pub to_status: Option<String>,
    pub details: serde_json::Value,
    pub created_at: String,
}

/// Durable source signal accepted for processing. The payload remains evidence
/// and can only create or refresh a candidate after server-side validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveSignalReceipt {
    pub id: String,
    pub source: String,
    pub source_event_id: String,
    pub status: String,
    pub attempts: i64,
    pub cycle_attempts: i64,
    pub retry_cycles: i64,
    pub available_at: String,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProactiveReconciliationReport {
    pub expired: usize,
    pub unsnoozed: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveSignalEvent {
    pub id: String,
    pub signal_id: String,
    pub event_type: String,
    pub details: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveNotificationPreferences {
    pub owner_id: String,
    pub enabled: bool,
    pub minimum_priority: f64,
    pub quiet_start: Option<String>,
    pub quiet_end: Option<String>,
    pub timezone: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveNotificationReceipt {
    pub id: String,
    pub candidate_id: String,
    pub state: String,
    pub channel: String,
    pub available_at: String,
    pub delivered_at: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactivePlanApproval {
    pub id: String,
    pub candidate_id: String,
    pub goal_id: String,
    pub plan_digest: String,
    pub approved_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveGoalEvent {
    pub id: String,
    pub goal_id: String,
    pub sequence: i64,
    pub kind: String,
    pub from_state: Option<String>,
    pub to_state: Option<String>,
    pub detail: serde_json::Value,
    pub created_at: String,
}

/// Human or system assessment of a proactive intervention. User feedback and
/// independently verified execution outcomes stay distinguishable for later
/// evaluation and are never treated as authorization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveOutcome {
    pub id: String,
    pub candidate_id: String,
    pub kind: String,
    pub source: String,
    pub rating: Option<i8>,
    pub detail: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProactiveOutcomeInput {
    pub kind: String,
    pub rating: Option<i8>,
    pub detail: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProactiveMetrics {
    pub candidates_total: u64,
    pub candidates_proposed: u64,
    pub candidates_accepted: u64,
    pub candidates_dismissed: u64,
    pub candidates_snoozed: u64,
    pub candidates_completed: u64,
    pub candidates_expired: u64,
    pub signals_queued: u64,
    pub signals_dead: u64,
    pub notifications_delivered: u64,
    pub notifications_suppressed: u64,
    pub candidate_decisions: u64,
    pub feedback_total: u64,
    pub feedback_useful: u64,
    pub feedback_not_useful: u64,
    pub feedback_false_positive: u64,
    pub verified_successes: u64,
    pub acceptance_rate: f64,
    pub dismissal_rate: f64,
    pub completion_rate: f64,
}

#[async_trait]
pub trait ProactiveCandidateRepository: Send + Sync {
    async fn upsert(&self, input: &ProactiveCandidateInput) -> Result<ProactiveCandidateUpsert>;
    async fn list(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidate>>;
    async fn get(&self, owner_id: &str, id: &str) -> Result<Option<ProactiveCandidate>>;
    async fn decide(
        &self,
        owner_id: &str,
        id: &str,
        decision: ProactiveCandidateDecision,
        reason: Option<&str>,
        snoozed_until: Option<&str>,
    ) -> Result<Option<ProactiveCandidate>>;
    /// Reserve one stable draft-goal id for an accepted candidate. Repeated calls
    /// return the same id so a caller can safely retry writing the goal record.
    async fn reserve_goal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> Result<Option<(ProactiveCandidate, String, bool)>>;
    async fn events(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidateEvent>>;
    /// Persist a source signal for asynchronous processing. A stable source event
    /// identity makes repeated delivery return the same inbox record.
    async fn enqueue_signal(
        &self,
        input: &ProactiveCandidateInput,
    ) -> Result<ProactiveSignalReceipt>;
    async fn list_signals(
        &self,
        owner_id: &str,
        status: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveSignalReceipt>>;
    async fn get_signal(&self, owner_id: &str, id: &str) -> Result<Option<ProactiveSignalReceipt>>;
    /// Requeue a dead-lettered signal for bounded processing. Other states are not retryable.
    async fn retry_signal(
        &self,
        owner_id: &str,
        id: &str,
    ) -> Result<Option<ProactiveSignalReceipt>>;
    async fn signal_events(
        &self,
        owner_id: &str,
        id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveSignalEvent>>;
    /// Reconcile expiry and due snoozes across owners in the durable agenda.
    async fn reconcile_candidates(&self) -> Result<ProactiveReconciliationReport>;
    /// Read owner notification policy, supplying safe defaults when no preference
    /// record exists yet. Preferences are persisted only in the primary SurrealDB.
    async fn notification_preferences(
        &self,
        owner_id: &str,
    ) -> Result<ProactiveNotificationPreferences>;
    /// Validate and persist owner notification policy.
    async fn set_notification_preferences(
        &self,
        preferences: &ProactiveNotificationPreferences,
    ) -> Result<ProactiveNotificationPreferences>;
    /// Atomically schedule eligible candidates into the durable notification outbox.
    async fn enqueue_candidate_notifications(&self, limit: usize) -> Result<usize>;
    async fn list_notification_receipts(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveNotificationReceipt>>;
    /// Claim one due outbox receipt for delivery. Delivery remains a separate,
    /// explicitly configured transport; a missing transport is never success.
    async fn claim_notification(
        &self,
        owner_id: &str,
    ) -> Result<Option<ProactiveNotificationReceipt>>;
    async fn complete_notification(
        &self,
        owner_id: &str,
        id: &str,
        delivered: bool,
        error: Option<&str>,
    ) -> Result<Option<ProactiveNotificationReceipt>>;
    /// Bind explicit owner approval to the exact persisted plan digest.
    async fn approve_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval>;
    async fn current_plan_digest(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
    ) -> Result<String>;
    /// Activate a draft plan only if the current plan digest still matches approval.
    async fn activate_approved_plan(
        &self,
        owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval>;
    /// Read the sequenced owner-scoped goal audit journal.
    async fn goal_events(
        &self,
        _owner_id: &str,
        _goal_id: &str,
        _limit: usize,
    ) -> Result<Vec<ProactiveGoalEvent>> {
        Ok(Vec::new())
    }
    async fn metrics(&self, _owner_id: &str) -> Result<ProactiveMetrics> {
        Ok(ProactiveMetrics::default())
    }
    /// Append an owner judgment or independently verified execution outcome.
    async fn record_outcome(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _input: &ProactiveOutcomeInput,
    ) -> Result<Option<ProactiveOutcome>> {
        Ok(None)
    }
    async fn outcomes(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _limit: usize,
    ) -> Result<Vec<ProactiveOutcome>> {
        Ok(Vec::new())
    }
    /// Lease and process a bounded batch, recovering expired leases on every pass.
    async fn process_pending_signals(&self, limit: usize) -> Result<usize>;
}

pub fn validate_candidate_input(input: &ProactiveCandidateInput) -> Result<()> {
    fn text(name: &str, value: &str, max: usize) -> Result<()> {
        if value.trim().is_empty() || value.len() > max {
            return Err(PhoenixError::Invalid(format!(
                "proactive candidate {name} must contain 1 to {max} bytes"
            )));
        }
        Ok(())
    }
    text("owner_id", &input.owner_id, 256)?;
    text("dedup_key", &input.dedup_key, 512)?;
    text("source", &input.source, 128)?;
    text("title", &input.title, 240)?;
    text("summary", &input.summary, MAX_TEXT_BYTES)?;
    for (name, value) in [
        ("confidence", input.confidence),
        ("urgency", input.urgency),
        ("impact", input.impact),
        ("risk", input.risk),
    ] {
        if !value.is_finite() || !(0.0..=1.0).contains(&value) {
            return Err(PhoenixError::Invalid(format!(
                "proactive candidate {name} must be between 0 and 1"
            )));
        }
    }
    let evidence = input.evidence.as_array().ok_or_else(|| {
        PhoenixError::Invalid("proactive candidate evidence must be a JSON array".into())
    })?;
    if evidence.is_empty() || evidence.len() > MAX_EVIDENCE_ITEMS {
        return Err(PhoenixError::Invalid(format!(
            "proactive candidate evidence must contain 1 to {MAX_EVIDENCE_ITEMS} items"
        )));
    }
    if serde_json::to_vec(&input.evidence)
        .map_err(|error| PhoenixError::Invalid(error.to_string()))?
        .len()
        > MAX_TEXT_BYTES * 2
    {
        return Err(PhoenixError::Invalid(
            "proactive candidate evidence exceeds the size limit".into(),
        ));
    }
    if let Some(value) = input.source_event_id.as_deref() {
        text("source_event_id", value, 512)?;
    }
    if let Some(value) = input.goal_id.as_deref() {
        text("goal_id", value, 256)?;
    }
    if let Some(value) = input.expires_at.as_deref() {
        let expires_at = DateTime::parse_from_rfc3339(value).map_err(|_| {
            PhoenixError::Invalid("proactive candidate expires_at must be RFC3339".into())
        })?;
        if expires_at <= chrono::Utc::now() {
            return Err(PhoenixError::Invalid(
                "proactive candidate expires_at must be in the future".into(),
            ));
        }
    }
    Ok(())
}

pub fn proactive_priority(confidence: f64, urgency: f64, impact: f64, risk: f64) -> (f64, String) {
    let score = 100.0 * (0.30 * urgency + 0.25 * impact + 0.25 * confidence + 0.20 * (1.0 - risk));
    let rationale = format!(
        "Priority {:.1}/100 = urgency {:.2} × 30%, impact {:.2} × 25%, confidence {:.2} × 25%, and lower risk (1 − {:.2}) × 20%; score version 1. This ranks review work only and grants no execution authority.",
        score, urgency, impact, confidence, risk
    );
    (score, rationale)
}
