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

    fn routes(&self) -> axum::Router {
        let intake = crate::concurrency::TaskIntakeQueue::default();
        let scheduler = std::sync::Arc::new(crate::concurrency::DagScheduler::new(intake.clone()));
        let pools = crate::concurrency::WorkerPoolManager::new(
            crate::concurrency::WorkerPoolConfig::default(),
        );
        let backpressure =
            std::sync::Arc::new(crate::concurrency::DynamicBackpressureController::default());
        let leases = std::sync::Arc::new(crate::concurrency::LeaseManager::default());
        crate::concurrency::router::create_router(intake, scheduler, pools, backpressure, leases)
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
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route("/api/plugins/phoenix.concurrency.core/v1", self.routes())
            .map_err(|error| error.to_string())?;
        tracing::info!("Activated Phoenix Concurrency Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
