//! In-memory stand-in for the owner-scoped proactive repository.
//!
//! It mirrors the one behavior the containment slice depends on: a candidate
//! is keyed by `(owner, dedup_key)` and a signal receipt is keyed by
//! `(owner, source, source_event_id)`, so replaying the same signal - live,
//! from the sweep, or after a restart - addresses the same suggestion.
//! Owner filtering and the decision state machine match the Surreal
//! implementation closely enough for unit tests; the real store is exercised
//! by the isolated-database test target.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{Duration, Utc};
use phoenix_core::{PhoenixError, Result};
use phoenix_storage_surrealdb::{
    ProactiveCandidate, ProactiveCandidateDecision, ProactiveCandidateEvent,
    ProactiveCandidateInput, ProactiveCandidateRepository, ProactiveCandidateUpsert,
    ProactiveGoalEvent, ProactiveMetrics, ProactiveNotificationPreferences,
    ProactiveNotificationReceipt, ProactiveOutcome, ProactiveOutcomeInput, ProactivePlanApproval,
    ProactiveReconciliationReport, ProactiveSignalEvent, ProactiveSignalReceipt,
};

#[derive(Default)]
struct FakeState {
    candidates: HashMap<String, ProactiveCandidate>,
    /// `owner|source|source_event_id` -> `(candidate id, suppressed)`.
    receipts: HashMap<String, (Option<String>, bool)>,
    events: Vec<ProactiveCandidateEvent>,
    outcomes: Vec<ProactiveOutcome>,
    queued_signals: Vec<ProactiveCandidateInput>,
    preferences: HashMap<String, ProactiveNotificationPreferences>,
    sequence: u64,
}

pub struct FakeCandidateRepository {
    state: Mutex<FakeState>,
}

impl FakeCandidateRepository {
    pub fn new() -> Self {
        FakeCandidateRepository {
            state: Mutex::new(FakeState::default()),
        }
    }

    fn candidate_id(owner: &str, dedup_key: &str) -> String {
        format!("pcand_{owner}_{dedup_key}")
    }

    fn stored_input_identity(input: &ProactiveCandidateInput) -> String {
        format!(
            "{}|{}|{}",
            input.owner_id,
            input.source,
            input.source_event_id.clone().unwrap_or_default()
        )
    }

