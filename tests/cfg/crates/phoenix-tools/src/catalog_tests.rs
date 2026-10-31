// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\catalog.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::RiskLevel;
    use serde_json::json;

    fn spec(name: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            "a tool that does something",
            json!({"type": "object"}),
            RiskLevel::ReadOnly,
        )
    }

    #[test]
    fn the_core_set_holds_no_duplicates() {
        let mut names: Vec<&str> = CORE_TOOLS.to_vec();
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "the core set must not repeat a tool");
    }

    #[test]
    fn no_extended_name_is_also_a_core_name() {
        for (category, names) in EXTENDED_TOOL_INVENTORY {
            for name in *names {
                assert!(
                    !is_core(name),
                    "{name} ({category}) is listed as both core and extended"
                );
            }
