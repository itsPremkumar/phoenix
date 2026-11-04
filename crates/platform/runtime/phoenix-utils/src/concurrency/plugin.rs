//! Concurrency Plugin Lifecycle Registration.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct ConcurrencyPlugin {
    enabled: bool,
}

impl Default for ConcurrencyPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ConcurrencyPlugin {
    pub const ID: &'static str = "phoenix.concurrency.core";

    pub fn new() -> Self {
        Self { enabled: true }
    }
}

#[async_trait]
impl PhoenixPlugin for ConcurrencyPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("concurrency", "scheduling"));
        manifest.capabilities.extend([
            "concurrency.schedule".into(),
            "concurrency.worker.pool".into(),
            "concurrency.lease.manage".into(),
            "concurrency.resource.backpressure".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!("Activated Phoenix Concurrency Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
