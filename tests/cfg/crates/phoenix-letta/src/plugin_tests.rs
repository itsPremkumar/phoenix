// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-letta\src\plugin.rs
// original inline module name: tests

    use super::*;
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    #[tokio::test]
    async fn plugin_mounts_the_existing_stateful_agent_service_and_checks_its_store() {
        let store = crate::LettaStore::open_in_memory().await.unwrap();
        let service = LettaService::new(store);
        let plugin = Arc::new(LettaPlugin::new(service));
        let manifest = plugin.manifest();
        assert_eq!(manifest.category.unwrap().subcategory, "stateful_agent");
        assert!(plugin.validate_settings(&Value::Object(Default::default())).is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"database": "another-store"}))
            .is_err());

        let mut plugins = PluginSet::new();
        plugins.register(plugin).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        plugins.configure(LettaPlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();

        host.service::<LettaService>(LettaPlugin::SERVICE)
            .unwrap()
            .health_check()
            .await
            .unwrap();
        host.shutdown().await.unwrap();
    }
