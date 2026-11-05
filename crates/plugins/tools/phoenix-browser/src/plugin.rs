//! Browser Plugin implementation.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct BrowserPlugin {
    manifest: PluginManifest,
}

impl Default for BrowserPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserPlugin {
    pub const ID: &'static str = "phoenix.browser.core";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("browser", "automation"));
        manifest.capabilities.extend([
            "browser.cdp".into(),
            "browser.navigation".into(),
            "browser.screenshot".into(),
            "browser.interaction".into(),
        ]);
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for BrowserPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_route(
                "/api/plugins/phoenix.browser.core/v1",
                crate::router::create_router(),
            )
            .map_err(|error| error.to_string())
    }
}
