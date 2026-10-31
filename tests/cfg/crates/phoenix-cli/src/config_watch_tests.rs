// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\config_watch.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn an_unchanged_configuration_has_no_diff() {
        let config = Config::default();
        let diff = diff(&config, &config.clone());
        assert!(diff.is_empty());
    }

    #[test]
    fn a_changed_section_is_named() {
        let previous = Config::default();
        let mut candidate = previous.clone();
        candidate.agent.max_steps = 99;
        let diff = diff(&previous, &candidate);
        assert!(!diff.is_empty());
        assert!(diff.changed.contains(&"agent".to_string()));
    }

    #[tokio::test]
    async fn a_live_configuration_is_replaced() {
        let live = LiveConfig::new(Config::default());
        let mut candidate = live.current();
        candidate.agent.max_steps = 42;
        live.replace(candidate);
        assert_eq!(live.current().agent.max_steps, 42);
    }
