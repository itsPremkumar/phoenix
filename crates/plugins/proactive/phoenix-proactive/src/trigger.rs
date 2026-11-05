//! The trigger registry: where proactive work is allowed to come from.
//!
//! The blueprint's trigger taxonomy (T01–T32) is a closed vocabulary of
//! families, exactly like [`crate::signal::SignalKind`] is a closed vocabulary
//! of things that happen. A host registers a trigger source against a family;
//! the registry answers two governance questions before any judgment runs:
//!
//! * is this family enabled at all?
//! * which proposal kinds may judgments derived from this family even carry?
//!   — the **structural capability binding**: an author declares the bound at
//!   registration time, and the engine enforces it at judgment time, so no
//!   event payload, however malicious, can widen what its card may propose.
//!
//! Sources themselves are pluggable through [`TriggerSource`]: a cron poller,
//! a filesystem watcher or a webhook receiver all normalize into signals and
//! let the rest of the engine stay unchanged.

use serde::{Deserialize, Serialize};

use phoenix_storage_surrealdb::records::proactive::ProposalKind;

/// The closed taxonomy of trigger families (blueprint T01–T32).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerFamily {
    /// T01 — a stored instant arrives.
    Deadline,
    /// T02 — cron / calendar / interval.
    Schedule,
    /// T03 — periodic lightweight reconciliation sweep.
    Heartbeat,
    /// T04 — file create / change / delete.
    Filesystem,
    /// T05 — commit, branch, tag, diff, merge.
    Git,
    /// T06 — pipeline / test / lint status.
    Ci,
    /// T07 — app start, stop, crash, upgrade.
    Lifecycle,
    /// T08 — CPU / RAM / disk / network thresholds.
    ResourceThreshold,
    /// T09 — deviation from a learned baseline.
    Anomaly,
    /// T10 — a task, goal or provider changes state.
    StateTransition,
    /// T11 — a tool, task or workflow completed.
    Completion,
    /// T12 — exception, timeout, provider failure.
    Failure,
    /// T13 — an authenticated external webhook.
    Webhook,
    /// T14 — an approved message source delivered something.
    Message,
    /// T15 — project state diverged (stale issues, dependency drift).
    ProjectState,
    /// T16 — observed state diverged from a goal's desired state.
    GoalDiscrepancy,
    /// T17 — a prediction says something will be needed.
    PredictedNeed,
    /// T18 — a required fact is missing.
    MissingKnowledge,
    /// T19 — a blocked task became runnable.
    DependencyReady,
    /// T20 — idle capacity exists for optional work.
    ResourceAvailable,
    /// T21 — a user habit or preference matches the moment.
    Habit,
    /// T22 — user activity changed (idle, resumed, opened a project).
    UserActivity,
    /// T23 — an allowlisted external knowledge source updated.
    KnowledgeUpdate,
    /// T24 — a permission, token or approval is about to expire.
    PolicyExpiry,
    /// T25 — a failed idempotent task reaches its retry time.
    RetryTimer,
    /// T26 — a human answered a waiting approval.
    HumanResponse,
    /// T27 — a specialist agent handed work over.
    AgentHandoff,
    /// T28 — a quality or cost metric drifted past its gate.
    EvaluationDrift,
    /// T29 — integrity, permission or sandbox alert.
    Security,
    /// T30 — data went stale, invalid or missing.
    DataFreshness,
    /// T31 — an external agent or service became available.
    ExternalAgent,
    /// T32 — the operator explicitly nudged the engine.
    ManualNudge,
}

