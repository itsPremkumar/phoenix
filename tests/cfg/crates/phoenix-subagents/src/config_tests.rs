// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\config.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_defaults_are_valid() {
        assert!(SubagentsConfig::default().validate().is_ok());
        let config = SubagentsConfig::default();
        assert!(config.enabled);
        assert_eq!(config.max_concurrent_children, 8);
        assert_eq!(config.default_strategy, "delegate");
        assert_eq!(config.max_lineage_depth, 3);
    }

    #[test]
    fn broken_values_are_named_refusals() {
        let mut config = SubagentsConfig::default();
        config.max_concurrent_children = 0;
        assert!(config.validate().is_err());

        let mut config = SubagentsConfig::default();
        config.default_strategy = "  ".into();
        assert!(config.validate().is_err());

        let mut config = SubagentsConfig::default();
        config.default_owner = String::new();
        assert!(config.validate().is_err());
    }

    #[test]
    fn partial_settings_keep_the_defaults() {
        let parsed: SubagentsConfig = serde_json::from_str(
            &serde_json::to_string(&serde_json::json!({
                "max_concurrent_children": 4,
                "verify_results": true
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            parsed,
            SubagentsConfig {
                max_concurrent_children: 4,
                verify_results: true,
                ..SubagentsConfig::default()
            }
        );
        assert!(parsed.validate().is_ok());
    }
