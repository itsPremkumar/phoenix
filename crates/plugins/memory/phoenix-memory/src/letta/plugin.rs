//! Plugin-host lifecycle boundary for the stateful-agent service.
//!
//! `LettaService` remains the implementation authority. This adapter exposes the configured
//! instance to the agent and API layers, reports datastore health and owns registration cleanup;
//! it does not create a second store or database connection.

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde_json::Value;
use std::sync::Arc;

use crate::letta::LettaService;

pub struct LettaPlugin {
    manifest: PluginManifest,
    service: Arc<LettaService>,
}

impl LettaPlugin {
    pub const ID: &'static str = "phoenix.memory.stateful_agent";
    pub const SERVICE: &'static str = "phoenix.letta.service";

    pub fn new(service: LettaService) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "stateful_agent"));
        manifest.capabilities.extend([
            "memory.agent_blocks".into(),
            "memory.memfs".into(),
            "memory.transcript_search".into(),
            "memory.dreaming".into(),
            "subagents.catalog".into(),
            "commands.catalog".into(),
            "mods.catalog".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            service: Arc::new(service),
        }
    }

    pub fn service(&self) -> &Arc<LettaService> {
        &self.service
    }
}

#[async_trait]
impl PhoenixPlugin for LettaPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        match settings {
            Value::Null => Ok(()),
            Value::Object(values) if values.is_empty() => Ok(()),
            Value::Object(_) => Err(
                "stateful-agent settings are supplied by the shared Phoenix configuration".into(),
            ),
            _ => Err("stateful-agent plugin settings must be a JSON object".into()),
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())
    }

    async fn health_check(&self) -> Result<(), String> {
        self.service
            .health_check()
            .await
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    #[tokio::test]
    async fn plugin_mounts_the_existing_stateful_agent_service_and_checks_its_store() {
        let store = crate::letta::LettaStore::open_in_memory().await.unwrap();
        let service = LettaService::new(store);
        let plugin = Arc::new(LettaPlugin::new(service));
        let manifest = plugin.manifest();
        assert_eq!(manifest.category.unwrap().subcategory, "stateful_agent");
        assert!(plugin
            .validate_settings(&Value::Object(Default::default()))
            .is_ok());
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
}