impl TriggerFamily {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            TriggerFamily::Deadline => "deadline",
            TriggerFamily::Schedule => "schedule",
            TriggerFamily::Heartbeat => "heartbeat",
            TriggerFamily::Filesystem => "filesystem",
            TriggerFamily::Git => "git",
            TriggerFamily::Ci => "ci",
            TriggerFamily::Lifecycle => "lifecycle",
            TriggerFamily::ResourceThreshold => "resource_threshold",
            TriggerFamily::Anomaly => "anomaly",
            TriggerFamily::StateTransition => "state_transition",
            TriggerFamily::Completion => "completion",
            TriggerFamily::Failure => "failure",
            TriggerFamily::Webhook => "webhook",
            TriggerFamily::Message => "message",
            TriggerFamily::ProjectState => "project_state",
            TriggerFamily::GoalDiscrepancy => "goal_discrepancy",
            TriggerFamily::PredictedNeed => "predicted_need",
            TriggerFamily::MissingKnowledge => "missing_knowledge",
            TriggerFamily::DependencyReady => "dependency_ready",
            TriggerFamily::ResourceAvailable => "resource_available",
            TriggerFamily::Habit => "habit",
            TriggerFamily::UserActivity => "user_activity",
            TriggerFamily::KnowledgeUpdate => "knowledge_update",
            TriggerFamily::PolicyExpiry => "policy_expiry",
            TriggerFamily::RetryTimer => "retry_timer",
            TriggerFamily::HumanResponse => "human_response",
            TriggerFamily::AgentHandoff => "agent_handoff",
            TriggerFamily::EvaluationDrift => "evaluation_drift",
            TriggerFamily::Security => "security",
            TriggerFamily::DataFreshness => "data_freshness",
            TriggerFamily::ExternalAgent => "external_agent",
            TriggerFamily::ManualNudge => "manual_nudge",
        }
    }

    /// Parse the wire name, refusing everything else.
    pub fn parse(value: &str) -> Option<TriggerFamily> {
        const ALL: [TriggerFamily; 32] = [
            TriggerFamily::Deadline,
            TriggerFamily::Schedule,
            TriggerFamily::Heartbeat,
            TriggerFamily::Filesystem,
            TriggerFamily::Git,
            TriggerFamily::Ci,
            TriggerFamily::Lifecycle,
            TriggerFamily::ResourceThreshold,
            TriggerFamily::Anomaly,
            TriggerFamily::StateTransition,
            TriggerFamily::Completion,
            TriggerFamily::Failure,
            TriggerFamily::Webhook,
            TriggerFamily::Message,
            TriggerFamily::ProjectState,
            TriggerFamily::GoalDiscrepancy,
            TriggerFamily::PredictedNeed,
            TriggerFamily::MissingKnowledge,
            TriggerFamily::DependencyReady,
            TriggerFamily::ResourceAvailable,
            TriggerFamily::Habit,
            TriggerFamily::UserActivity,
            TriggerFamily::KnowledgeUpdate,
            TriggerFamily::PolicyExpiry,
            TriggerFamily::RetryTimer,
            TriggerFamily::HumanResponse,
            TriggerFamily::AgentHandoff,
            TriggerFamily::EvaluationDrift,
            TriggerFamily::Security,
            TriggerFamily::DataFreshness,
            TriggerFamily::ExternalAgent,
            TriggerFamily::ManualNudge,
        ];
        ALL.into_iter().find(|family| family.as_str() == value)
    }

    /// The default proposal kinds a family's judgments may carry. The set is
    /// the binding an author gets unless they narrow it at registration.
    ///
    /// Security and failure families never earn autonomous execution through a
    /// card: their proposals stop at "prepare and ask".
    pub fn default_allowed_proposals(self) -> &'static [ProposalKind] {
        match self {
            TriggerFamily::Deadline
            | TriggerFamily::Schedule
            | TriggerFamily::Heartbeat
            | TriggerFamily::Filesystem
            | TriggerFamily::Git
            | TriggerFamily::Ci
            | TriggerFamily::Completion
            | TriggerFamily::StateTransition
            | TriggerFamily::Webhook
            | TriggerFamily::Message
            | TriggerFamily::ProjectState
            | TriggerFamily::Habit
            | TriggerFamily::UserActivity
            | TriggerFamily::KnowledgeUpdate
            | TriggerFamily::HumanResponse
            | TriggerFamily::AgentHandoff
            | TriggerFamily::DataFreshness
            | TriggerFamily::ManualNudge => &[
                ProposalKind::OpenThread,
                ProposalKind::WriteMemory,
                ProposalKind::CreateAutomation,
                ProposalKind::RunToolApproval,
                ProposalKind::ShowBrief,
            ],
            TriggerFamily::Failure
            | TriggerFamily::Anomaly
            | TriggerFamily::ResourceThreshold
            | TriggerFamily::Lifecycle
            | TriggerFamily::GoalDiscrepancy
            | TriggerFamily::PredictedNeed
            | TriggerFamily::MissingKnowledge
            | TriggerFamily::DependencyReady
            | TriggerFamily::ResourceAvailable
            | TriggerFamily::PolicyExpiry
            | TriggerFamily::RetryTimer
            | TriggerFamily::EvaluationDrift
            | TriggerFamily::Security
            | TriggerFamily::ExternalAgent => &[
                ProposalKind::OpenThread,
                ProposalKind::WriteMemory,
                ProposalKind::ShowBrief,
            ],
        }
    }
}

