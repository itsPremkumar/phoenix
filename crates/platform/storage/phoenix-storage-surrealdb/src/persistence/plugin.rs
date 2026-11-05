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

    fn routes(&self) -> axum::Router {
        crate::persistence::router::create_router(
            std::sync::Arc::new(crate::persistence::CheckpointStore::new()),
            std::sync::Arc::new(crate::persistence::ExecutionJournal::new()),
            std::sync::Arc::new(crate::persistence::IdempotencyLedger::new()),
            std::sync::Arc::new(crate::persistence::ServiceSupervisor::default()),
        )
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
            .requested_permissions
            .insert("routes.register".into());
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_required_route("/api/plugins/phoenix.persistence.core/v1", self.routes())
            .map_err(|error| error.to_string())?;
        tracing::info!("Activated Phoenix Persistence Plugin ({})", Self::ID);
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        Ok(())
    }
}
