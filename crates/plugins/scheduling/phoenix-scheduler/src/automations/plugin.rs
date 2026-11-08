//! Automation Plugin implementation.

use crate::automations::service::AutomationService;
use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::Arc;

pub struct AutomationPlugin {
    manifest: PluginManifest,
    service: Arc<AutomationService>,
}

impl AutomationPlugin {
    pub const ID: &'static str = "phoenix.automation.core";
    pub const SERVICE: &'static str = "phoenix.automation.service";

    pub fn new(service: Arc<AutomationService>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("automation", "scheduler"));
        manifest.capabilities.extend([
            "automation.scheduler".into(),
            "automation.cron".into(),
            "automation.job_store".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &Arc<AutomationService> {
        &self.service
    }
}

#[async_trait]
impl PhoenixPlugin for AutomationPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(Self::SERVICE, self.service.clone())
            .map_err(|e| e.to_string())?;
        context
            .register_required_route(
                "/api/plugins/phoenix.automation.core/v1",
                crate::automations::router::create_router(self.service.clone()),
            )
            .map_err(|e| e.to_string())
    }
}
