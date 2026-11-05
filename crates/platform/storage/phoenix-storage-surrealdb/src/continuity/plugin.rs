//! Continuity Plugin Lifecycle Registration.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ContinuityPlugin {
    enabled: bool,
}

impl Default for ContinuityPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ContinuityPlugin {
    pub const ID: &'static str = "phoenix.continuity.core";

    pub fn new() -> Self {
        Self { enabled: true }
    }

    fn routes(&self) -> axum::Router {
        crate::continuity::router::create_router(
            std::sync::Arc::new(crate::continuity::IdentityResolver::new()),
            std::sync::Arc::new(crate::continuity::SessionHandoffManager::new()),
            None,
        )
    }
}

#[async_trait]
impl PhoenixPlugin for ContinuityPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("continuity", "context"));
        manifest.capabilities.extend([
            "continuity.identity.resolve".into(),
            "continuity.context.assemble".into(),
            "continuity.session.handoff".into(),
            "continuity.connector.sync".into(),
        ]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route("/api/plugins/phoenix.continuity.core/v1", self.routes())
            .map_err(|error| error.to_string())?;
        tracing::info!("Activated Phoenix Continuity Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
