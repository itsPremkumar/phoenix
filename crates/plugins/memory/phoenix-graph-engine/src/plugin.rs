//! Lifecycle-managed knowledge graph capability.
//!
//! The plugin owns no datastore: it publishes the already constructed graph engine, which
//! in turn uses Phoenix's primary SurrealDB handle (or the configured compatibility store).

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::GraphEngine;

pub struct GraphPlugin {
    manifest: PluginManifest,
    engine: Option<Arc<GraphEngine>>,
}

impl GraphPlugin {
    pub const ID: &'static str = "phoenix.graph.engine";
    pub const SERVICE: &'static str = "phoenix.graph.engine.service";

    pub fn new(engine: GraphEngine) -> Self {
        let mut plugin = Self::new_manifest();
        plugin.engine = Some(Arc::new(engine));
        plugin
    }

    /// A manifest-only plugin entry for an explicitly configured but feature-disabled graph.
    /// It can remain visible as disabled in the host inventory without opening a datastore.
    pub fn disabled() -> Self {
        let mut plugin = Self::new_manifest();
        plugin.engine = None;
        plugin
    }

    fn new_manifest() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("knowledge", "graph"));
        manifest.capabilities.extend([
            "knowledge.graph.ingest".into(),
            "knowledge.graph.query".into(),
            "knowledge.graph.analysis".into(),
            "knowledge.graph.got".into(),
            "knowledge.graph.proactive".into(),
            "knowledge.graph.cpm".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self {
            manifest,
            engine: None,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for GraphPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let engine = self.engine.as_ref().ok_or_else(|| {
            "graph plugin is enabled but graph.engine is not configured".to_string()
        })?;
        context
            .register_service(Self::SERVICE, engine.clone())
            .map_err(|error| error.to_string())?;

        // The graph panel's HTTP surface is plugin-owned and required: the API host mounts this
        // contribution behind its shared auth and request-bounds policy, and a host that cannot
        // mount it fails this activation instead of reporting a surfaceless graph. A disabled
        // graph never reaches activation, so it contributes nothing.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                crate::router::create_router(Arc::new(crate::GraphPanelApi::new(engine.clone()))),
            )
            .map_err(|error| error.to_string())?;

        let _ = context.register_tool(Arc::new(crate::tools::GraphQueryTool::new(engine.clone())));
        let _ = context.register_tool(Arc::new(crate::tools::GraphIngestTool::new(engine.clone())));
        let _ = context.register_tool(Arc::new(crate::tools::GraphComputeTool::new()));
        let _ = context.register_tool(Arc::new(crate::tools::GraphOfThoughtsTool::new(
            "global_got",
        )));
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        // Engine construction validates the embedder configuration; the repository ping also
        // catches a datastore that became unavailable after startup.
        self.engine
            .as_ref()
            .ok_or_else(|| "graph engine is not configured".to_string())?
            .repository()
            .health()
            .await
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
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
        activation.grants = BTreeSet::from([
            "services.register".to_string(),
            "routes.register".to_string(),
        ]);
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
        let contribution = host
            .route_contributions()
            .into_iter()
            .find(|route| route.plugin_id() == GraphPlugin::ID)
            .expect("graph plugin contributes its API route surface");
        assert_eq!(
            contribution.namespace(),
            "/api/plugins/phoenix.graph.engine/v1"
        );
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
}
