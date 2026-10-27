//! Plugin-host boundary for Phoenix's cognition superstructure.
//!
//! The cognition modules remain one coherent service over the shared SurrealDB engine.
//! The plugin exposes that service to the runtime; it does not open another database or
//! create a parallel memory authority.

use async_trait::async_trait;
use serde_json::Value;

use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::CognitionService;

pub struct CognitionPlugin {
    manifest: PluginManifest,
    service: CognitionService,
}

impl CognitionPlugin {
    pub const ID: &'static str = "phoenix.memory.cognition";
    pub const SERVICE: &'static str = "phoenix.cognition.service";

    pub fn new(service: CognitionService) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "cognition"));
        manifest.capabilities.extend([
            "memory.knowledge_graph".into(),
            "memory.hippocampal_retrieval".into(),
            "memory.reflection".into(),
            "memory.forgetting".into(),
            "memory.retrieval_bandit".into(),
            "memory.affect".into(),
            "memory.metamemory".into(),
            "memory.prospective_cues".into(),
            "memory.shared_blackboard".into(),
            "memory.working_set".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &CognitionService {
        &self.service
    }
}

#[async_trait]
impl PhoenixPlugin for CognitionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        match settings {
            Value::Null => Ok(()),
            Value::Object(values) if values.is_empty() => Ok(()),
            Value::Object(_) => {
                Err("cognition settings are supplied by the shared Phoenix configuration".into())
            }
            _ => Err("cognition plugin settings must be a JSON object".into()),
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, std::sync::Arc::new(self.service.clone()))
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn mounts_the_cognition_service_without_opening_a_second_engine() {
        let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
            .await
            .unwrap();
        let service = CognitionService::new(
            engine.clone(),
            phoenix_config::CognitionConfig::default(),
            crate::OwnerScope {
                owner_id: "owner-a".into(),
                scope: "workspace".into(),
            },
            "agent-a",
        );
        let plugin = Arc::new(CognitionPlugin::new(service));
        let mut plugins = PluginSet::new();
        plugins.register(plugin).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        plugins.configure(CognitionPlugin::ID, activation).unwrap();

        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();
        let hosted = host
            .service::<CognitionService>(CognitionPlugin::SERVICE)
            .unwrap();
        assert!(hosted.config().enabled);
        assert_eq!(hosted.repo().engine().namespace(), engine.namespace());
        host.shutdown().await.unwrap();
    }
}
