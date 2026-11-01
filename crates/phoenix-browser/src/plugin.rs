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
        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for BrowserPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        Ok(())
    }
}
