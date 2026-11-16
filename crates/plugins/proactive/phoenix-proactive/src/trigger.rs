use serde::{Deserialize, Serialize};

use phoenix_storage_surrealdb::records::proactive::ProposalKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerFamily {
    Deadline,
    Schedule,
    Heartbeat,
    Filesystem,
    Git,
    Ci,
    Lifecycle,
    ResourceThreshold,
    Anomaly,
    StateTransition,
    Completion,
    Failure,
    Webhook,
    Message,
    ProjectState,
    GoalDiscrepancy,
    PredictedNeed,
    MissingKnowledge,
    DependencyReady,
    ResourceAvailable,
    Habit,
    UserActivity,
    KnowledgeUpdate,
    PolicyExpiry,
    RetryTimer,
    HumanResponse,
    AgentHandoff,
    EvaluationDrift,
    Security,
    DataFreshness,
    ExternalAgent,
    ManualNudge,
}

impl TriggerFamily {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerRegistration {
    pub id: String,
    pub family: TriggerFamily,
    pub description: String,
    pub allowed_proposal_kinds: Vec<ProposalKind>,
    pub enabled: bool,
}

impl TriggerRegistration {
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

    pub fn allows(&self, kind: ProposalKind) -> bool {
        self.enabled && self.allowed_proposal_kinds.contains(&kind)
    }
}

pub trait TriggerSource: Send + Sync {
    fn registration(&self) -> &TriggerRegistration;

    fn poll(&mut self, now: chrono::DateTime<chrono::Utc>) -> Vec<crate::signal::Signal>;
}

#[derive(Debug, Clone, Default)]
pub struct TriggerRegistry {
    registrations: Vec<TriggerRegistration>,
}

impl TriggerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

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

    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.registrations.len();
        self.registrations
            .retain(|registration| registration.id != id);
        before != self.registrations.len()
    }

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

    pub fn is_enabled(&self, id: &str) -> bool {
        self.registrations
            .iter()
            .any(|registration| registration.id == id && registration.enabled)
    }

    pub fn allows(&self, id: &str, kind: ProposalKind) -> bool {
        self.registrations
            .iter()
            .find(|registration| registration.id == id)
            .map(|registration| registration.allows(kind))
            .unwrap_or(false)
    }

    pub fn registrations(&self) -> &[TriggerRegistration] {
        &self.registrations
    }

    pub fn len(&self) -> usize {
        self.registrations.len()
    }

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
