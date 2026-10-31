// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\bot_modes.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn behavior_mode_plugin_registers_and_unregisters_without_policy_grants() {
        let registry = Arc::new(BotBehaviorModeRegistry::new());
        let mode = Arc::new(
            StaticBotBehaviorMode::new("planning", "Write a checkable plan first.").unwrap(),
        );
        let plugin = BotBehaviorModePlugin::new(mode, registry.clone()).unwrap();
        let manifest = plugin.manifest();
        let plugin_id = manifest.id.clone();
        assert!(manifest.requested_permissions.is_empty());
        let mut set = phoenix_plugins::PluginSet::new();
        let registry_plugin = phoenix_plugins::SharedServicePlugin::new(
            "phoenix.bots.mode_registry",
            "1.0.0",
            "bots",
            "mode_registry",
            "phoenix.bots.mode_registry",
            registry.clone(),
        )
        .unwrap();
        set.register(Arc::new(registry_plugin)).unwrap();
        set.register(Arc::new(plugin)).unwrap();
        let mut registry_activation = phoenix_plugins::PluginActivation::default();
        registry_activation
            .grants
            .insert("services.register".into());
        set.configure("phoenix.bots.mode_registry", registry_activation)
            .unwrap();
        let mut mode_activation = phoenix_plugins::PluginActivation::default();
        mode_activation.settings = serde_json::json!({
            "instruction": "Use the operator-configured planning focus."
        });
        set.configure(&plugin_id, mode_activation).unwrap();

        let mut host = phoenix_plugins::PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert_eq!(
            registry.instruction("planning").as_deref(),
            Some("Use the operator-configured planning focus.")
        );
        assert!(host.statuses()[0].granted_permissions.is_empty());
        host.shutdown().await.unwrap();
        assert!(registry.instruction("planning").is_none());
    }

    #[test]
    fn mode_registry_rejects_duplicate_and_invalid_contributions() {
        let registry = BotBehaviorModeRegistry::new();
        let first = Arc::new(StaticBotBehaviorMode::new("review", "Review evidence.").unwrap());
        registry.register(first.clone()).unwrap();
        assert!(registry
            .register(Arc::new(
                StaticBotBehaviorMode::new("review", "Different behavior.").unwrap()
            ))
            .is_err());
        assert!(StaticBotBehaviorMode::new("Invalid Mode", "Instruction").is_err());
        assert!(StaticBotBehaviorMode::new("empty", " ").is_err());
    }

    #[test]
    fn mode_plugin_settings_are_bounded_and_reject_unknown_fields() {
        let registry = Arc::new(BotBehaviorModeRegistry::new());
        let mode = Arc::new(StaticBotBehaviorMode::new("review", "Review evidence.").unwrap());
        let plugin = BotBehaviorModePlugin::new(mode, registry).unwrap();

        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": "A valid replacement focus."
            }))
            .is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": " ".repeat(MAX_MODE_INSTRUCTION_BYTES + 1)
            }))
            .is_err());
        assert!(plugin
            .validate_settings(&serde_json::json!({
                "instruction": "Review evidence.",
                "permissions": ["tools.register"]
            }))
            .is_err());
    }
