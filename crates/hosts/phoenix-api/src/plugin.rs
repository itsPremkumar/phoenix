//! Phoenix HTTP API Plugin (`phoenix.api.core`).

use crate::AppState;
use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::Arc;

pub struct ApiPlugin {
    manifest: PluginManifest,
    state: Option<Arc<AppState>>,
}

impl Default for ApiPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiPlugin {
    pub const ID: &'static str = "phoenix.api.core";
    pub const SERVICE: &'static str = "phoenix.api.transport";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("transport", "http"));
        manifest.capabilities.extend([
            "api.http".into(),
            "api.sse".into(),
            "api.routes".into(),
            "api.plugins".into(),
        ]);
        manifest
            .requested_permissions
            .insert("transport.http".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());

        Self {
            manifest,
            state: None,
        }
    }

    pub fn with_state(state: Arc<AppState>) -> Self {
        let mut plugin = Self::new();
        plugin.state = Some(state);
        plugin
    }

    pub fn state(&self) -> Option<&Arc<AppState>> {
        self.state.as_ref()
    }
}

#[async_trait]
impl PhoenixPlugin for ApiPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Phoenix API plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Phoenix API plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
