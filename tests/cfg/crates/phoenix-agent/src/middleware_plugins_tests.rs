// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\middleware_plugins.rs
// original inline module name: tests

    use super::*;
    use phoenix_plugins::{PluginActivation, PluginSet};

    #[tokio::test]
    async fn middleware_contributions_are_ordered_and_each_runner_gets_fresh_instances() {
        let registry = Arc::new(AgentMiddlewareRegistry::default());
        let plugins = AgentMiddlewarePlugin::builtin_plugins(registry.clone()).unwrap();
        let mut set = PluginSet::new();
        let mut config = std::collections::BTreeMap::new();
        for plugin in plugins {
            let manifest = plugin.manifest();
            let mut activation = PluginActivation::default();
            activation.accessible_services.insert(AgentMiddlewareRegistry::SERVICE.into());
            if manifest.id.ends_with("loop_detection") {
                activation.settings = serde_json::json!({"window": 4});
            }
            config.insert(manifest.id.clone(), activation);
            set.register(plugin).unwrap();
