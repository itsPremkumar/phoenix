// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-security\src\policy.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::ToolSpec;

    #[test]
    fn read_only_mode_blocks_mutating_tools() {
        let mut policy = PermissionPolicy::sandbox();
        policy.read_only_mode = true;
        let spec = ToolSpec::new(
            "fs_write",
            "write a file",
            serde_json::json!({}),
            RiskLevel::Mutating,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn low_risk_is_auto_allowed_by_default() {
        let policy = PermissionPolicy::local_default();
        let spec = ToolSpec::new(
            "fs_read",
            "read a file",
            serde_json::json!({}),
            RiskLevel::ReadOnly,
        );
        assert_eq!(policy.evaluate(&spec), ToolDecision::Allow);
    }

    #[test]
    fn destructive_tool_requires_ask() {
        let policy = PermissionPolicy::local_default();
        let spec = ToolSpec::new(
            "shell_exec",
            "run a command",
            serde_json::json!({}),
            RiskLevel::Destructive,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Ask { .. }));
    }

    #[test]
    fn denied_tool_overrides_risk() {
        let mut policy = PermissionPolicy::local_default();
        policy.denied.insert("rm".to_string());
        let spec = ToolSpec::new("rm", "remove", serde_json::json!({}), RiskLevel::ReadOnly);
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn network_disabled_blocks_external_tools() {
        let mut policy = PermissionPolicy::local_default();
        policy.allow_network = false;
        let spec = ToolSpec::new(
            "http_request",
            "fetch url",
            serde_json::json!({}),
            RiskLevel::External,
        );
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }

    #[test]
    fn per_tool_allow_rule_cannot_override_read_only_safety_gate() {
        let mut policy = PermissionPolicy::sandbox();
        policy.rules.insert(
            "trusted".to_string(),
            Rule {
                action: PolicyAction::Allow,
                reason: Some("exempted".to_string()),
            },
        );
        let spec = ToolSpec::new("trusted", "", serde_json::json!({}), RiskLevel::Privileged);
        assert!(matches!(policy.evaluate(&spec), ToolDecision::Deny { .. }));
    }
