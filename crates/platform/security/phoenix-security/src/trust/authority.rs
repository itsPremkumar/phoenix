use std::collections::BTreeMap;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveTrustClass {
    External,
    User,
    FirstParty,
    System,
}

impl EffectiveTrustClass {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            EffectiveTrustClass::System => "system",
            EffectiveTrustClass::FirstParty => "first_party",
            EffectiveTrustClass::User => "user",
            EffectiveTrustClass::External => "external",
        }
    }

    #[must_use]
    pub fn satisfies(self, required: EffectiveTrustClass) -> bool {
        self >= required
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySource {
    AdminConfig,
    AdminEntry,
    BundledEntry,
    BundledRegistry,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostTrustAssignment {
    pub source: PolicySource,
    pub class: EffectiveTrustClass,
}

#[derive(Debug, Clone, Default)]
pub struct HostTrustPolicy {
    assignments: BTreeMap<String, HostTrustAssignment>,
}

impl HostTrustPolicy {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn assign(&mut self, capability: &str, class: EffectiveTrustClass, source: PolicySource) {
        self.assignments.insert(
            capability.to_string(),
            HostTrustAssignment { source, class },
        );
    }

    #[must_use]
    pub fn effective(&self, capability: &str) -> EffectiveTrustClass {
        self.assignments
            .get(capability)
            .map_or(EffectiveTrustClass::External, |assignment| assignment.class)
    }

    #[must_use]
    pub fn assignment(&self, capability: &str) -> Option<&HostTrustAssignment> {
        self.assignments.get(capability)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.assignments.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.assignments.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum TrustDecision {
    Allow { class: EffectiveTrustClass },
    Deny { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrustChange {
    pub capability: String,
    pub previous: EffectiveTrustClass,
    pub current: EffectiveTrustClass,
}

#[derive(Debug, Default)]
pub struct InvalidationBus {
    changes: std::sync::Mutex<Vec<TrustChange>>,
}

impl InvalidationBus {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn publish(&self, change: TrustChange) {
        let mut changes = self
            .changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        changes.push(change);
    }

    pub fn changes(&self) -> Vec<TrustChange> {
        self.changes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[derive(Debug, Clone, Default)]
pub struct StagedPolicy {
    staged: BTreeMap<String, HostTrustAssignment>,
}

impl StagedPolicy {
    pub fn stage(&mut self, capability: &str, class: EffectiveTrustClass, source: PolicySource) {
        self.staged.insert(
            capability.to_string(),
            HostTrustAssignment { source, class },
        );
    }

    #[must_use]
    pub fn staged(&self) -> &BTreeMap<String, HostTrustAssignment> {
        &self.staged
    }

    pub fn commit(self, policy: &mut HostTrustPolicy, bus: &InvalidationBus) {
        for (capability, assignment) in self.staged {
            let previous = policy.effective(&capability);
            policy.assign(&capability, assignment.class, assignment.source);
            if previous != assignment.class {
                bus.publish(TrustChange {
                    capability,
                    previous,
                    current: assignment.class,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unclassified_capability_is_external() {
        let policy = HostTrustPolicy::new();
        assert_eq!(
            policy.effective("never-heard-of-it"),
            EffectiveTrustClass::External
        );
    }

    #[test]
    fn the_trust_chain_orders_the_classes() {
        assert!(EffectiveTrustClass::System.satisfies(EffectiveTrustClass::FirstParty));
        assert!(EffectiveTrustClass::System.satisfies(EffectiveTrustClass::External));
        assert!(EffectiveTrustClass::FirstParty.satisfies(EffectiveTrustClass::User));
        assert!(!EffectiveTrustClass::External.satisfies(EffectiveTrustClass::User));
        assert!(!EffectiveTrustClass::User.satisfies(EffectiveTrustClass::FirstParty));
        assert!(EffectiveTrustClass::External < EffectiveTrustClass::User);
        assert!(EffectiveTrustClass::User < EffectiveTrustClass::FirstParty);
        assert!(EffectiveTrustClass::FirstParty < EffectiveTrustClass::System);
    }

    #[test]
    fn a_trust_class_serialises_but_is_not_deserialised() {
        let rendered = serde_json::to_string(&EffectiveTrustClass::System).unwrap();
        assert_eq!(rendered, "\"system\"");
    }

    #[test]
    fn a_policy_change_publishes_a_change_before_the_next_dispatch() {
        let mut policy = HostTrustPolicy::new();
        let bus = InvalidationBus::new();
        policy.assign(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::BundledEntry,
        );
        assert_eq!(
            policy.effective("shell_exec"),
            EffectiveTrustClass::FirstParty
        );

        let mut staged = StagedPolicy::default();
        staged.stage(
            "shell_exec",
            EffectiveTrustClass::External,
            PolicySource::AdminEntry,
        );
        staged.commit(&mut policy, &bus);

        assert_eq!(
            policy.effective("shell_exec"),
            EffectiveTrustClass::External
        );
        let changes = bus.changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].previous, EffectiveTrustClass::FirstParty);
        assert_eq!(changes[0].current, EffectiveTrustClass::External);
    }

    #[test]
    fn a_change_that_moves_nothing_publishes_nothing() {
        let mut policy = HostTrustPolicy::new();
        let bus = InvalidationBus::new();
        policy.assign(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::BundledEntry,
        );
        let mut staged = StagedPolicy::default();
        staged.stage(
            "shell_exec",
            EffectiveTrustClass::FirstParty,
            PolicySource::AdminEntry,
        );
        staged.commit(&mut policy, &bus);
        let changes = bus.changes();
        assert!(changes.is_empty(), "unexpected trust changes: {changes:?}");
    }
}
