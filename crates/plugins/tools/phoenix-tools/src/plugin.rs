//! Tools & MCP Plugin implementation.

use std::sync::Arc;
use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use crate::ToolRegistry;

pub struct ToolsPlugin {
    manifest: PluginManifest,
    registry: Arc<ToolRegistry>,
}

impl ToolsPlugin {
    pub const ID: &'static str = "phoenix.tools.core";
    pub const SERVICE: &'static str = "phoenix.tools.registry";

    pub fn new(registry: Arc<ToolRegistry>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("tools", "runtime"));
        manifest.capabilities.extend([
            "tools.registry".into(),
            "tools.execution".into(),
            "tools.permissions".into(),
            "tools.mcp".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, registry }
    }

    pub fn registry(&self) -> &Arc<ToolRegistry> {
        &self.registry
    }
}

#[async_trait]
impl PhoenixPlugin for ToolsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, self.registry.clone())
            .map_err(|e| e.to_string())?;
        context
            .register_required_route(
                "/api/plugins/phoenix.tools.core/v1",
                crate::router::create_router(self.registry.clone()),
            )
            .map_err(|e| e.to_string())
    }
}
