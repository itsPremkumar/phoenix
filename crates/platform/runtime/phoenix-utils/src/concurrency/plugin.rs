use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

#[derive(Debug)]
pub struct ConcurrencyPlugin;

impl Default for ConcurrencyPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ConcurrencyPlugin {
    pub const ID: &'static str = "phoenix.concurrency.core";

    #[must_use]
    pub fn new() -> Self {
        Self
    }

    fn routes() -> axum::Router {
        let intake = crate::concurrency::TaskIntakeQueue::default();
        let scheduler = std::sync::Arc::new(crate::concurrency::DagScheduler::new(intake.clone()));
        let pool_config = crate::concurrency::WorkerPoolConfig::default();
        let pools = crate::concurrency::WorkerPoolManager::new(&pool_config);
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
            .register_required_route("/api/plugins/phoenix.concurrency.core/v1", Self::routes())
            .map_err(|error| error.to_string())?;
        tracing::info!("Activated Phoenix Concurrency Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
