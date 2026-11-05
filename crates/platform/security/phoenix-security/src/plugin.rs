//! Security Plugin implementation.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct SecurityPlugin {
    manifest: PluginManifest,
}

impl Default for SecurityPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityPlugin {
    pub const ID: &'static str = "phoenix.security.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("security", "governance"));
        manifest.capabilities.extend([
            "security.redaction".into(),
            "security.scan".into(),
            "security.ssrf".into(),
            "security.taint".into(),
        ]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for SecurityPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route(
                "/api/plugins/phoenix.security.core/v1",
                crate::router::create_router(),
            )
            .map_err(|error| error.to_string())
    }
}
