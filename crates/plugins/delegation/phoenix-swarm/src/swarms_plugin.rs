//! Lifecycle owner for the multi-agent workflow surface in [`crate::swarms`].

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::swarms::{api::SwarmsApiState, store::SwarmsStore, SwarmContext};

/// Hosts the swarms-rs workflow API as a capability separate from worker leases and messaging.
pub struct SwarmsApiPlugin {
    manifest: PluginManifest,
    state: SwarmsApiState,
}

impl SwarmsApiPlugin {
    pub const ID: &'static str = "phoenix.swarms";
    pub const SERVICE: &'static str = "phoenix.swarms.context";

    pub fn new(context: SwarmContext) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("delegation", "swarms"));
        manifest.capabilities.extend([
            "swarms.agent_registry".into(),
            "swarms.execution".into(),
            "swarms.workflows".into(),
            "swarms.run_history".into(),
            "swarms.memory".into(),
        ]);
        manifest
            .requested_permissions
            .extend(["services.register".into(), "routes.register".into()]);
        Self {
            manifest,
            state: SwarmsApiState::new(context),
        }
    }

    pub fn state(&self) -> &SwarmsApiState {
        &self.state
    }
}

#[async_trait]
impl PhoenixPlugin for SwarmsApiPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let store = self
            .state
            .ctx
            .store
            .as_ref()
            .ok_or_else(|| "the swarms workflow plugin requires a durable store".to_string())?;
        store
            .migrate()
            .await
            .map_err(|error| format!("could not initialize the swarms store: {error}"))?;
        context
            .register_service(Self::SERVICE, Arc::new(self.state.clone()))
            .map_err(|error| error.to_string())?;
        context
            .register_required_route(
                "/api/plugins/phoenix.swarms/v1",
                crate::swarms::api::create_router(self.state.clone()),
            )
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        let store = self
            .state
            .ctx
            .store
            .as_ref()
            .ok_or_else(|| "the swarms workflow plugin has no durable store".to_string())?;
        store
            .list_runs(None, 1)
            .await
            .map(|_| ())
            .map_err(|error| format!("swarms store health probe failed: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarms::{llm::ScriptedLlm, store::MemorySwarmsStore};
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[test]
    fn manifest_owns_the_swarms_api_and_lifecycle_services() {
        let plugin =
            SwarmsApiPlugin::new(SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![]))));
        let manifest = plugin.manifest();
        assert_eq!(manifest.id, SwarmsApiPlugin::ID);
        assert!(manifest.requested_permissions.contains("routes.register"));
        assert!(manifest.requested_permissions.contains("services.register"));
    }

    #[tokio::test]
    async fn plugin_router_uses_relative_paths_for_host_namespace_mounting() {
        let store = Arc::new(MemorySwarmsStore::new());
        let context =
            SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![]))).with_store(store);
        let plugin = SwarmsApiPlugin::new(context);
        let response = crate::swarms::api::create_router(plugin.state().clone())
            .oneshot(
                Request::builder()
                    .uri("/agents")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn activation_registers_the_durable_service_and_plugin_route() {
        let store = Arc::new(MemorySwarmsStore::new());
        let context =
            SwarmContext::new(Arc::new(ScriptedLlm::from_texts(vec![]))).with_store(store);
        let plugin = Arc::new(SwarmsApiPlugin::new(context));
        let activation = phoenix_plugins::PluginActivation {
            grants: ["services.register".into(), "routes.register".into()]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let configuration = [(SwarmsApiPlugin::ID.to_owned(), activation)]
            .into_iter()
            .collect();
        let mut host = phoenix_plugins::PluginHost::new();
        host.mount(vec![plugin], &configuration).await.unwrap();

        assert!(host
            .service::<SwarmsApiState>(SwarmsApiPlugin::SERVICE)
            .is_ok());
        let contributions = host.route_contributions();
        assert_eq!(contributions.len(), 1);
        assert_eq!(contributions[0].plugin_id(), SwarmsApiPlugin::ID);
        assert_eq!(
            contributions[0].namespace(),
            "/api/plugins/phoenix.swarms/v1"
        );

        host.shutdown().await.unwrap();
    }
}
