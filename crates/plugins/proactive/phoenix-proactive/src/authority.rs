//! Durable authority for proactive suggestions.
//!
//! The in-memory inbox is only a cache. When an owner-scoped
//! [`ProactiveCandidateRepository`] is attached, deduplication, approvals,
//! snoozes and outcomes are recorded there, so a restart or a second signal
//! path (live tick versus periodic sweep) cannot create a second suggestion
//! for the same signal.
//!
//! Routes that cannot enforce those controls must report a typed degraded
//! state instead of acting; [`ProactiveReadiness`] is that report.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use phoenix_storage_surrealdb::{
    ProactiveCandidate, ProactiveCandidateDecision, ProactiveCandidateInput,
    ProactiveCandidateRepository, ProactiveOutcomeInput,
};

use crate::evidence::EvidenceItem;
use crate::inbox::{SuggestionCard, SuggestionStatus};
use crate::mandate::AutonomyLevel;

/// Marker stored in a candidate's evidence so a card read back from the
/// repository keeps the exact API/UI shape it had when it was written.
pub const CARD_SNAPSHOT_KIND: &str = "proactive_card_snapshot";

const MAX_TITLE_BYTES: usize = 240;
const MAX_SUMMARY_BYTES: usize = 4_000;
const MAX_DEDUP_KEY_BYTES: usize = 512;
const MAX_SOURCE_BYTES: usize = 128;

/// The owner and workspace a proactive action belongs to. Every durable
/// operation carries both; neither is inferred from process globals at the
/// point of use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProactiveScope {
    owner_id: String,
    workspace_id: String,
}

impl ProactiveScope {
    pub fn new(owner_id: impl Into<String>, workspace_id: impl Into<String>) -> Self {
        ProactiveScope {
            owner_id: owner_id.into().trim().to_string(),
            workspace_id: workspace_id.into().trim().to_string(),
        }
    }

    pub fn owner_id(&self) -> &str {
        &self.owner_id
    }

    pub fn workspace_id(&self) -> &str {
        &self.workspace_id
    }

    /// A scope is usable only when both halves are explicit. An empty owner
    /// would address the legacy bucket, an over-long owner cannot be stored by
    /// the repository, and an empty workspace would make the durable decision
    /// record unattributable.
    pub fn is_usable(&self) -> bool {
        !self.owner_id.is_empty() && self.owner_id.len() <= 256 && !self.workspace_id.is_empty()
    }
}

/// One reason a proactive route cannot enforce a required control.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessReason {
    pub code: String,
    pub detail: String,
}

impl ReadinessReason {
    pub fn new(code: &str, detail: &str) -> Self {
        ReadinessReason {
            code: code.to_string(),
            detail: detail.to_string(),
        }
    }
}

/// Snapshot of which proactive controls are actually enforceable right now.
///
/// Reads stay available from the cache when a control is missing; mutations
/// (creating, approving, snoozing or dismissing a suggestion) do not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProactiveReadiness {
    repository_backed: bool,
    owner_scope: Option<String>,
    workspace_scope: Option<String>,
    reasons: Vec<ReadinessReason>,
}

impl ProactiveReadiness {
    pub fn evaluate(
        repository: Option<&Arc<dyn ProactiveCandidateRepository>>,
        owner_scope: Option<&str>,
        workspace_scope: Option<&str>,
    ) -> Self {
        let owner_scope = owner_scope
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let workspace_scope = workspace_scope
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let repository_backed = repository.is_some();
        let mut reasons = Vec::new();
        if !repository_backed {
            reasons.push(ReadinessReason::new(
                "deduplication_unavailable",
                "no owner-scoped proactive repository is attached; duplicate suppression would rely on process memory",
            ));
            reasons.push(ReadinessReason::new(
                "approval_unavailable",
                "no durable approval record can be written for a proactive decision",
            ));
            reasons.push(ReadinessReason::new(
                "quiet_hours_unavailable",
                "notification preferences and quiet hours are stored by the proactive repository",
            ));
            reasons.push(ReadinessReason::new(
                "outcome_recording_unavailable",
                "accept/dismiss/snooze outcomes cannot be recorded durably",
            ));
        }
        if owner_scope.is_none() {
            reasons.push(ReadinessReason::new(
                "owner_scope_unresolved",
                "no owner is configured for proactive actions",
            ));
        }
        if workspace_scope.is_none() {
            reasons.push(ReadinessReason::new(
                "workspace_scope_unresolved",
                "no workspace is configured for proactive actions",
            ));
        }
        ProactiveReadiness {
            repository_backed,
            owner_scope,
            workspace_scope,
            reasons,
        }
    }

