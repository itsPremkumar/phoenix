//! Lifecycle owner for the canonical `goals.core` service.

use std::sync::Arc;

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::service::{RepositoryGoalsService, GOALS_SERVICE};

/// Registers the canonical `goals.core` service implementation with the host.
///
/// There is exactly one provider for the `goals.core` seam. The plugin owns no durable
/// state of its own: it delegates to the repositories the host already opened, so a
/// composition without this plugin simply has no goals service and consumers surface
/// that as an explicit degraded state rather than a silent fallback. The concrete
/// provider type is registered (the kernel's service registry is sized), while consumers
/// program against the [`crate::service::GoalsService`] trait it implements.
pub struct GoalsPlugin {
    manifest: PluginManifest,
    service: Arc<RepositoryGoalsService>,
}

impl GoalsPlugin {
    pub const ID: &'static str = "phoenix.goals.core";

    pub fn new(service: Arc<RepositoryGoalsService>) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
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
        Ok(())
    }
}
