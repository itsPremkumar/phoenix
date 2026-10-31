// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\registry.rs
// original inline module name: tests

    use super::*;

    #[derive(Debug)]
    struct Widget(String);

    impl Named for Widget {
        fn name(&self) -> &str {
            &self.0
        }
    }

    #[test]
    fn lookups_normalize_case_and_trim() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("preset");
        registry.register(Arc::new(Widget("Deep-Research".into())));
        assert!(registry.get("  deep-research ").is_some());
        assert!(registry.get("DEEP-RESEARCH").is_some());
        assert!(registry.get("other").is_none());
        assert_eq!(registry.names(), vec!["deep-research".to_string()]);
    }

    #[test]
    fn plugin_registration_refuses_duplicates_and_shuts_down_safely() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("role");
        let first = Arc::new(Widget("reviewer".into()));
        let key = registry.register_plugin(first.clone()).unwrap();
        assert_eq!(key, "reviewer");

        let duplicate = Arc::new(Widget("reviewer".into()));
        let error = registry
            .register_plugin(duplicate)
            .expect_err("a duplicate name is refused");
        assert!(error.to_string().contains("already registered"), "{error}");

        // A different owner with the same name cannot evict the first.
        let impostor = Arc::new(Widget("reviewer".into()));
        registry.register(impostor);
        assert!(!registry.unregister_plugin("reviewer", &first));
        assert!(registry.get("reviewer").is_some(), "the impostor stays");

        // The rightful owner removes only itself.
        registry.register(first.clone());
        assert!(registry.unregister_plugin("reviewer", &first));
        assert!(registry.get("reviewer").is_none());
    }

    #[test]
    fn require_fails_closed_with_the_family_and_fix() {
        let registry: TypedRegistry<Widget> = TypedRegistry::new("strategy");
        let error = registry
            .require("swarm_dag")
            .expect_err("nothing is registered");
        match error {
            SubagentError::NotRegistered { kind, name, reason } => {
                assert_eq!(kind, "strategy");
                assert_eq!(name, "swarm_dag");
                assert!(reason.contains("no enabled strategy"), "{reason}");
            }
            other => panic!("expected NotRegistered, got {other}"),
