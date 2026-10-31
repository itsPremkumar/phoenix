// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-graphrag\src\plugin.rs
// original inline module name: tests

    use std::collections::{BTreeMap, BTreeSet};

    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn graph_engine_is_exposed_through_the_plugin_lifecycle() {
        let engine = GraphEngine::open_in_memory().await.unwrap();
        let plugin = Arc::new(GraphPlugin::new(engine));
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, GraphPlugin::ID);
        assert_eq!(
            manifest.category,
            Some(PluginCategory::new("knowledge", "graph"))
        );

        let mut set = PluginSet::new();
        set.register(plugin.clone()).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants = BTreeSet::from(["services.register".to_string()]);
        set.configure(GraphPlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        set.mount_with_config(&mut host, &BTreeMap::new())
            .await
            .unwrap();

        let hosted = host.service::<GraphEngine>(GraphPlugin::SERVICE).unwrap();
        assert!(std::ptr::eq(
            hosted.as_ref(),
            plugin.engine.as_ref().unwrap().as_ref()
        ));
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn graph_plugin_health_pings_its_repository() {
        let engine = GraphEngine::open_in_memory().await.unwrap();
        let plugin = GraphPlugin::new(engine);
        plugin.health_check().await.unwrap();
    }

    #[tokio::test]
    async fn explicitly_disabled_graph_plugin_needs_no_datastore() {
        let plugin = Arc::new(GraphPlugin::disabled());
        let mut set = PluginSet::new();
        set.register(plugin).unwrap();
        let mut activation = PluginActivation::default();
        activation.enabled = false;
        set.configure(GraphPlugin::ID, activation).unwrap();

        let mut host = PluginHost::new();
        set.mount_with_config(&mut host, &BTreeMap::new())
            .await
            .unwrap();
        assert_eq!(
            host.statuses()[0].state,
            phoenix_plugins::PluginState::Disabled
        );
        host.shutdown().await.unwrap();
    }
