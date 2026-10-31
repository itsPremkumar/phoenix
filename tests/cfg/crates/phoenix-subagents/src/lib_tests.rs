// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\lib.rs
// original inline module name: tests

    use super::*;

    struct TestExtension {
        kind: SubagentExtensionKind,
        id: String,
        description: String,
    }

    #[async_trait::async_trait]
    impl SubagentExtension for TestExtension {
        fn kind(&self) -> SubagentExtensionKind {
            self.kind
        }

        fn id(&self) -> &str {
            &self.id
        }

        fn description(&self) -> &str {
            &self.description
        }
    }

    struct LifecycleExtension(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    #[async_trait::async_trait]
    impl SubagentExtension for LifecycleExtension {
        fn kind(&self) -> SubagentExtensionKind {
            SubagentExtensionKind::Verifier
        }

        fn id(&self) -> &str {
            "evidence"
        }

        fn description(&self) -> &str {
            "Check the child result against requested evidence."
        }

        async fn activate(&self, _context: phoenix_plugins::PluginContext) -> Result<(), String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        async fn deactivate(&self) -> Result<(), String> {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn registry_keys_contributions_by_kind_and_id_and_prevents_duplicates() {
        let registry = SubagentExtensionRegistry::new();
        let planner: std::sync::Arc<dyn SubagentExtension> = std::sync::Arc::new(TestExtension {
            kind: SubagentExtensionKind::Planner,
            id: "hierarchical".into(),
            description: "Decompose a goal into bounded subtasks.".into(),
        });
        registry.register(planner.clone()).unwrap();
        assert!(registry.get(SubagentExtensionKind::Planner, "hierarchical").is_some());
        assert!(registry
            .register(std::sync::Arc::new(TestExtension {
                kind: SubagentExtensionKind::Planner,
                id: "hierarchical".into(),
                description: "Duplicate planner.".into(),
            }))
            .is_err());
        assert!(registry
            .unregister(SubagentExtensionKind::Planner, "hierarchical", &planner));
        assert!(registry.get(SubagentExtensionKind::Planner, "hierarchical").is_none());
    }

    #[tokio::test]
    async fn extension_plugin_uses_host_registry_and_runs_lifecycle_hooks() {
        let registry = std::sync::Arc::new(SubagentExtensionRegistry::new());
        let lifecycle_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let extension: std::sync::Arc<dyn SubagentExtension> =
            std::sync::Arc::new(LifecycleExtension(lifecycle_count.clone()));
        let plugin = SubagentExtensionPlugin::new(extension).unwrap();
        let mut set = phoenix_plugins::PluginSet::new();
        let service = phoenix_plugins::SharedServicePlugin::new(
            SubagentExtensionPlugin::REGISTRY_PLUGIN,
            "1.0.0",
            "subagents",
            "registry",
            SubagentExtensionPlugin::REGISTRY_SERVICE,
            registry.clone(),
        )
        .unwrap();
        set.register(std::sync::Arc::new(service)).unwrap();
        set.register(std::sync::Arc::new(plugin)).unwrap();
        let mut service_activation = phoenix_plugins::PluginActivation::default();
        service_activation
            .grants
            .insert("services.register".into());
        set.configure(
            SubagentExtensionPlugin::REGISTRY_PLUGIN,
            service_activation,
        )
        .unwrap();
        let mut extension_activation = phoenix_plugins::PluginActivation::default();
        extension_activation
            .accessible_services
            .insert(SubagentExtensionPlugin::REGISTRY_SERVICE.into());
        set.configure(
            "phoenix.subagents.verifier.evidence",
            extension_activation,
        )
        .unwrap();
        let mut host = phoenix_plugins::PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert!(registry
            .get(SubagentExtensionKind::Verifier, "evidence")
            .is_some());
        assert_eq!(lifecycle_count.load(std::sync::atomic::Ordering::SeqCst), 1);
        host.shutdown().await.unwrap();
        assert!(registry
            .get(SubagentExtensionKind::Verifier, "evidence")
            .is_none());
        assert_eq!(lifecycle_count.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
