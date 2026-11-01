//! Proactive Plugin Lifecycle Registration.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ProactivePlugin {
    enabled: bool,
}

impl Default for ProactivePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ProactivePlugin {
    pub const ID: &'static str = "phoenix.proactive.core";

    pub fn new() -> Self {
        Self { enabled: true }
    }
}

#[async_trait]
impl PhoenixPlugin for ProactivePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("proactive", "mandates"));
        manifest.capabilities.extend([
            "proactive.watch".into(),
            "proactive.mandate.eval".into(),
            "proactive.inbox.manage".into(),
            "proactive.changefeed.consume".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!("Activated Phoenix Proactive Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
