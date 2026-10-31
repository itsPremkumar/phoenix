// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\setup.rs
// original inline module name: tests

    use super::*;
    use phoenix_execpolicy::{Decision, NetworkRuleProtocol};

    #[test]
    fn linked_and_process_plugin_identities_must_be_globally_unique() {
        let status = |id: &str| phoenix_plugins::PluginStatus {
            id: id.into(),
            version: "1.0.0".into(),
            category: None,
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            requested_permissions: Vec::new(),
            granted_permissions: Vec::new(),
            state: phoenix_plugins::PluginState::Active,
            failure_reason: None,
        };

        assert!(validate_plugin_identities(&[status("phoenix.tools.a")]).is_ok());
        let error = validate_plugin_identities(&[
            status("phoenix.tools.shared"),
            status("phoenix.tools.shared"),
        ])
        .unwrap_err();
        assert!(error.contains("registered by more than one runtime"));
    }

    #[test]
    fn built_in_tool_bundles_default_on_but_respect_explicit_disable() {
        let directory = tempfile::tempdir().unwrap();
        let store = phoenix_storage::Store::new(&directory.path().join("plugins.db")).unwrap();
        let plugin = phoenix_tools::ToolBundlePlugin::new(
            phoenix_tools::WorkforceMessagingTool::ID,
            "workforce",
            "messaging",
            vec![Arc::new(phoenix_tools::WorkforceMessagingTool::new(
                store.clone(),
            ))],
        )
        .unwrap();
        let id = phoenix_plugins::PhoenixPlugin::manifest(&plugin).id;
        let mut plugins = phoenix_plugins::PluginSet::new();
        let mut configuration = std::collections::BTreeMap::new();
        let mut disabled = phoenix_plugins::PluginActivation::default();
        disabled.enabled = false;
        configuration.insert(id.clone(), disabled);

        add_builtin_tool_plugin(&mut plugins, &mut configuration, plugin).unwrap();
        assert!(!configuration[&id].enabled);

        let mut default_plugins = phoenix_plugins::PluginSet::new();
        let mut default_configuration = std::collections::BTreeMap::new();
        let default_plugin = phoenix_tools::ToolBundlePlugin::new(
            phoenix_tools::WorkforceMessagingTool::ID,
            "workforce",
            "messaging",
            vec![Arc::new(phoenix_tools::WorkforceMessagingTool::new(store))],
        )
        .unwrap();
        let default_id = phoenix_plugins::PhoenixPlugin::manifest(&default_plugin).id;
        add_builtin_tool_plugin(
            &mut default_plugins,
            &mut default_configuration,
            default_plugin,
        )
        .unwrap();
        assert!(default_configuration[&default_id].enabled);
    }

    #[test]
    fn a_network_rule_allowance_reaches_the_proxy_allowlist() {
        let mut policy = phoenix_execpolicy::Policy::empty();
        policy
            .add_network_rule(
                "allowed.example",
                NetworkRuleProtocol::Https,
                Decision::Allow,
                None,
            )
            .unwrap();
        let (allowed, denied) = merge_network_hosts(&["configured.example".to_string()], &policy);
        assert!(allowed.contains(&"configured.example".to_string()));
        assert!(allowed.contains(&"allowed.example".to_string()));
        assert!(denied.is_empty());
    }

    #[test]
    fn a_network_rule_denial_reaches_the_proxy_denylist_and_beats_the_allowlist() {
        let mut policy = phoenix_execpolicy::Policy::empty();
        policy
            .add_network_rule(
                "blocked.example",
                NetworkRuleProtocol::Https,
                Decision::Forbidden,
                None,
            )
            .unwrap();
        // The host is also on the configured allowlist: the denial must win.
        let (allowed, denied) = merge_network_hosts(&["blocked.example".to_string()], &policy);
        assert!(!allowed.contains(&"blocked.example".to_string()));
        assert_eq!(denied, vec!["blocked.example".to_string()]);
    }