    /// `ready`, `degraded` (durable store present but a control is missing),
    /// or `unavailable` (no durable authority at all).
    pub fn state(&self) -> &'static str {
        if self.reasons.is_empty() {
            "ready"
        } else if self.repository_backed {
            "degraded"
        } else {
            "unavailable"
        }
    }

    pub fn mutation_allowed(&self) -> bool {
        self.reasons.is_empty()
    }

    pub fn reasons(&self) -> &[ReadinessReason] {
        &self.reasons
    }

    pub fn owner_scope(&self) -> Option<&str> {
        self.owner_scope.as_deref()
    }

    pub fn workspace_scope(&self) -> Option<&str> {
        self.workspace_scope.as_deref()
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "state": self.state(),
            "repository_backed": self.repository_backed,
            "owner_scope": self.owner_scope,
            "workspace_scope": self.workspace_scope,
            "reasons": self.reasons,
        })
    }
}

/// The card fields that are not first-class candidate columns, kept inside the
/// evidence payload so a read reconstructs the same card shape.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CardSnapshot {
    #[serde(default)]
    autonomy_level: Option<AutonomyLevel>,
    #[serde(default)]
    recommended_action: String,
    #[serde(default)]
    signal_kind: Option<String>,
    #[serde(default)]
    shadow: bool,
    #[serde(default)]
    policy_version: u64,
    #[serde(default)]
    workspace_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
}

