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
pub mod replay;
pub mod receipts;
pub mod retrospective;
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

        // 2b. Durable spine schema (effect queue + outbox receipts), built
        // over the shared engine and attached to the coordinator (set-once,
        // see `SuperagentCoordinator::attach_spine`). From here on the 2s
        // pass cycle drains the real durable queue — no host composition
        // change is required. A host that wired its own spine through
        // `with_effects` / `with_outbox` re-attaching the same engine is a
        // no-op; a genuinely different spine fails activation.
        let spine_store = durable_store::DurableStore::new(
            self.coordinator.repo().engine().clone(),
        );
        if self.config.auto_schema {
            spine_store
                .apply_schema()
                .await
                .map_err(|e| format!("Superagent durable spine schema failed: {e}"))?;
        }
        let spine_effects = effects::Effects::new(spine_store.clone());
        let spine_outbox = Arc::new(receipts::Outbox::new(
            spine_store,
            spine_effects.clone(),
        ));
        self.coordinator
            .attach_spine(spine_effects, (*spine_outbox).clone())
            .map_err(|e| format!("Superagent durable spine attach failed: {e}"))?;

        // 2c. Assessment context + policy snapshot for the eval tool family.
        // The snapshot is the safe default (no enabled rules) until the
        // policy table wave provides the live seal.
        let read_model = Arc::new(tools::EngineEvalReadModel::new(
            self.coordinator.repo().clone(),
        ));
        let policy_snapshot = Arc::new(policy::PolicySnapshot::default());

        let _ = context.register_tool(Arc::new(tools::SuperagentEvalTool::new(
            read_model.clone(),
            policy_snapshot.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentEvalReadTool::new(
            read_model.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentEvalDecideTool::new(
            read_model.clone(),
            self.coordinator.clone(),
            policy_snapshot.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentTicketRetryTool::new(
            self.coordinator.repo().clone(),
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentTicketStatusTool::new(
            self.coordinator.repo().clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentTicketNoteTool::new(
            self.coordinator.repo().clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentTriggerRequeueTool::new(
            read_model.clone(),
            self.coordinator.repo().clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentReplyTool::new(
            self.coordinator.repo().clone(),
            Some(spine_outbox.clone()),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerAckTool::new(
            self.coordinator.repo().clone(),
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerHandbackTool::new(
            self.coordinator.repo().clone(),
            self.coordinator.clone(),
        )));
        let _ = context.register_tool(Arc::new(tools::SuperagentWorkerUnrelatedTool::new(
            self.coordinator.repo().clone(),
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