/// One registered trigger: a family bound to its allowed proposals at
/// author time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerRegistration {
    /// Stable id, e.g. `cron-hourly`.
    pub id: String,
    /// The family this trigger belongs to.
    pub family: TriggerFamily,
    /// What it watches for, one line.
    pub description: String,
    /// The structural capability binding: proposal kinds judgments from this
    /// trigger may carry, narrowed from the family defaults at author time.
    pub allowed_proposal_kinds: Vec<ProposalKind>,
    /// Whether the trigger is enabled.
    pub enabled: bool,
}

impl TriggerRegistration {
    /// Register a trigger with the family's default proposal binding,
    /// narrowed to `requested` — requesting a kind the family never allows is
    /// refused at registration, not silently dropped.
    pub fn new(
        id: impl Into<String>,
        family: TriggerFamily,
        description: impl Into<String>,
        requested: &[ProposalKind],
        enabled: bool,
    ) -> Result<Self, String> {
        let defaults = family.default_allowed_proposals();
        for kind in requested {
            if !defaults.contains(kind) {
                return Err(format!(
                    "trigger family `{}` does not allow proposal kind `{}`",
                    family.as_str(),
                    kind.as_str()
                ));
            }
        }
        Ok(TriggerRegistration {
            id: id.into(),
            family,
            description: description.into(),
            allowed_proposal_kinds: requested.to_vec(),
            enabled,
        })
    }

    /// The binding test the engine runs before a card carries a proposal.
    pub fn allows(&self, kind: ProposalKind) -> bool {
        self.enabled && self.allowed_proposal_kinds.contains(&kind)
    }
}

/// A pluggable source of signals. The engine polls; the source normalizes.
pub trait TriggerSource: Send + Sync {
    /// The registration describing this source's binding.
    fn registration(&self) -> &TriggerRegistration;

    /// Poll for due signals. `now` is supplied so sources never need their own
    /// clock; a source returns only signals it is willing to stand behind.
    fn poll(&mut self, now: chrono::DateTime<chrono::Utc>) -> Vec<crate::signal::Signal>;
}

/// The registry: every trigger the engine may hear from, and their bindings.
#[derive(Debug, Clone, Default)]
pub struct TriggerRegistry {
    registrations: Vec<TriggerRegistration>,
}