fn truncate_utf8(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut end = max_bytes;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn non_empty(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn clamp_unit(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

/// Convert an in-memory card into the durable candidate input. The card's
/// signal signature is the dedup key, so the same signal arriving from the
/// live tick, the sweep, or after a restart addresses the same candidate.
pub fn card_to_input(
    scope: &ProactiveScope,
    card: &SuggestionCard,
) -> Result<ProactiveCandidateInput, String> {
    if !scope.is_usable() {
        return Err("proactive owner/workspace scope is not resolved".to_string());
    }
    let dedup_key = non_empty(&card.source_event_id, &card.id);
    let source = card
        .signal_kind
        .as_deref()
        .map(|kind| format!("proactive.{kind}"))
        .unwrap_or_else(|| "proactive.engine".to_string());
    if source.len() > MAX_SOURCE_BYTES {
        return Err(format!("proactive source exceeds {MAX_SOURCE_BYTES} bytes"));
    }
    let title = truncate_utf8(
        &non_empty(&card.title, "Proactive suggestion"),
        MAX_TITLE_BYTES,
    );
    let summary = truncate_utf8(&non_empty(&card.description, &title), MAX_SUMMARY_BYTES);
    let dedup_key = truncate_utf8(&dedup_key, MAX_DEDUP_KEY_BYTES);
    let snapshot = CardSnapshot {
        autonomy_level: Some(card.autonomy_level),
        recommended_action: card.recommended_action.clone(),
        signal_kind: card.signal_kind.clone(),
        shadow: card.shadow,
        policy_version: card.policy_version,
        workspace_id: Some(scope.workspace_id().to_string()),
        project_id: card.project_id.clone(),
    };
    let mut evidence = vec![serde_json::json!({
        "kind": CARD_SNAPSHOT_KIND,
        "card": snapshot,
        "card_id": card.id,
    })];
    for item in &card.evidence {
        match serde_json::to_value(item) {
            Ok(value) => evidence.push(value),
            Err(error) => {
                return Err(format!(
                    "proactive evidence item cannot be serialized: {error}"
                ))
            }
        }
    }
    let expires_at = match card.expires_at {
        Some(expires) if expires > Utc::now() => Some(expires.to_rfc3339()),
        Some(_) => {
            return Err("proactive card expired before it could be persisted".to_string());
        }
        None => None,
    };
    Ok(ProactiveCandidateInput {
        owner_id: scope.owner_id().to_string(),
        project_id: card.project_id.clone(),
        dedup_key,
        source,
        source_event_id: Some(non_empty(&card.source_event_id, &card.id)),
        title,
        summary,
        evidence: Value::Array(evidence),
        confidence: clamp_unit(card.confidence),
        urgency: clamp_unit(card.priority / 100.0),
        impact: clamp_unit(card.confidence.max(0.1)),
        risk: 0.2,
        goal_id: None,
        expires_at,
    })
}

fn card_status(status: &str) -> SuggestionStatus {
    match status {
        "accepted" => SuggestionStatus::Approved,
        "dismissed" => SuggestionStatus::Rejected,
        "snoozed" => SuggestionStatus::Snoozed,
        "completed" => SuggestionStatus::Executed,
        "expired" => SuggestionStatus::Ignored,
        _ => SuggestionStatus::Pending,
    }
}

/// Rebuild the card the UI expects from a durable candidate.
pub fn card_from_candidate(candidate: ProactiveCandidate) -> SuggestionCard {
    let mut snapshot = CardSnapshot::default();
    let mut evidence = Vec::new();
    if let Some(items) = candidate.evidence.as_array() {
        for item in items {
            if item.get("kind").and_then(Value::as_str) == Some(CARD_SNAPSHOT_KIND) {
                if let Some(card) = item.get("card") {
                    snapshot = serde_json::from_value(card.clone()).unwrap_or_default();
                }
                continue;
            }
            if let Ok(parsed) = serde_json::from_value::<EvidenceItem>(item.clone()) {
                evidence.push(parsed);
            }
        }
    }
    let created_at = parse_time(&candidate.created_at).unwrap_or_else(Utc::now);
    let expires_at = parse_time(&candidate.expires_at);
    let snoozed_until = candidate.snoozed_until.as_deref().and_then(parse_time);
    SuggestionCard {
        id: candidate.id,
        title: candidate.title,
        description: candidate.summary,
        source_event_id: candidate
            .source_event_id
            .unwrap_or_else(|| candidate.dedup_key.clone()),
        project_id: candidate.project_id.or(snapshot.project_id),
        recommended_action: non_empty(&snapshot.recommended_action, "Review this card"),
        autonomy_level: snapshot.autonomy_level.unwrap_or(AutonomyLevel::L1Inform),
        confidence: clamp_unit(candidate.confidence),
        status: card_status(&candidate.status),
        created_at,
        snoozed_until,
        priority: candidate.priority,
        score_version: candidate.score_version,
        rationale: candidate.rationale,
        evidence,
        expires_at,
        signal_kind: snapshot.signal_kind,
        shadow: snapshot.shadow,
        policy_version: snapshot.policy_version,
    }
}

/// Map an operator decision on a card to the repository's state machine.
/// `Pending` is not a decision and returns `None`.
pub fn decision_for_status(status: SuggestionStatus) -> Option<ProactiveCandidateDecision> {
    match status {
        SuggestionStatus::Approved => Some(ProactiveCandidateDecision::Accept),
        SuggestionStatus::Rejected | SuggestionStatus::Ignored => {
            Some(ProactiveCandidateDecision::Dismiss)
        }
        SuggestionStatus::Snoozed => Some(ProactiveCandidateDecision::Snooze),
        SuggestionStatus::Executed => Some(ProactiveCandidateDecision::Complete),
        SuggestionStatus::Pending => None,
    }
}

/// The candidate status a decision transitions to. Used to make repeated
/// decisions idempotent instead of failing the repository state machine.
pub fn target_status(decision: ProactiveCandidateDecision) -> &'static str {
    match decision {
        ProactiveCandidateDecision::Accept => "accepted",
        ProactiveCandidateDecision::Dismiss => "dismissed",
        ProactiveCandidateDecision::Snooze => "snoozed",
        ProactiveCandidateDecision::Unsnooze => "proposed",
        ProactiveCandidateDecision::Complete => "completed",
    }
}

/// The durable outcome recorded alongside a decision, so the learning loop
/// reads repository state rather than a process-local mutation. The workspace
/// is part of the record so a decision is attributable to its scope.
pub fn outcome_for_decision(
    decision: ProactiveCandidateDecision,
    reason: Option<&str>,
    workspace_id: Option<&str>,
) -> Option<ProactiveOutcomeInput> {
    let (kind, rating) = match decision {
        ProactiveCandidateDecision::Accept => ("accepted", Some(1)),
        ProactiveCandidateDecision::Dismiss => ("dismissed", Some(-1)),
        ProactiveCandidateDecision::Snooze => ("snoozed", None),
        ProactiveCandidateDecision::Unsnooze => ("unsnoozed", None),
        ProactiveCandidateDecision::Complete => ("completed", Some(1)),
    };
    Some(ProactiveOutcomeInput {
        kind: kind.to_string(),
        rating,
        detail: serde_json::json!({ "reason": reason, "workspace_id": workspace_id }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(signature: &str) -> SuggestionCard {
        SuggestionCard {
            id: "sugg_memory_1".to_string(),
            title: "A failed run".to_string(),
            description: "The nightly run failed.".to_string(),
            source_event_id: signature.to_string(),
            project_id: None,
            recommended_action: "Retry the run".to_string(),
            autonomy_level: AutonomyLevel::L2Recommend,
            confidence: 0.6,
            status: SuggestionStatus::Pending,
            created_at: Utc::now(),
            snoozed_until: None,
            priority: 42.0,
            score_version: 1,
            rationale: "because".to_string(),
            evidence: vec![EvidenceItem::new(
                "signal",
                signature,
                "one failed run",
                0.5,
            )],
            expires_at: Some(Utc::now() + chrono::Duration::hours(1)),
            signal_kind: Some("run_failed".to_string()),
            shadow: false,
            policy_version: 3,
        }
    }

    fn candidate_from_input(
        input: ProactiveCandidateInput,
        original: &SuggestionCard,
    ) -> ProactiveCandidate {
        ProactiveCandidate {
            id: "pcand_1".to_string(),
            owner_id: input.owner_id,
            project_id: input.project_id,
            dedup_key: input.dedup_key,
            source: input.source,
            source_event_id: input.source_event_id,
            title: input.title,
            summary: input.summary,
            evidence: input.evidence,
            confidence: input.confidence,
            urgency: input.urgency,
            impact: input.impact,
            risk: input.risk,
            priority: 42.0,
            rationale: original.rationale.clone(),
            status: "proposed".to_string(),
            goal_id: None,
            promoted_goal_id: None,
            dispatched_card_id: None,
            decision_reason: None,
            snoozed_until: None,
            expires_at: original
                .expires_at
                .map(|at| at.to_rfc3339())
                .unwrap_or_default(),
            created_at: original.created_at.to_rfc3339(),
            updated_at: original.created_at.to_rfc3339(),
            last_seen_at: original.created_at.to_rfc3339(),
            score_version: 1,
        }
    }

    #[test]
    fn a_card_round_trips_through_the_candidate_shape() {
        let scope = ProactiveScope::new("owner-a", "workspace-a");
        let original = card("run-failed:1");
        let input = card_to_input(&scope, &original).expect("card converts");
        assert_eq!(input.owner_id, "owner-a");
        assert_eq!(input.dedup_key, "run-failed:1");
        assert_eq!(input.source_event_id.as_deref(), Some("run-failed:1"));
        let candidate = candidate_from_input(input, &original);
        let restored = card_from_candidate(candidate);
        assert_eq!(restored.id, "pcand_1");
        assert_eq!(restored.title, original.title);
        assert_eq!(restored.description, original.description);
        assert_eq!(restored.autonomy_level, original.autonomy_level);
        assert_eq!(restored.signal_kind, original.signal_kind);
        assert_eq!(restored.recommended_action, original.recommended_action);
        assert_eq!(restored.evidence.len(), 1);
        assert_eq!(restored.status, SuggestionStatus::Pending);
    }

    #[test]
    fn card_project_id_survives_the_durable_round_trip() {
        let scope = ProactiveScope::new("owner-a", "workspace-a");
        let mut original = card("run-failed:1");
        original.project_id = Some("proj-a".to_string());
        let input = card_to_input(&scope, &original).expect("card converts");
        assert_eq!(input.project_id.as_deref(), Some("proj-a"));
        let restored = card_from_candidate(candidate_from_input(input, &original));
        assert_eq!(restored.project_id.as_deref(), Some("proj-a"));
    }

    #[test]
    fn an_unresolved_scope_cannot_produce_a_candidate() {
        let scope = ProactiveScope::new("  ", "workspace-a");
        assert!(!scope.is_usable());
        assert!(card_to_input(&scope, &card("sig")).is_err());
    }

    #[test]
    fn readiness_without_a_repository_reports_every_missing_control() {
        let readiness = ProactiveReadiness::evaluate(None, Some("owner-a"), Some("workspace-a"));
        assert_eq!(readiness.state(), "unavailable");
        assert!(!readiness.mutation_allowed());
        let codes: Vec<&str> = readiness
            .reasons()
            .iter()
            .map(|reason| reason.code.as_str())
            .collect();
        for expected in [
            "deduplication_unavailable",
            "approval_unavailable",
            "quiet_hours_unavailable",
            "outcome_recording_unavailable",
        ] {
            assert!(codes.contains(&expected), "missing {expected}");
        }
    }

    #[test]
    fn readiness_with_a_repository_but_no_owner_is_degraded() {
        let repository: Arc<dyn ProactiveCandidateRepository> =
            Arc::new(crate::test_support::FakeCandidateRepository::new());
        let readiness = ProactiveReadiness::evaluate(Some(&repository), None, Some("workspace-a"));
        assert_eq!(readiness.state(), "degraded");
        assert!(!readiness.mutation_allowed());
        let codes: Vec<&str> = readiness
            .reasons()
            .iter()
            .map(|reason| reason.code.as_str())
            .collect();
        assert!(codes.contains(&"owner_scope_unresolved"));
        assert!(!codes.contains(&"deduplication_unavailable"));
    }

    #[test]
    fn readiness_with_repository_and_scope_is_ready() {
        let repository: Arc<dyn ProactiveCandidateRepository> =
            Arc::new(crate::test_support::FakeCandidateRepository::new());
        let readiness =
            ProactiveReadiness::evaluate(Some(&repository), Some("owner-a"), Some("workspace-a"));
        assert_eq!(readiness.state(), "ready");
        assert!(readiness.mutation_allowed());
        assert!(readiness.reasons().is_empty());
    }

    #[test]
    fn readiness_without_owner_or_workspace_is_degraded_not_ready() {
        let readiness = ProactiveReadiness::evaluate(None, None, Some("  "));
        assert_eq!(readiness.state(), "unavailable");
        let codes: Vec<&str> = readiness
            .reasons()
            .iter()
            .map(|reason| reason.code.as_str())
            .collect();
        assert!(codes.contains(&"owner_scope_unresolved"));
        assert!(codes.contains(&"workspace_scope_unresolved"));
    }
}
