// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\lib.rs
// original inline module name: tests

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
