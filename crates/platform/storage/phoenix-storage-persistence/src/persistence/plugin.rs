use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_surreal_engine::SurrealEngine;
use std::sync::Arc;

use crate::persistence::{
    checkpoint::CheckpointStore, idempotency::IdempotencyLedger, journal::ExecutionJournal,
    router, supervisor::ServiceSupervisor,
};

#[derive(Debug)]
pub struct PersistencePlugin {
    enabled: bool,
    checkpoints: Arc<CheckpointStore>,
    journal: Arc<ExecutionJournal>,
    idempotency: Arc<IdempotencyLedger>,
    supervisor: Arc<ServiceSupervisor>,
}

impl Default for PersistencePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl PersistencePlugin {
    pub const ID: &'static str = "phoenix.persistence.core";

    #[must_use]
    pub fn new() -> Self {
        Self {
            enabled: true,
            checkpoints: Arc::new(CheckpointStore::new()),
            journal: Arc::new(ExecutionJournal::new()),
            idempotency: Arc::new(IdempotencyLedger::new()),
            supervisor: Arc::new(ServiceSupervisor::default()),
        }
    }

    /// Durable construction. The three stores write to `SurrealDB` and hydrate
    /// their in-memory projections from it on activation.
    pub fn with_engine(engine: SurrealEngine, owner_id: impl Into<String>) -> Self {
        let owner_id = owner_id.into();
        Self {
            enabled: true,
            checkpoints: Arc::new(CheckpointStore::with_engine(
                engine.clone(),
                owner_id.clone(),
            )),
            journal: Arc::new(ExecutionJournal::with_engine(
                engine.clone(),
                owner_id.clone(),
            )),
            idempotency: Arc::new(IdempotencyLedger::with_engine(engine, owner_id)),
            supervisor: Arc::new(ServiceSupervisor::default()),
        }
    }

    fn routes(&self) -> axum::Router {
        router::create_router(
            self.checkpoints.clone(),
            self.journal.clone(),
            self.idempotency.clone(),
            self.supervisor.clone(),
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
        if !self.enabled {
            return Ok(());
        }
        // Startup hydration: durable rows are the source of truth, the
        // in-memory maps are projections. A failure is loud — continuing with
        // an empty projection would re-run side effects after a restart.
        self.checkpoints
            .load()
            .await
            .map_err(|error| format!("persistence checkpoint load failed: {error}"))?;
        self.journal
            .load()
            .await
            .map_err(|error| format!("persistence journal load failed: {error}"))?;
        self.idempotency
            .load()
            .await
            .map_err(|error| format!("persistence idempotency load failed: {error}"))?;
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
