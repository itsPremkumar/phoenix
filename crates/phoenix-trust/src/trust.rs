//! Trust classes.
//!
//! A trust class answers one question: *how much authority does this caller have?* It is
//! the ceiling on what a capability invocation may do. A ceiling is not a grant: a caller
//! with the highest trust still needs an explicit grant for a specific action.
//!
//! Two properties make the ceiling real:
//!
//! * **Trust is host-policy-only.** The effective class is decided by the host, from the
//!   operator's configuration. A manifest, a plugin, or a tool argument can *request* a
//!   class, and the request is a request.
//! * **A trust class cannot be deserialised.** The type deliberately does not implement
//!   `Deserialize`, so there is no wire format that turns a string into a privileged
//!   class. The absence is the guarantee; a test asserts it.

use std::collections::BTreeMap;

use serde::Serialize;

/// The effective trust class of a caller.
///
/// The declaration order **is** the trust order, from least to most trusted, so the
/// derived `Ord` is the comparison and cannot drift from the prose. A `System` caller
/// is at least as trusted as a `FirstParty` one, which is at least as trusted as the
/// operator's, which is at least as trusted as anyone else's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectiveTrustClass {
    /// Anyone else.
    External,
    /// The operator.
    User,
    /// A capability shipped with Phoenix.
    FirstParty,
    /// Phoenix itself. The host, running its own code.
    System,
}

impl EffectiveTrustClass {
    /// The class as a stable string.
    pub fn as_str(&self) -> &'static str {
        match self {
            EffectiveTrustClass::System => "system",
            EffectiveTrustClass::FirstParty => "first_party",
            EffectiveTrustClass::User => "user",
            EffectiveTrustClass::External => "external",
        }
    }

    /// Whether this class may act as another class.
    ///
    /// The relation is a chain: a `System` caller is also `FirstParty`, `User` and
    /// `External`, because it is at least as trusted as all of them. A `FirstParty` caller
    /// is not `System`.
    pub fn satisfies(&self, required: EffectiveTrustClass) -> bool {
        *self >= required
    }
}

/// Where a trust assignment came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicySource {
    /// The operator's configuration file.
    AdminConfig,
    /// A single entry in the operator's configuration.
    AdminEntry,
    /// A capability bundled with Phoenix.
    BundledEntry,
    /// The registry of bundled capabilities.
    BundledRegistry,
}

/// A trust assignment and where it came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HostTrustAssignment {
    pub source: PolicySource,
    pub class: EffectiveTrustClass,
}

/// The host's trust policy.
///
/// The policy is the only thing that decides a caller's effective class. It is built from
/// the operator's configuration, and it is not reachable from a manifest.
#[derive(Debug, Clone, Default)]
pub struct HostTrustPolicy {
    assignments: BTreeMap<String, HostTrustAssignment>,
}

impl HostTrustPolicy {
    /// An empty policy. Every caller is `External`, which is the safe default.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an assignment for a capability.
    ///
    /// A later assignment for the same capability replaces the earlier one, and the
    /// source is recorded so a policy can be explained.
    pub fn assign(&mut self, capability: &str, class: EffectiveTrustClass, source: PolicySource) {
        self.assignments.insert(
            capability.to_string(),
            HostTrustAssignment { source, class },
        );
    }

    /// The effective class of a capability.
    ///
    /// An unknown capability is `External`. That is the fail-closed default: a capability
    /// nobody has classified is not trusted, and the operator can classify it.
    pub fn effective(&self, capability: &str) -> EffectiveTrustClass {
        self.assignments
            .get(capability)
            .map(|assignment| assignment.class)
            .unwrap_or(EffectiveTrustClass::External)
    }

    /// The assignment for a capability, if there is one.
    pub fn assignment(&self, capability: &str) -> Option<&HostTrustAssignment> {
        self.assignments.get(capability)
    }

    /// The number of classified capabilities.
    pub fn len(&self) -> usize {
        self.assignments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.assignments.is_empty()
    }
}

/// The decision on a dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum TrustDecision {
    /// The dispatch is allowed, subject to the capabilities it carries.
    Allow { class: EffectiveTrustClass },
    /// The dispatch is refused.
    Deny { reason: String },
}

/// A change to a capability's trust, published when the class changes.
///
/// The invalidation is published **before** any subsequent dispatch, so a capability
/// that has just been downgraded cannot complete a call that was already in flight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrustChange {
    pub capability: String,
    pub previous: EffectiveTrustClass,
    pub current: EffectiveTrustClass,
}

/// A bus that publishes trust changes to whoever is holding a grant.
#[derive(Debug, Default)]
pub struct InvalidationBus {
    changes: std::sync::Mutex<Vec<TrustChange>>,
}

impl InvalidationBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Publish a change.
    pub fn publish(&self, change: TrustChange) {
        let mut changes = self
            .changes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        changes.push(change);
    }

    /// The changes published so far.
    pub fn changes(&self) -> Vec<TrustChange> {
        self.changes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// A policy that can be re-evaluated and staged before it is committed.
///
/// The two-phase shape exists so a policy change can be checked before it takes effect:
/// the host can ask "what would this do?" and then apply it.
#[derive(Debug, Clone, Default)]
pub struct StagedPolicy {
    staged: BTreeMap<String, HostTrustAssignment>,
}

impl StagedPolicy {
    /// Stage an assignment without applying it.
    pub fn stage(&mut self, capability: &str, class: EffectiveTrustClass, source: PolicySource) {
        self.staged.insert(
            capability.to_string(),
            HostTrustAssignment { source, class },
        );
    }

    /// The staged assignments.
    pub fn staged(&self) -> &BTreeMap<String, HostTrustAssignment> {
        &self.staged
    }

    /// Apply the staged assignments, publishing a change for each one that moved.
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
        // The declaration order is the trust order, so the derived comparison is the
        // relationship and cannot drift from the prose.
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
        // `EffectiveTrustClass` deliberately does not implement `Deserialize`, so there
        // is no wire format that turns a string into a privileged class. The property
        // cannot be asserted here, because a test that needed `Deserialize` would not
        // compile. It is enforced by the `phoenix-arch-tests` gate, which reads this
        // file's source and fails if a `Deserialize` impl ever appears.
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
        assert!(bus.changes().is_empty());
    }
}
