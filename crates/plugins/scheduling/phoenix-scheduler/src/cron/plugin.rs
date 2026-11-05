//! Phoenix Cron Scheduler Plugin (`phoenix.cron`).

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

pub struct CronPlugin {
    manifest: PluginManifest,
}

impl Default for CronPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl CronPlugin {
    pub const ID: &'static str = "phoenix.cron";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("tools", "cron"));
        manifest
            .capabilities
            .extend(["cron.manage".into(), "cron.evaluate".into()]);
        manifest
            .requested_permissions
            .insert("tools.register".into());

        Self { manifest }
    }
}

#[async_trait]
impl PhoenixPlugin for CronPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Cron plugin activated");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "Cron plugin deactivated");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
