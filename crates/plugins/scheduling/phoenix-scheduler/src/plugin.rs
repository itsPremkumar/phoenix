//! Lifecycle adapter for the durable scheduler service.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::Scheduler;

/// Hosts the configured scheduler behind its stable plugin service boundary.
pub struct SchedulerPlugin {
    manifest: PluginManifest,
    service: Arc<Scheduler>,
}

impl SchedulerPlugin {
    pub const ID: &'static str = "phoenix.orchestration.scheduler";
    pub const SERVICE: &'static str = "phoenix.scheduler.service";

    pub fn new(service: Arc<Scheduler>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("orchestration", "scheduler"));
        manifest.capabilities.extend([
            "scheduler.durable_jobs".into(),
            "scheduler.at_most_once_dispatch".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &Arc<Scheduler> {
        &self.service
    }
}

#[async_trait]
impl PhoenixPlugin for SchedulerPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|error| error.to_string())
    }
}
