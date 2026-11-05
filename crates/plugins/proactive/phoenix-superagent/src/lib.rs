//! Phoenix Superagent Plugin.
#![allow(unused_imports, dead_code)]
//!
//! A proactive autonomous engineering superagent implementing the full
//! DeepSeek Superagent paradigm with SurrealDB multi-model persistence.

pub mod a2a;
pub mod api;
pub mod autopilot;
pub mod autopilot_routes;
pub mod config;
pub mod domain;
pub mod durable_store;
pub mod effects;
pub mod engine;
pub mod evolution;
pub mod gate;
pub mod graph;
pub mod ids;
pub mod integrations;
pub mod mandate;
pub mod memory;
pub mod outbox;
pub mod plugins;
pub mod policy;
pub mod prompts;
pub mod receipts;
pub mod router;
pub mod shadow;
pub mod slots;
pub mod sources;
pub mod stage;
pub mod storage;
pub mod tools;

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use std::sync::Arc;
use tracing::info;

pub use config::SuperagentConfig;
pub use engine::SuperagentCoordinator;
pub use router::create_router as create_superagent_router;
pub use storage::SuperagentRepository;

/// The Phoenix Superagent Plugin instance.
pub struct SuperagentPlugin {
    config: SuperagentConfig,
    coordinator: Arc<SuperagentCoordinator>,
}

impl SuperagentPlugin {
    pub const ID: &'static str = "phoenix.superagent";

    pub fn new(config: SuperagentConfig, coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            config,
            coordinator,
        }
    }

    pub fn coordinator(&self) -> &Arc<SuperagentCoordinator> {
        &self.coordinator
    }
}

#[async_trait]
impl PhoenixPlugin for SuperagentPlugin {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(Self::ID, "1.0.0");
        manifest.category = Some(PluginCategory::new("orchestration", "superagent"));
        manifest.capabilities = vec![
            "orchestration.superagent".into(),
            "proactive.autonomous".into(),
            "git.worktree.isolation".into(),
        ];
        manifest.requested_permissions.extend([
            "tools.register".into(),
            "tasks.spawn".into(),
            "routes.register".into(),
        ]);
        manifest
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        info!("Activating Phoenix Superagent Plugin...");

        // 1. Initialize SurrealDB Schema
        if self.config.auto_schema {
            self.coordinator
                .repo()
                .initialize_schema()
                .await
                .map_err(|e| format!("Superagent schema initialization failed: {e}"))?;
            info!("SurrealDB superagent schema initialized successfully.");
        }

        // 2. Register Router & Worker Tools (if granted permission)
        let _ = context.register_tool(Arc::new(tools::SuperagentRouteTool::new(
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerReportTool::new(
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerAttentionTool::new(
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerFollowTool::new(
            self.coordinator.clone(),
        )));

        // 3. Contribute the panel's HTTP surface through the `api.routes` seam. The surface is
        // plugin-owned and required: the API host mounts this contribution behind its shared
        // auth and request-bounds policy, and a host that cannot mount it fails this activation
        // instead of reporting a surfaceless panel.
        context
            .register_required_route(
                format!("/api/plugins/{}/v1", Self::ID),
                create_superagent_router(Arc::new(api::routes::SuperagentPanelApi::new(
                    self.coordinator.clone(),
                ))),
            )
            .map_err(|error| error.to_string())?;

        // 4. Spawn Background Passes Loop (2-second cycle)
        let coord = self.coordinator.clone();
        let cancel = context.cancellation();
        context
            .spawn_task(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            info!("Superagent pass cycle stopped via cancellation token.");
                            break;
                        }
                        _ = interval.tick() => {
                            coord.run_pass_cycle().await;
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn superagent background passes task: {e}"))?;

        info!("Phoenix Superagent Plugin activated successfully.");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        let (active_workers, active_humans) = self.coordinator.slots().active_count().await;
        info!(active_workers, active_humans, "Superagent health check OK");
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        info!("Deactivating Phoenix Superagent Plugin...");
        Ok(())
    }
}