    fn upsert_locked(
        state: &mut FakeState,
        input: &ProactiveCandidateInput,
        sequence: &mut u64,
    ) -> ProactiveCandidateUpsert {
        let identity = Self::stored_input_identity(input);
        if let Some((candidate_id, suppressed)) = state.receipts.get(&identity).cloned() {
            let candidate = candidate_id.and_then(|id| state.candidates.get(&id).cloned());
            return ProactiveCandidateUpsert {
                candidate,
                deduplicated: true,
                suppressed,
            };
        }
        let id = Self::candidate_id(&input.owner_id, &input.dedup_key);
        let now = Utc::now().to_rfc3339();
        let expires_at = input
            .expires_at
            .clone()
            .unwrap_or_else(|| (Utc::now() + Duration::hours(72)).to_rfc3339());
        let (candidate, deduplicated) = match state.candidates.get(&id).cloned() {
            Some(mut candidate) => {
                let dismissed_recently = candidate.status == "dismissed"
                    && chrono::DateTime::parse_from_rfc3339(&candidate.updated_at)
                        .map(|updated| {
                            updated.with_timezone(&Utc) + Duration::hours(24) > Utc::now()
                        })
                        .unwrap_or(false);
                if dismissed_recently {
                    state.receipts.insert(identity, (None, true));
                    return ProactiveCandidateUpsert {
                        candidate: None,
                        deduplicated: false,
                        suppressed: true,
                    };
                }
                if matches!(
                    candidate.status.as_str(),
                    "dismissed" | "completed" | "expired"
                ) {
                    candidate.status = "proposed".to_string();
                    candidate.snoozed_until = None;
                }
                candidate.title = input.title.clone();
                candidate.summary = input.summary.clone();
                candidate.evidence = input.evidence.clone();
                candidate.updated_at = now.clone();
                candidate.last_seen_at = now;
                state.candidates.insert(id.clone(), candidate.clone());
                (candidate, true)
            }
            None => {
                *sequence += 1;
                let candidate = ProactiveCandidate {
                    id: id.clone(),
                    owner_id: input.owner_id.clone(),
                    project_id: input.project_id.clone(),
                    dedup_key: input.dedup_key.clone(),
                    source: input.source.clone(),
                    source_event_id: input.source_event_id.clone(),
                    title: input.title.clone(),
                    summary: input.summary.clone(),
                    evidence: input.evidence.clone(),
                    confidence: input.confidence,
                    urgency: input.urgency,
                    impact: input.impact,
                    risk: input.risk,
                    priority: 100.0
                        * (0.30 * input.urgency
                            + 0.25 * input.impact
                            + 0.25 * input.confidence
                            + 0.20 * (1.0 - input.risk)),
                    rationale: "deterministic test score".to_string(),
                    status: "proposed".to_string(),
                    goal_id: None,
                    promoted_goal_id: None,
                    dispatched_card_id: None,
                    decision_reason: None,
                    snoozed_until: None,
                    expires_at,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                    last_seen_at: now,
                    score_version: 1,
                };
                state.candidates.insert(id, candidate.clone());
                (candidate, false)
            }
        };
        *sequence += 1;
        let event = ProactiveCandidateEvent {
            id: format!("pce_{}", *sequence),
            candidate_id: candidate.id.clone(),
            event_type: if deduplicated { "refreshed" } else { "created" }.to_string(),
            from_status: None,
            to_status: Some(candidate.status.clone()),
            details: serde_json::json!({}),
            created_at: Utc::now().to_rfc3339(),
        };
        state.events.push(event);
        state
            .receipts
            .insert(identity, (Some(candidate.id.clone()), false));
        ProactiveCandidateUpsert {
            candidate: Some(candidate),
            deduplicated,
            suppressed: false,
        }
    }
}

