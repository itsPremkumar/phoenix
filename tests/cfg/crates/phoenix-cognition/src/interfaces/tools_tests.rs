// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\interfaces\tools.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_tool_round_trips_through_its_wire_name() {
        for tool in MemoryTool::ALL {
            assert_eq!(MemoryTool::parse(tool.as_str()), Some(*tool));
        }
    }

    #[test]
    fn unknown_names_do_not_parse() {
        assert!(MemoryTool::parse("rm_rf_memory").is_none());
        assert!(MemoryTool::parse("").is_none());
    }

    #[test]
    fn tool_names_are_unique() {
        let mut names = tool_names();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "wire names must not collide");
    }

    #[test]
    fn arguments_are_read_tolerantly() {
        let args = serde_json::json!({"query": "  storage engine  ", "limit": 4});
        assert_eq!(arg_str(&args, "query"), Some("storage engine"));
        assert_eq!(arg_u64(&args, "limit"), Some(4));
        assert_eq!(arg_str(&args, "missing"), None);
        assert_eq!(arg_str(&args, "empty"), None);
        let args = serde_json::json!({"empty": ""});
        assert_eq!(arg_str(&args, "empty"), None);
    }
