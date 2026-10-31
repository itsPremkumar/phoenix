// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\toolsets.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn resolves_a_flat_toolset() {
        let registry = ToolsetRegistry::new();
        let tools = registry.resolve("core").unwrap();
        assert!(tools.contains("fs_read"));
        assert!(tools.contains("apply_patch"));
        assert!(!tools.contains("shell_exec"));
    }

    #[test]
    fn resolves_includes_transitively() {
        let mut registry = ToolsetRegistry::new();
        registry.register(Toolset::new(
            "everything",
            "all of it",
            &["todo_list"],
            &["core", "web"],
        ));
        let tools = registry.resolve("everything").unwrap();
        assert!(tools.contains("fs_read"));
        assert!(tools.contains("web_search"));
        assert!(tools.contains("todo_list"));
    }

    #[test]
    fn a_cycle_is_reported_not_hung() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new("a", "a", &[], &["b"]));
        registry.register(Toolset::new("b", "b", &[], &["a"]));
        let error = registry.resolve("a").unwrap_err();
        assert!(matches!(error, ToolsetError::Cycle(_)));
        assert!(error.to_string().contains("cycle"));
    }

    #[test]
    fn an_unknown_include_is_reported() {
        let mut registry = ToolsetRegistry::empty();
        registry.register(Toolset::new("a", "a", &[], &["nope"]));
        let error = registry.resolve("a").unwrap_err();
        assert_eq!(error, ToolsetError::Unknown("nope".to_string()));
    }

    #[test]
    fn an_enabled_selection_narrows_the_active_set() {
        let mut registry = ToolsetRegistry::new();
        registry.set_enabled(Some(vec!["read".to_string()]));
        let active = registry.resolve_active().unwrap();
        assert!(active.contains("fs_read"));
        assert!(!active.contains("fs_write"));
    }

    #[test]
    fn a_disabled_toolset_stays_disabled_inside_a_selection() {
        let mut registry = ToolsetRegistry::new();
        registry.set_enabled(Some(vec!["core".to_string(), "web".to_string()]));
        registry.disable("web");
        let active = registry.resolve_active().unwrap();
        assert!(active.contains("fs_read"));
        assert!(!active.contains("web_search"));
    }

    #[test]
    fn every_builtin_toolset_resolves() {
        let registry = ToolsetRegistry::new();
        for name in registry.names() {
            registry.resolve(&name).unwrap_or_else(|error| {
                panic!("builtin toolset `{name}` does not resolve: {error}")
            });