impl Default for FakeCandidateRepository {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ProactiveCandidateRepository for FakeCandidateRepository {
    async fn upsert(&self, input: &ProactiveCandidateInput) -> Result<ProactiveCandidateUpsert> {
        if input.owner_id.trim().is_empty() {
            return Err(PhoenixError::Invalid("owner is required".into()));
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let mut sequence = state.sequence;
        let result = Self::upsert_locked(&mut state, input, &mut sequence);
        state.sequence = sequence;
        Ok(result)
    }

    async fn list(
        &self,
        owner_id: &str,
        status: Option<&str>,
        project_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidate>> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let mut rows: Vec<ProactiveCandidate> = state
            .candidates
            .values()
            .filter(|candidate| candidate.owner_id == owner_id)
            .filter(|candidate| status.is_none_or(|status| candidate.status == status))
            .filter(|candidate| {
                project_id.is_none_or(|project| candidate.project_id.as_deref() == Some(project))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            b.priority
                .partial_cmp(&a.priority)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn get(&self, owner_id: &str, id: &str) -> Result<Option<ProactiveCandidate>> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        Ok(state
            .candidates
            .get(id)
            .filter(|candidate| candidate.owner_id == owner_id)
            .cloned())
    }

    async fn list_undispatched(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidate>> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let mut rows: Vec<ProactiveCandidate> = state
            .candidates
            .values()
            .filter(|candidate| {
                candidate.owner_id == owner_id
                    && candidate.status == "accepted"
                    && candidate.dispatched_card_id.is_none()
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            b.priority
                .partial_cmp(&a.priority)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn decide(
        &self,
        owner_id: &str,
        id: &str,
        decision: ProactiveCandidateDecision,
        reason: Option<&str>,
        snoozed_until: Option<&str>,
    ) -> Result<Option<ProactiveCandidate>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let Some(mut current) = state
            .candidates
            .get(id)
            .filter(|candidate| candidate.owner_id == owner_id)
            .cloned()
        else {
            return Ok(None);
        };
        let previous = current.status.clone();
        let (event_type, next) = match decision {
            ProactiveCandidateDecision::Accept if current.status == "proposed" => {
                ("accepted", "accepted")
            }
            ProactiveCandidateDecision::Dismiss
                if matches!(current.status.as_str(), "proposed" | "accepted" | "snoozed") =>
            {
                ("dismissed", "dismissed")
            }
            ProactiveCandidateDecision::Snooze
                if matches!(current.status.as_str(), "proposed" | "accepted") =>
            {
                ("snoozed", "snoozed")
            }
            ProactiveCandidateDecision::Unsnooze if current.status == "snoozed" => {
                ("unsnoozed", "proposed")
            }
            ProactiveCandidateDecision::Complete if current.status == "accepted" => {
                ("completed", "completed")
            }
            _ => {
                return Err(PhoenixError::Invalid(format!(
                    "cannot apply {decision:?} to a {} candidate",
                    current.status
                )))
            }
        };
        current.status = next.to_string();
        current.decision_reason = reason.map(str::to_string);
        current.snoozed_until = if decision == ProactiveCandidateDecision::Snooze {
            snoozed_until.map(str::to_string)
        } else {
            None
        };
        current.updated_at = Utc::now().to_rfc3339();
        state.candidates.insert(id.to_string(), current.clone());
        state.sequence += 1;
        let event_sequence = state.sequence;
        state.events.push(ProactiveCandidateEvent {
            id: format!("pce_{event_sequence}"),
            candidate_id: id.to_string(),
            event_type: event_type.to_string(),
            from_status: Some(previous),
            to_status: Some(next.to_string()),
            details: serde_json::json!({ "reason": reason }),
            created_at: Utc::now().to_rfc3339(),
        });
        Ok(Some(current))
    }

    async fn expire_candidate(
        &self,
        owner_id: &str,
        dedup_key: &str,
        reason: &str,
    ) -> Result<bool> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let Some(mut current) = state
            .candidates
            .values()
            .find(|candidate| {
                candidate.owner_id == owner_id
                    && candidate.dedup_key == dedup_key
                    && matches!(candidate.status.as_str(), "proposed" | "snoozed")
            })
            .cloned()
        else {
            return Ok(false);
        };
        let previous = current.status.clone();
        current.status = "expired".to_string();
        current.decision_reason = Some(reason.to_string());
        current.updated_at = Utc::now().to_rfc3339();
        state.candidates.insert(current.id.clone(), current.clone());
        state.sequence += 1;
        let event_sequence = state.sequence;
        state.events.push(ProactiveCandidateEvent {
            id: format!("pce_{event_sequence}"),
            candidate_id: current.id.clone(),
            event_type: "expired".to_string(),
            from_status: Some(previous.clone()),
            to_status: Some("expired".to_string()),
            details: serde_json::json!({ "reason": reason, "previous_status": previous }),
            created_at: Utc::now().to_rfc3339(),
        });
        Ok(true)
    }

    async fn record_dispatch(
        &self,
        owner_id: &str,
        candidate_id: &str,
        board_card_id: &str,
    ) -> Result<Option<ProactiveCandidateEvent>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let Some(mut current) = state
            .candidates
            .get(candidate_id)
            .filter(|candidate| candidate.owner_id == owner_id)
            .cloned()
        else {
            return Ok(None);
        };
        if current.status != "accepted" || current.dispatched_card_id.is_some() {
            return Ok(None);
        }
        current.dispatched_card_id = Some(board_card_id.to_string());
        current.updated_at = Utc::now().to_rfc3339();
        state.candidates.insert(candidate_id.to_string(), current);
        state.sequence += 1;
        let event = ProactiveCandidateEvent {
            id: format!("pce_{}", state.sequence),
            candidate_id: candidate_id.to_string(),
            event_type: "dispatched".to_string(),
            from_status: Some("accepted".to_string()),
            to_status: Some("accepted".to_string()),
            details: serde_json::json!({ "board_card_id": board_card_id }),
            created_at: Utc::now().to_rfc3339(),
        };
        state.events.push(event.clone());
        Ok(Some(event))
    }

    async fn reserve_goal(
        &self,
        _owner_id: &str,
        _id: &str,
    ) -> Result<Option<(ProactiveCandidate, String, bool)>> {
        Ok(None)
    }

    async fn events(
        &self,
        owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveCandidateEvent>> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let owned: Vec<String> = state
            .candidates
            .values()
            .filter(|candidate| candidate.owner_id == owner_id)
            .map(|candidate| candidate.id.clone())
            .collect();
        Ok(state
            .events
            .iter()
            .filter(|event| {
                event.candidate_id == candidate_id && owned.contains(&event.candidate_id)
            })
            .take(limit)
            .cloned()
            .collect())
    }

    async fn enqueue_signal(
        &self,
        input: &ProactiveCandidateInput,
    ) -> Result<ProactiveSignalReceipt> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        if !state.queued_signals.iter().any(|queued| {
            queued.owner_id == input.owner_id
                && queued.source == input.source
                && queued.source_event_id == input.source_event_id
        }) {
            state.queued_signals.push(input.clone());
        }
        let now = Utc::now().to_rfc3339();
        Ok(ProactiveSignalReceipt {
            id: format!("psig_{}", input.dedup_key),
            source: input.source.clone(),
            source_event_id: input.source_event_id.clone().unwrap_or_default(),
            status: "queued".to_string(),
            attempts: 0,
            cycle_attempts: 0,
            retry_cycles: 0,
            available_at: now.clone(),
            last_error: None,
            created_at: now.clone(),
            updated_at: now,
            deduplicated: false,
        })
    }

    async fn list_signals(
        &self,
        _owner_id: &str,
        _status: Option<&str>,
        _limit: usize,
    ) -> Result<Vec<ProactiveSignalReceipt>> {
        Ok(Vec::new())
    }

    async fn get_signal(
        &self,
        _owner_id: &str,
        _id: &str,
    ) -> Result<Option<ProactiveSignalReceipt>> {
        Ok(None)
    }

    async fn retry_signal(
        &self,
        _owner_id: &str,
        _id: &str,
    ) -> Result<Option<ProactiveSignalReceipt>> {
        Ok(None)
    }

    async fn signal_events(
        &self,
        _owner_id: &str,
        _id: &str,
        _limit: usize,
    ) -> Result<Vec<ProactiveSignalEvent>> {
        Ok(Vec::new())
    }

    async fn reconcile_candidates(&self) -> Result<ProactiveReconciliationReport> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let now = Utc::now();
        let mut report = ProactiveReconciliationReport::default();
        for candidate in state.candidates.values_mut() {
            if candidate.status == "snoozed" {
                let due = candidate
                    .snoozed_until
                    .as_deref()
                    .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
                    .is_some_and(|until| until.with_timezone(&Utc) <= now);
                if due {
                    candidate.status = "proposed".to_string();
                    candidate.snoozed_until = None;
                    report.unsnoozed += 1;
                }
            }
        }
        Ok(report)
    }

    async fn notification_preferences(
        &self,
        owner_id: &str,
    ) -> Result<ProactiveNotificationPreferences> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        Ok(state.preferences.get(owner_id).cloned().unwrap_or_else(|| {
            ProactiveNotificationPreferences {
                owner_id: owner_id.to_string(),
                enabled: true,
                minimum_priority: 65.0,
                quiet_start: None,
                quiet_end: None,
                timezone: "UTC".to_string(),
                updated_at: Utc::now().to_rfc3339(),
            }
        }))
    }

