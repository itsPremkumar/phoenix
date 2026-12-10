use std::sync::Arc;

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::service::{GoalsService, RepositoryGoalsService, GOALS_SERVICE};

pub struct GoalsPlugin {
    manifest: PluginManifest,
    service: Arc<RepositoryGoalsService>,
}

impl GoalsPlugin {
    pub const ID: &'static str = "phoenix.goals.core";

    pub fn new(service: Arc<RepositoryGoalsService>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("goals", "core"));
        manifest.capabilities.extend([
            "goals.lifecycle".into(),
            "goals.planning".into(),
            "goals.loops".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, service }
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for GoalsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(GOALS_SERVICE, Arc::clone(&self.service))
            .map_err(|error| error.to_string())?;
        context
            .register_required_route(
                "/api/plugins/phoenix.goals.core/v1",
                crate::api::create_router(Arc::clone(&self.service)),
            )
            .map_err(|error| error.to_string())?;
        tracing::info!(plugin = Self::ID, "goals core service registered");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        tracing::info!(plugin = Self::ID, "goals core service released");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        // An unconditional Ok made a dead storage backend look healthy to the
        // plugin supervisor. One cheap bounded read is enough to prove the
        // repository is reachable.
        self.service
            .goals(1)
            .await
            .map(|_| ())
            .map_err(|error| format!("goals storage is unavailable: {error}"))
    }
}
