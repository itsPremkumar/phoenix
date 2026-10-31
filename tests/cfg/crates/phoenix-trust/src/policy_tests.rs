// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\policy.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::RiskLevel;

    #[test]
    fn a_standing_approval_covers_the_call_it_was_granted_for() {
        let mut policy = PersistentApprovalPolicy::new();
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "fingerprint-abc",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        ));
        assert!(policy.allows("shell_exec", "fingerprint-abc", Origin::LoopRun));
        assert!(!policy.allows("shell_exec", "fingerprint-xyz", Origin::LoopRun));
        assert!(!policy.allows("shell_exec", "fingerprint-abc", Origin::Automation));
        assert!(!policy.allows("fs_write", "fingerprint-abc", Origin::LoopRun));
    }

    #[test]
    fn revoking_removes_every_standing_approval_for_the_capability() {
        let mut policy = PersistentApprovalPolicy::new();
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "a",
            Origin::LoopRun,
            "2026-10-20T00:00:00Z",
        ));
        policy.grant(PersistentApproval::exact(
            "shell_exec",
            "b",
            Origin::Product,
            "2026-10-20T00:00:00Z",
        ));
        assert_eq!(policy.revoke("shell_exec"), 2);
        assert!(!policy.allows("shell_exec", "a", Origin::LoopRun));
    }

    #[test]
    fn an_override_replaces_the_matrix_entry() {
        let mut matrix = crate::origin::OriginGateMatrix::new();
        matrix.set(
            "memory_read",
            Origin::Automation,
            GateRequirement::Forbidden,
        );
        let mut overrides = CapabilityOverridePolicy::new();
        overrides.set("memory_read", GateRequirement::Ungated);
        assert_eq!(
            overrides.resolve(&matrix, "memory_read", Origin::Automation),
            GateRequirement::Ungated
        );
        // A capability with no override still follows the matrix.
        assert_eq!(
            overrides.resolve(&matrix, "fs_write", Origin::Automation),
            GateRequirement::Forbidden
        );
    }

    #[test]
    fn auto_approval_is_off_by_default() {
        let setting = AutoApproveSetting::default();
        assert!(!setting.allows(RiskLevel::ReadOnly));
    }

    #[test]
    fn auto_approval_respects_the_risk_ceiling() {
        let setting = AutoApproveSetting {
            enabled: true,
            max_risk: Some(RiskLevel::Mutating),
        };
        assert!(setting.allows(RiskLevel::ReadOnly));
        assert!(setting.allows(RiskLevel::Mutating));
        assert!(!setting.allows(RiskLevel::Destructive));
        assert!(!setting.allows(RiskLevel::External));
    }