    async fn set_notification_preferences(
        &self,
        preferences: &ProactiveNotificationPreferences,
    ) -> Result<ProactiveNotificationPreferences> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        state
            .preferences
            .insert(preferences.owner_id.clone(), preferences.clone());
        Ok(preferences.clone())
    }

    async fn enqueue_candidate_notifications(&self, _limit: usize) -> Result<usize> {
        Ok(0)
    }

    async fn list_notification_receipts(
        &self,
        _owner_id: &str,
        _limit: usize,
    ) -> Result<Vec<ProactiveNotificationReceipt>> {
        Ok(Vec::new())
    }

    async fn claim_notification(
        &self,
        _owner_id: &str,
    ) -> Result<Option<ProactiveNotificationReceipt>> {
        Ok(None)
    }

    async fn complete_notification(
        &self,
        _owner_id: &str,
        _id: &str,
        _delivered: bool,
        _error: Option<&str>,
    ) -> Result<Option<ProactiveNotificationReceipt>> {
        Ok(None)
    }

    async fn approve_plan(
        &self,
        _owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval> {
        Ok(ProactivePlanApproval {
            id: format!("approval_{candidate_id}"),
            candidate_id: candidate_id.to_string(),
            goal_id: goal_id.to_string(),
            plan_digest: plan_digest.to_string(),
            approved_at: Utc::now().to_rfc3339(),
        })
    }

    async fn current_plan_digest(
        &self,
        _owner_id: &str,
        _candidate_id: &str,
        _goal_id: &str,
    ) -> Result<String> {
        Ok("digest".to_string())
    }

    async fn activate_approved_plan(
        &self,
        _owner_id: &str,
        candidate_id: &str,
        goal_id: &str,
        plan_digest: &str,
    ) -> Result<ProactivePlanApproval> {
        self.approve_plan("", candidate_id, goal_id, plan_digest)
            .await
    }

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

    async fn record_outcome(
        &self,
        owner_id: &str,
        candidate_id: &str,
        input: &ProactiveOutcomeInput,
    ) -> Result<Option<ProactiveOutcome>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        let owned = state
            .candidates
            .get(candidate_id)
            .is_some_and(|candidate| candidate.owner_id == owner_id);
        if !owned {
            return Ok(None);
        }
        state.sequence += 1;
        let outcome = ProactiveOutcome {
            id: format!("pout_{}", state.sequence),
            candidate_id: candidate_id.to_string(),
            kind: input.kind.clone(),
            source: "proactive_inbox".to_string(),
            rating: input.rating,
            detail: input.detail.clone(),
            created_at: Utc::now().to_rfc3339(),
        };
        state.outcomes.push(outcome.clone());
        Ok(Some(outcome))
    }

    async fn outcomes(
        &self,
        _owner_id: &str,
        candidate_id: &str,
        limit: usize,
    ) -> Result<Vec<ProactiveOutcome>> {
        let state = self
            .state
            .lock()
            .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
        Ok(state
            .outcomes
            .iter()
            .filter(|outcome| outcome.candidate_id == candidate_id)
            .take(limit)
            .cloned()
            .collect())
    }

    async fn process_pending_signals(&self, limit: usize) -> Result<usize> {
        let queued: Vec<ProactiveCandidateInput> = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
            let take = state.queued_signals.len().min(limit);
            state.queued_signals.drain(0..take).collect()
        };
        for input in &queued {
            let mut state = self
                .state
                .lock()
                .map_err(|_| PhoenixError::Storage("fake repository lock poisoned".into()))?;
            let mut sequence = state.sequence;
            let _ = Self::upsert_locked(&mut state, input, &mut sequence);
            state.sequence = sequence;
        }
        Ok(queued.len())
    }
}
