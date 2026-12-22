pub mod actor;
pub mod authority;
pub mod evidence;
pub mod lease;
pub mod messaging;
pub mod mode;
pub mod origin;
pub mod policy;
pub use authority as trust;

pub use actor::ActorBinding;
pub use authority::{
    EffectiveTrustClass, HostTrustAssignment, HostTrustPolicy, InvalidationBus, PolicySource,
    StagedPolicy, TrustChange, TrustDecision,
};
pub use evidence::{MintAuthority, Presents, TrustedInboundRequest, UntrustedInboundRequest};
pub use lease::{CapabilityLease, LeaseError, LeaseState, LeaseStore};
pub use messaging::{
    effective_inbound, evaluate_delivery, InboundPolicy, MessageDisposition, MessagingPolicy,
    DEFAULT_DIALOG_EXPIRY_MINUTES,
};
pub use mode::{
    classify_capability, fold_mode, resolve_mode, CapabilityClass, ModeResolution, ModeSource,
    RejectedMode, SessionMode,
};
pub use origin::{GateRequirement, Origin, OriginGateMatrix};
pub use policy::{
    AutoApproveSetting, CapabilityOverridePolicy, CapabilityPermissionOverride, PermissionMode,
    PersistentApproval, PersistentApprovalPolicy,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    Allow {
        class: EffectiveTrustClass,
        requirement: GateRequirement,
    },
    NeedsApproval {
        requirement: GateRequirement,
        reason: String,
    },
    Deny {
        reason: String,
    },
}

#[derive(Debug)]
pub struct Dispatcher {
    policy: HostTrustPolicy,
    matrix: OriginGateMatrix,
    overrides: CapabilityOverridePolicy,
    standing: PersistentApprovalPolicy,
    auto_approve: AutoApproveSetting,
}

impl Dispatcher {
    #[must_use]
    pub fn new(
        policy: HostTrustPolicy,
        matrix: OriginGateMatrix,
        overrides: CapabilityOverridePolicy,
        standing: PersistentApprovalPolicy,
        auto_approve: AutoApproveSetting,
    ) -> Self {
        Self {
            policy,
            matrix,
            overrides,
            standing,
            auto_approve,
        }
    }

    #[must_use]
    pub fn policy(&self) -> &HostTrustPolicy {
        &self.policy
    }

    #[must_use]
    pub fn matrix(&self) -> &OriginGateMatrix {
        &self.matrix
    }

    #[must_use]
    pub fn standing(&self) -> &PersistentApprovalPolicy {
        &self.standing
    }

    #[must_use]
    pub fn decide(
        &self,
        capability: &str,
        origin: Origin,
        fingerprint: &str,
        risk: phoenix_core::RiskLevel,
    ) -> DispatchOutcome {
        let class = self.policy.effective(capability);
        let requirement = self.overrides.resolve(&self.matrix, capability, origin);

        if requirement.is_forbidden() {
            return DispatchOutcome::Deny {
                reason: format!(
                    "`{capability}` is forbidden at the {} origin",
                    origin.as_str()
                ),
            };
        }
        if requirement == GateRequirement::Allow || requirement == GateRequirement::Ungated {
            return DispatchOutcome::Allow { class, requirement };
        }
        if self.standing.allows(capability, fingerprint, origin) {
            return DispatchOutcome::Allow { class, requirement };
        }
        if requirement == GateRequirement::GatedUnlessGranted {
            return DispatchOutcome::Deny {
                reason: format!(
                    "`{capability}` needs a grant at the {} origin and there is none",
                    origin.as_str()
                ),
            };
        }
        if self.auto_approve.allows(risk) {
            return DispatchOutcome::Allow { class, requirement };
        }
        DispatchOutcome::NeedsApproval {
            requirement,
            reason: format!(
                "`{capability}` needs a decision at the {} origin",
                origin.as_str()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_core::RiskLevel;

    fn dispatcher(matrix: OriginGateMatrix) -> Dispatcher {
        Dispatcher::new(
            HostTrustPolicy::new(),
            matrix,
            CapabilityOverridePolicy::new(),
            PersistentApprovalPolicy::new(),
            AutoApproveSetting::default(),
        )
    }

    #[test]
    fn an_unclassified_capability_is_denied() {
        let outcome = dispatcher(OriginGateMatrix::new()).decide(
            "shell_exec",
            Origin::LoopRun,
            "fingerprint",
            RiskLevel::Destructive,
        );
        assert!(matches!(outcome, DispatchOutcome::Deny { .. }));
    }

    #[test]
    fn a_permitted_capability_is_allowed() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("memory_read", Origin::LoopRun, GateRequirement::Ungated);
        let outcome = dispatcher(matrix).decide(
            "memory_read",
            Origin::LoopRun,
            "fingerprint",
            RiskLevel::ReadOnly,
        );
        assert!(matches!(outcome, DispatchOutcome::Allow { .. }));
    }

    #[test]
    fn a_gated_capability_needs_approval() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("shell_exec", Origin::LoopRun, GateRequirement::Ask);
        let outcome = dispatcher(matrix).decide(
            "shell_exec",
            Origin::LoopRun,
            "fingerprint",
            RiskLevel::Destructive,
        );
        assert!(matches!(outcome, DispatchOutcome::NeedsApproval { .. }));
    }

    #[test]
    fn a_standing_approval_satisfies_a_gate() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("shell_exec", Origin::LoopRun, GateRequirement::Ask);
        let mut standing = PersistentApprovalPolicy::new();
        standing.grant(PersistentApproval::exact(
            "shell_exec",
            "fingerprint",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        ));
        let outcome = Dispatcher::new(
            HostTrustPolicy::new(),
            matrix,
            CapabilityOverridePolicy::new(),
            standing,
            AutoApproveSetting::default(),
        )
        .decide(
            "shell_exec",
            Origin::LoopRun,
            "fingerprint",
            RiskLevel::Destructive,
        );
        assert!(matches!(outcome, DispatchOutcome::Allow { .. }));
    }

    #[test]
    fn a_standing_approval_does_not_override_a_prohibition() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set("shell_exec", Origin::Automation, GateRequirement::Forbidden);
        let mut standing = PersistentApprovalPolicy::new();
        standing.grant(PersistentApproval::exact(
            "shell_exec",
            "fingerprint",
            Origin::Automation,
            "2026-10-20T00:00:00Z",
        ));
        let outcome = Dispatcher::new(
            HostTrustPolicy::new(),
            matrix,
            CapabilityOverridePolicy::new(),
            standing,
            AutoApproveSetting::default(),
        )
        .decide(
            "shell_exec",
            Origin::Automation,
            "fingerprint",
            RiskLevel::Destructive,
        );
        assert!(matches!(outcome, DispatchOutcome::Deny { .. }));
    }

    #[test]
    fn a_gated_unless_granted_capability_is_denied_without_a_grant() {
        let mut matrix = OriginGateMatrix::new();
        matrix.set(
            "fs_write",
            Origin::Product,
            GateRequirement::GatedUnlessGranted,
        );
        let outcome = dispatcher(matrix).decide(
            "fs_write",
            Origin::Product,
            "fingerprint",
            RiskLevel::Mutating,
        );
        assert!(matches!(outcome, DispatchOutcome::Deny { .. }));
    }
}