impl TriggerRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a trigger. Duplicate ids are refused — a binding that can be
    /// silently replaced is a binding that can be silently widened.
    pub fn register(&mut self, registration: TriggerRegistration) -> Result<(), String> {
        if self
            .registrations
            .iter()
            .any(|existing| existing.id == registration.id)
        {
            return Err(format!(
                "trigger id `{}` is already registered",
                registration.id
            ));
        }
        self.registrations.push(registration);
        Ok(())
    }

    /// Unregister by id; returns whether anything was removed.
    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.registrations.len();
        self.registrations
            .retain(|registration| registration.id != id);
        before != self.registrations.len()
    }

    /// Enable or disable a trigger by id.
    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self
            .registrations
            .iter_mut()
            .find(|registration| registration.id == id)
        {
            Some(registration) => {
                registration.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// Whether a trigger is registered and enabled.
    pub fn is_enabled(&self, id: &str) -> bool {
        self.registrations
            .iter()
            .any(|registration| registration.id == id && registration.enabled)
    }

    /// The structural test: may a judgment derived from trigger `id` carry
    /// `kind`? An unknown or disabled trigger allows nothing.
    pub fn allows(&self, id: &str, kind: ProposalKind) -> bool {
        self.registrations
            .iter()
            .find(|registration| registration.id == id)
            .map(|registration| registration.allows(kind))
            .unwrap_or(false)
    }

    /// The registrations, in registration order.
    pub fn registrations(&self) -> &[TriggerRegistration] {
        &self.registrations
    }

    /// How many triggers are registered.
    pub fn len(&self) -> usize {
        self.registrations.len()
    }

    /// Whether nothing is registered.
    pub fn is_empty(&self) -> bool {
        self.registrations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_round_trip_and_count_thirty_two() {
        for id in [
            "deadline",
            "schedule",
            "heartbeat",
            "filesystem",
            "git",
            "ci",
            "lifecycle",
            "resource_threshold",
            "anomaly",
            "state_transition",
            "completion",
            "failure",
            "webhook",
            "message",
            "project_state",
            "goal_discrepancy",
            "predicted_need",
            "missing_knowledge",
            "dependency_ready",
            "resource_available",
            "habit",
            "user_activity",
            "knowledge_update",
            "policy_expiry",
            "retry_timer",
            "human_response",
            "agent_handoff",
            "evaluation_drift",
            "security",
            "data_freshness",
            "external_agent",
            "manual_nudge",
        ] {
            assert!(TriggerFamily::parse(id).is_some(), "{id} should parse");
        }
        assert_eq!(TriggerFamily::parse("wifi"), None);
    }

    #[test]
    fn security_family_never_binds_autonomous_proposals() {
        let defaults = TriggerFamily::Security.default_allowed_proposals();
        assert!(!defaults.contains(&ProposalKind::RunToolApproval));
        assert!(!defaults.contains(&ProposalKind::CreateAutomation));
        assert!(defaults.contains(&ProposalKind::OpenThread));
    }

    #[test]
    fn registration_refuses_kinds_the_family_does_not_allow() {
        let registration = TriggerRegistration::new(
            "sec-1",
            TriggerFamily::Security,
            "sandbox alert",
            &[ProposalKind::RunToolApproval],
            true,
        );
        assert!(registration.is_err());
        let ok = TriggerRegistration::new(
            "sec-2",
            TriggerFamily::Security,
            "sandbox alert",
            &[ProposalKind::OpenThread],
            true,
        );
        assert!(ok.is_ok());
    }

    #[test]
    fn registry_binding_is_enforced_and_disablement_counts() {
        let mut registry = TriggerRegistry::new();
        registry
            .register(
                TriggerRegistration::new(
                    "fs-watch",
                    TriggerFamily::Filesystem,
                    "source tree changes",
                    &[
                        ProposalKind::OpenThread,
                        ProposalKind::CreateAutomation,
                        ProposalKind::RunToolApproval,
                    ],
                    true,
                )
                .unwrap(),
            )
            .unwrap();
        assert!(registry.allows("fs-watch", ProposalKind::RunToolApproval));
        assert!(!registry.allows("fs-watch", ProposalKind::WriteMemory));
        assert!(!registry.allows("unknown", ProposalKind::OpenThread));
        registry.set_enabled("fs-watch", false);
        assert!(!registry.allows("fs-watch", ProposalKind::OpenThread));
        assert!(registry.set_enabled("fs-watch", true));
    }

    #[test]
    fn duplicate_ids_are_refused() {
        let mut registry = TriggerRegistry::new();
        registry
            .register(TriggerRegistration::new("a", TriggerFamily::Ci, "one", &[], true).unwrap())
            .unwrap();
        assert!(registry
            .register(TriggerRegistration::new("a", TriggerFamily::Ci, "two", &[], true).unwrap())
            .is_err());
        assert_eq!(registry.len(), 1);
        assert!(registry.unregister("a"));
        assert!(registry.is_empty());
    }
}
