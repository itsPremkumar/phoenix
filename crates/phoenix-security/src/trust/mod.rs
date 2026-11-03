//! The trust perimeter.
//!
//! Everything a capability invocation must pass through lives here:
//!
//! * [`trust`] — trust classes, and the host policy that assigns them.
//! * [`origin`] — the per-origin gate matrix, and the fold to `Forbidden`.
//! * [`lease`] — the approval lease lifecycle, with its single-winner claim.
//! * [`policy`] — standing approvals, per-capability overrides, auto-approval.
//! * [`mode`] — the session permission modes, and how a mode folds into a decision.
//! * [`messaging`] — the cross-session messaging policy.
//! * [`evidence`] — sealed trusted requests, and the untrusted kind everybody can build.
//! * [`actor`] — the exact actor binding a resume must match.
//!
//! The design follows one principle throughout: **unconfigured is not permitted.** An
//! unknown capability is external and forbidden. An unknown origin entry is forbidden.
//! An unknown request is untrusted. Every default is the restrictive one, so the cost of
//! forgetting to configure something is a refusal, not a hole.
//!
//! A *mode* is the one exception to that rule, and it earns the exception by never
//! widening a refusal: a mode may approve what the policy only asked about, but a
//! denial is a denial in every mode.

pub mod actor;
pub mod evidence;
pub mod lease;
pub mod messaging;
pub mod mode;
pub mod origin;
pub mod policy;
pub mod trust;

pub use actor::ActorBinding;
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
pub use trust::{
    EffectiveTrustClass, HostTrustAssignment, HostTrustPolicy, InvalidationBus, PolicySource,
    StagedPolicy, TrustChange, TrustDecision,
};

/// The decision on a dispatch, after trust and the gate matrix are folded together.
///
/// The order matters. Trust is checked first, then the origin matrix, then the standing
/// approvals. A capability that is forbidden at an origin is forbidden regardless of
/// whether somebody granted it a standing approval: a standing approval is permission to
/// *ask*, not permission to bypass a prohibition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// The dispatch may proceed.
    Allow {
        class: EffectiveTrustClass,
        requirement: GateRequirement,
    },
    /// The dispatch must wait for a human.
    NeedsApproval {
        requirement: GateRequirement,
        reason: String,
    },
    /// The dispatch is refused.
    Deny { reason: String },
}

/// The decision engine.
pub struct Dispatcher {
    policy: HostTrustPolicy,
    matrix: OriginGateMatrix,
    overrides: CapabilityOverridePolicy,
    standing: PersistentApprovalPolicy,
    auto_approve: AutoApproveSetting,
}

impl Dispatcher {
    /// Build a dispatcher.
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

    /// The host's trust policy.
    pub fn policy(&self) -> &HostTrustPolicy {
        &self.policy
    }

    /// The gate matrix.
    pub fn matrix(&self) -> &OriginGateMatrix {
        &self.matrix
    }

    /// The standing approvals.
    pub fn standing(&self) -> &PersistentApprovalPolicy {
        &self.standing
    }

    /// Decide whether a dispatch may proceed.
    ///
    /// `fingerprint` identifies the exact call, so a standing approval can be pinned to
    /// one command rather than to a whole capability.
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
        // A standing approval is permission to *ask*, not permission to bypass a ban.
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
