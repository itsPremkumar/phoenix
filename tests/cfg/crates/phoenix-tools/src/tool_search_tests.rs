// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\tool_search.rs
// original inline module name: tests

    use super::*;

    fn spec(name: &str, description: &str) -> ToolSpec {
        ToolSpec::new(
            name,
            description,
            json!({"type": "object"}),
            RiskLevel::ReadOnly,
        )
    }

    fn catalogue() -> Vec<ToolSpec> {
        vec![
            spec("fs_read", "Read a file"),
            spec("fs_write", "Write a file"),
            spec("web_search", "Search the web for news"),
            spec("browser_navigate", "Open a URL in the browser"),
        ]
    }

    #[test]
    fn off_keeps_every_tool_visible() {
        let plan = plan(&catalogue(), &ToolSearchConfig::default());
        assert_eq!(plan.visible.len(), 4);
        assert!(plan.deferred.is_empty());
        assert!(!plan.is_active());
    }

    #[test]
    fn on_defers_the_non_core_tools_and_adds_the_bridge() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::On,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.is_active());
        assert!(plan.visible.iter().any(|spec| spec.name == "fs_read"));
        assert!(plan.visible.iter().any(|spec| spec.name == "fs_write"));
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == TOOL_SEARCH_NAME)
        );
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == TOOL_DESCRIBE_NAME)
        );
        assert!(plan.visible.iter().any(|spec| spec.name == TOOL_CALL_NAME));
        assert!(plan.deferred.iter().any(|spec| spec.name == "web_search"));
        assert!(
            plan.deferred
                .iter()
                .any(|spec| spec.name == "browser_navigate")
        );
    }

    #[test]
    fn auto_keeps_a_small_catalogue_visible() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::Auto,
            threshold: 24,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.deferred.is_empty());
    }

    #[test]
    fn auto_defers_a_large_catalogue() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::Auto,
            threshold: 2,
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.is_active());
    }

    #[test]
    fn an_explicit_defer_list_is_honoured() {
        let config = ToolSearchConfig {
            mode: ToolSearchMode::On,
            defer: ["web_search".to_string()].into_iter().collect(),
            ..Default::default()
        };
        let plan = plan(&catalogue(), &config);
        assert!(plan.deferred.iter().any(|spec| spec.name == "web_search"));
        // A tool that is not on the list stays visible.
        assert!(
            plan.visible
                .iter()
                .any(|spec| spec.name == "browser_navigate")
        );
    }

    #[test]
    fn search_ranks_an_exact_name_first() {
        let results = search(&catalogue(), "web_search", 10);
        assert_eq!(results[0].name, "web_search");
    }

    #[test]
    fn search_matches_a_description() {
        let results = search(&catalogue(), "browser", 10);
        assert_eq!(results[0].name, "browser_navigate");
    }

    #[test]
    fn search_respects_the_limit() {
        let results = search(&catalogue(), "file", 1);
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        assert!(search(&catalogue(), "   ", 10).is_empty());
    }

    #[test]
    fn describe_carries_the_schema() {
        let described = describe(&catalogue()[0]);
        assert_eq!(described["name"], "fs_read");
        assert_eq!(described["parameters"]["type"], "object");
    }
