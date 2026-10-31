// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\tool.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn truncation_respects_utf8_boundaries() {
        let out = ToolOutput::ok("é".repeat(100)); // 200 bytes
        let truncated = out.truncate_to(51);
        assert!(truncated.truncated);
        assert!(truncated.content.len() <= 51);
        // Must still be valid UTF-8 (it is, because String).
        assert!(truncated.content.starts_with("é"));
    }

    #[test]
    fn truncation_preserves_head_and_tail_diagnostics() {
        let content = format!("START {} END", "x".repeat(200));
        let truncated = ToolOutput::ok(content).truncate_to(80);
        assert!(truncated.truncated);
        assert!(truncated.content.len() <= 80);
        assert!(truncated.content.starts_with("START"));
        assert!(truncated.content.ends_with("END"));
        assert!(truncated.content.contains("output truncated:"));
    }

    #[test]
    fn structured_output_is_included_in_the_byte_budget() {
        let output = ToolOutput::ok("some text")
            .with_structured(serde_json::json!({"payload":"x".repeat(100)}))
            .truncate_to(32);
        assert!(output.truncated);
        assert!(output.structured.is_none());
        assert!(output.content.len() <= 32);

        let output = ToolOutput::ok("long text")
            .with_structured(serde_json::json!({"ok":true}))
            .truncate_to(16);
        assert!(output.truncated);
        let structured_size = serde_json::to_vec(output.structured.as_ref().unwrap())
            .unwrap()
            .len();
        assert!(output.content.len() + structured_size <= 16);
    }

    #[test]
    fn short_output_is_not_marked_truncated() {
        let out = ToolOutput::ok("short").truncate_to(1024);
        assert!(!out.truncated);
    }

    #[test]
    fn destructive_risk_requires_approval_by_default() {
        assert!(RiskLevel::Destructive.requires_approval_by_default());
        assert!(!RiskLevel::ReadOnly.requires_approval_by_default());
    }

    #[test]
    fn function_definition_shape_is_stable() {
        let spec = ToolSpec::new(
            "fs_read",
            "read a file",
            serde_json::json!({"type": "object"}),
            RiskLevel::ReadOnly,
        );
        let def = spec.to_function_definition();
        assert_eq!(def["name"], "fs_read");
        assert!(def["parameters"]["type"] == "object");
    }
