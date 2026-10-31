// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\handlers.rs
// original inline module name: tests

    use super::*;
    use phoenix_plugins::PhoenixTool;
    use std::collections::BTreeSet;

    #[test]
    fn the_table_serves_every_builtin_name_once() {
        let names = builtin_names();
        let unique: BTreeSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "a tool name is served twice");
        assert!(unique.contains("fs_read"));
        assert!(unique.contains("apply_patch"));
        assert!(unique.contains("tool_call"));
    }

    #[test]
    fn an_unknown_name_has_no_handler() {
        assert!(builtin_handler("not_a_tool").is_none());
        assert!(builtin_handler("fs_read").is_some());
    }

    #[test]
    fn every_advertised_workspace_tool_has_a_handler() {
        let dir = tempfile::tempdir().unwrap();
        let registry = crate::ToolRegistry::new(&[dir.path().to_path_buf()], false, &[]).unwrap();
        let advertised: Vec<String> = registry
            .specs()
            .iter()
            .map(|spec| spec.name.clone())
            .collect();
        assert!(!advertised.is_empty());
        for name in &advertised {
            assert!(
                builtin_handler(name).is_some(),
                "the advertised tool `{name}` has no handler"
            );
        }
