// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\code_mode.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::RiskLevel;

    fn spec_of(name: &str, risk: RiskLevel) -> ToolSpec {
        ToolSpec::new(
            name,
            format!("The {name} tool.\nA second line."),
            json!({"type": "object"}),
            risk,
        )
    }

    #[test]
    fn the_catalogue_leaves_out_the_bridge_and_the_program_tool() {
        let specs = vec![
            spec_of("fs_read", RiskLevel::ReadOnly),
            spec_of("tool_call", RiskLevel::ReadOnly),
            spec_of("tool_search", RiskLevel::ReadOnly),
            spec_of("request_permissions", RiskLevel::ReadOnly),
            spec_of(CODE_MODE_TOOL, RiskLevel::ReadOnly),
        ];
        let catalogue = catalog(&specs);
        let names: Vec<&str> = catalogue.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["fs_read"]);
    }

    #[test]
    fn a_catalogue_entry_carries_the_schema_and_the_risk() {
        let catalogue = catalog(&[spec_of("fs_write", RiskLevel::Mutating)]);
        assert_eq!(catalogue[0].risk, RiskLevel::Mutating);
        assert_eq!(catalogue[0].input_schema["type"], "object");
    }

    #[test]
    fn a_structured_result_is_used_as_it_is() {
        let output = ToolOutput::ok("ignored").with_structured(json!({"a": 1}));
        assert_eq!(to_value(&output), json!({"a": 1}));
    }

    #[test]
    fn a_json_text_result_is_parsed() {
        let output = ToolOutput::ok("{\"a\": 1}");
        assert_eq!(to_value(&output), json!({"a": 1}));
    }

    #[test]
    fn a_plain_text_result_stays_a_string() {
        let output = ToolOutput::ok("hello");
        assert_eq!(to_value(&output), json!("hello"));
    }
