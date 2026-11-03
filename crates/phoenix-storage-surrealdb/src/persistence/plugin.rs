//! Persistence Plugin Lifecycle Registration.

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct PersistencePlugin {
    enabled: bool,
}

impl Default for PersistencePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PersistencePlugin {
    pub const ID: &'static str = "phoenix.persistence.core";

    pub fn new() -> Self {
        Self { enabled: true }
    }
}

#[async_trait]
impl PhoenixPlugin for PersistencePlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("persistence", "recovery"));
        manifest.capabilities.extend([
            "persistence.checkpoint".into(),
            "persistence.journal".into(),
            "persistence.idempotency".into(),
            "persistence.recover".into(),
            "persistence.supervise".into(),
        ]);
        manifest
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!("Activated Phoenix Persistence Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
