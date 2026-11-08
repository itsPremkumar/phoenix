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
pub mod cost_ledger;
pub mod decision_reuse;
pub mod delegation;
pub mod domain;
pub mod durable_store;
pub mod effects;
pub mod enforce;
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
pub mod project_scope;
pub mod prompts;
pub mod realtime;
pub mod receipts;
pub mod replay;
pub mod retrospective;
pub mod router;
pub mod shadow;
pub mod slots;
pub mod sources;
pub mod stage;
pub mod storage;
pub mod tools;

#[cfg(test)]
mod project_tests;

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
    sources: Vec<engine::source_runner::SourceRegistration>,
    projects: Vec<SuperagentInstance>,
    panel_authorizer: Option<Arc<dyn router::PanelAuthorizer>>,
}

/// Project instances are internal runtime contexts of the same capability,
/// not plugins that activate other plugins or duplicate project ownership.
#[derive(Clone)]
struct SuperagentInstance {
    config: SuperagentConfig,
    coordinator: Arc<SuperagentCoordinator>,
    sources: Vec<engine::source_runner::SourceRegistration>,
}

struct PreparedInstance {
    coordinator: Arc<SuperagentCoordinator>,
    tools: Vec<Arc<dyn phoenix_plugin_sdk::PhoenixTool>>,
    sources: Vec<engine::source_runner::SourceRegistration>,
}

impl SuperagentPlugin {
    pub const ID: &'static str = "phoenix.superagent";

    pub fn new(config: SuperagentConfig, coordinator: Arc<SuperagentCoordinator>) -> Self {
        Self {
            config,
            coordinator,
            sources: Vec::new(),
            projects: Vec::new(),
            panel_authorizer: None,
        }
    }

    pub fn coordinator(&self) -> &Arc<SuperagentCoordinator> {
        &self.coordinator
    }

    pub fn with_panel_authorizer(mut self, authorizer: Arc<dyn router::PanelAuthorizer>) -> Self {
        self.panel_authorizer = Some(authorizer);
        self
    }

    pub fn with_project(
        mut self,
        id: &str,
        config: SuperagentConfig,
        coordinator: Arc<SuperagentCoordinator>,
    ) -> Result<Self, String> {
        config.validate()?;
        let scope = coordinator.repo().scope();
        scope.validate()?;
        if id != scope.project
            || scope.is_legacy_local()
            || self.projects.len() >= 32
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || self
                .projects
                .iter()
                .any(|instance| instance.coordinator.repo().scope().project == id)
            || !Arc::ptr_eq(
                coordinator.repo().engine(),
                self.coordinator.repo().engine(),
            )
        {
            return Err("projects require unique canonical IDs, explicit scopes and the shared primary engine".into());
        }
        self.projects.push(SuperagentInstance {
            config,
            coordinator,
            sources: Vec::new(),
        });
        Ok(self)
    }

    pub fn with_project_source(
        mut self,
        project: &str,
        source: engine::source_runner::SourceRegistration,
    ) -> Result<Self, String> {
        let instance = self
            .projects
            .iter_mut()
            .find(|instance| instance.coordinator.repo().scope().project == project)
            .ok_or_else(|| "source references an unregistered project".to_string())?;
        if instance
            .sources
            .iter()
            .any(|existing| existing.source.id() == source.source.id())
        {
            return Err("duplicate project source instance".into());
        }
        instance.sources.push(source);
        Ok(self)
    }

    fn instances(&self) -> Vec<SuperagentInstance> {
        std::iter::once(SuperagentInstance {
            config: self.config.clone(),
            coordinator: self.coordinator.clone(),
            sources: self.sources.clone(),
        })
        .chain(self.projects.iter().cloned())
        .collect()
    }

    /// Host-supplied transports (webhook/GitLab/GitHub) use the same source
    /// runner as local cron/fs sources. No additional listener or channel is
    /// opened by the plugin, and duplicate source instances are refused.
    pub fn with_source(
        mut self,
        registration: engine::source_runner::SourceRegistration,
    ) -> Result<Self, String> {
        if self
            .sources
            .iter()
            .any(|s| s.source.id() == registration.source.id())
        {
            return Err("duplicate superagent source instance".into());
        }
        self.sources.push(registration);
        Ok(self)
    }
}

impl SuperagentInstance {
    async fn disable_source(
        &self,
        id: &str,
        kind: domain::model::SourceKind,
        config: serde_json::Value,
    ) -> Result<(), String> {
        let previous = self.coordinator.repo().get_source(id).await?;
        self.coordinator
            .repo()
            .upsert_source(&domain::model::Source {
                id: id.into(),
                kind,
                name: id.into(),
                enabled: false,
                config,
                bot_identities: Vec::new(),
                read_cursor: previous.as_ref().and_then(|s| s.read_cursor.clone()),
                created_at: previous
                    .map(|s| s.created_at)
                    .unwrap_or_else(chrono::Utc::now),
                updated_at: chrono::Utc::now(),
            })
            .await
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
        if !self.config.enabled {
            return Ok(());
        }
        self.config.validate()?;
        if !self.projects.is_empty() && self.panel_authorizer.is_none() {
            return Err("multi-project Superagent requires a host panel authorizer".into());
        }
        let mut prepared = Vec::new();
        for instance in self
            .instances()
            .into_iter()
            .filter(|instance| instance.config.enabled)
        {
            let coordinator = instance.coordinator.clone();
            context
                .on_shutdown(async move {
                    coordinator.shutdown_workers().await;
                    Ok(())
                })
                .map_err(|error| error.to_string())?;
            prepared.push(instance.prepare().await?);
        }
        let primary = prepared
            .first()
            .ok_or_else(|| "primary Superagent runtime was not prepared".to_string())?;
        for tool in &primary.tools {
            let mut delegates = Vec::new();
            for instance in prepared.iter().skip(1) {
                let delegate = instance
                    .tools
                    .iter()
                    .find(|delegate| delegate.spec().name == tool.spec().name)
                    .ok_or_else(|| {
                        "project tool catalogs differ from the canonical capability".to_string()
                    })?;
                delegates.push((instance.coordinator.repo().clone(), delegate.clone()));
            }
            context
                .register_tool(Arc::new(tools::scoped::ScopedSuperagentTool::new(
                    tool.clone(),
                    delegates,
                )?))
                .map_err(|error| error.to_string())?;
        }
        let panel = Arc::new(api::routes::SuperagentPanelApi::new(
            self.coordinator.clone(),
        ));
        let surface = match &self.panel_authorizer {
            Some(authorizer) => router::create_router_with_projects(
                panel,
                prepared
                    .iter()
                    .skip(1)
                    .map(|instance| {
                        (
                            instance.coordinator.repo().scope().project.clone(),
                            Arc::new(api::routes::SuperagentPanelApi::new(
                                instance.coordinator.clone(),
                            )),
                        )
                    })
                    .collect(),
                authorizer.clone(),
            )?,
            None => create_superagent_router(panel),
        };
        context
            .register_required_route(format!("/api/plugins/{}/v1", Self::ID), surface)
            .map_err(|error| error.to_string())?;
        // Start sources only after every scope, catalog and required route is
        // ready. Partial activation is unwound by the same host effect journal.
        for instance in prepared {
            instance.start(&context)?;
        }
        info!("Phoenix Superagent Plugin activated successfully.");
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        for instance in self
            .instances()
            .into_iter()
            .filter(|instance| instance.config.enabled)
        {
            if let Some(effects) = instance.coordinator.effects() {
                if effects
                    .health(chrono::Utc::now().timestamp_millis())
                    .await?
                    .iter()
                    .any(|kind| kind.unhealthy)
                {
                    return Err("superagent durable effects have repeated failures".into());
                }
            }
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        for instance in self.instances().into_iter().rev() {
            instance.coordinator.shutdown_workers().await;
        }
        info!("Deactivating Phoenix Superagent Plugin...");
        Ok(())
    }
}

impl SuperagentInstance {
    async fn prepare(&self) -> Result<PreparedInstance, String> {
        self.config.validate()?;

        let mut assembler = prompts::PromptAssembler::new();
        for (key, text) in &self.config.prompt_sections {
            assembler = assembler.with_custom_section(key, text);
        }
        self.coordinator.attach_prompts(assembler)?;
        let capability_guard =
            enforce::CapabilityGuard::new(self.config.policy_max_capabilities.clone());
        let mut tools = Vec::new();
        let mut register_tool =
            |tool: Arc<dyn phoenix_plugin_sdk::PhoenixTool>| -> Result<(), String> {
                tools.push(Arc::new(enforce::CapabilityCheckedTool::new(
                    tool,
                    self.coordinator.repo().clone(),
                    self.config.policy_max_capabilities.clone(),
                ))
                    as Arc<dyn phoenix_plugin_sdk::PhoenixTool>);
                Ok(())
            };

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
        register_tool(Arc::new(tools::SuperagentRouteTool::new(
            self.coordinator.clone(),
        )))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerReportTool::new(self.coordinator.clone())
                .with_capabilities(capability_guard.clone()),
        ))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerAttentionTool::new(self.coordinator.clone())
                .with_capabilities(capability_guard.clone()),
        ))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerFollowTool::new(self.coordinator.clone())
                .with_capabilities(capability_guard.clone()),
        ))?;

        // 2b. Durable spine schema (effect queue + outbox receipts), built
        // over the shared engine and attached to the coordinator (set-once,
        // see `SuperagentCoordinator::attach_spine`). From here on the 2s
        // pass cycle drains the real durable queue — no host composition
        // change is required. A host that wired its own spine through
        // `with_effects` / `with_outbox` re-attaching the same engine is a
        // no-op; a genuinely different spine fails activation.
        let spine_store =
            durable_store::DurableStore::new(self.coordinator.repo().engine().clone())
                .for_scope(self.coordinator.repo().scope().clone())?;
        if self.config.auto_schema {
            spine_store
                .apply_schema()
                .await
                .map_err(|e| format!("Superagent durable spine schema failed: {e}"))?;
        }
        let spine_effects = effects::Effects::new(spine_store.clone());
        let spine_outbox = Arc::new(receipts::Outbox::new(spine_store, spine_effects.clone()));
        self.coordinator
            .attach_spine(spine_effects, (*spine_outbox).clone())
            .map_err(|e| format!("Superagent durable spine attach failed: {e}"))?;
        // Recover before source admission starts. Compatibility-only test/host
        // coordinators without a production executor keep their manual assignments.
        if self.coordinator.executor_requires_isolation() {
            self.coordinator.recover_interrupted_assignments().await?;
        }

        // 2c. Assessment context + policy snapshot for the eval tool family.
        // The snapshot is the safe default (no enabled rules) until the
        // policy table wave provides the live seal.
        let read_model = Arc::new(tools::EngineEvalReadModel::new(
            self.coordinator.repo().clone(),
        ));
        let policy_snapshot = Arc::new(policy::PolicySnapshot::default());

        register_tool(Arc::new(
            tools::SuperagentEvalTool::new(read_model.clone(), policy_snapshot.clone())
                .with_policy_repository(self.coordinator.repo().clone()),
        ))?;
        register_tool(Arc::new(tools::SuperagentEvalReadTool::new(
            read_model.clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentEvalDecideTool::new(
            read_model.clone(),
            self.coordinator.clone(),
            policy_snapshot.clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentTicketRetryTool::new(
            self.coordinator.repo().clone(),
            self.coordinator.clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentTicketStatusTool::new(
            self.coordinator.repo().clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentTicketNoteTool::new(
            self.coordinator.repo().clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentTriggerRequeueTool::new(
            read_model.clone(),
            self.coordinator.repo().clone(),
        )))?;
        register_tool(Arc::new(tools::SuperagentReplyTool::new(
            self.coordinator.repo().clone(),
            Some(spine_outbox.clone()),
        )))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerAckTool::new(
                self.coordinator.repo().clone(),
                self.coordinator.clone(),
            )
            .with_capabilities(capability_guard.clone()),
        ))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerHandbackTool::new(
                self.coordinator.repo().clone(),
                self.coordinator.clone(),
            )
            .with_capabilities(capability_guard.clone()),
        ))?;
        register_tool(Arc::new(
            tools::SuperagentWorkerUnrelatedTool::new(self.coordinator.repo().clone())
                .with_capabilities(capability_guard.clone()),
        ))?;

        let mut sources = self.sources.clone();
        for (id, cfg) in &self.config.cron_sources {
            if !cfg.enabled {
                self.disable_source(
                    id,
                    domain::model::SourceKind::Cron,
                    serde_json::to_value(cfg).map_err(|e| e.to_string())?,
                )
                .await?;
                continue;
            }
            match engine::cron_source::CronSource::new(id, cfg.clone()).and_then(|source| {
                engine::source_runner::SourceRegistration::new(
                    Arc::new(source),
                    domain::model::SourceKind::Cron,
                    serde_json::to_value(cfg).map_err(|e| e.to_string())?,
                    2,
                )
            }) {
                Ok(source) => sources.push(source),
                Err(_) => {
                    tracing::warn!(%id, "invalid cron source disabled");
                    self.disable_source(
                        id,
                        domain::model::SourceKind::Cron,
                        serde_json::to_value(cfg).map_err(|e| e.to_string())?,
                    )
                    .await?;
                }
            }
        }
        for (id, cfg) in &self.config.fs_watch_sources {
            let build = || -> Result<engine::source_runner::SourceRegistration, String> {
                use std::path::Component;
                let directory = std::path::Path::new(&cfg.directory);
                if directory.components().any(|c| {
                    matches!(
                        c,
                        Component::ParentDir | Component::RootDir | Component::Prefix(_)
                    )
                }) {
                    return Err(
                        "watch directory must remain inside the host-approved repository".into(),
                    );
                }
                let root = self
                    .coordinator
                    .worktree()
                    .repo_root()
                    .canonicalize()
                    .map_err(|e| e.to_string())?;
                let watch_root = root
                    .join(directory)
                    .canonicalize()
                    .map_err(|e| e.to_string())?;
                if !watch_root.starts_with(&root) {
                    return Err("watch directory escaped the repository".into());
                }
                let source = engine::fs_watch_source::FsWatchSource::new(
                    id,
                    Arc::new(engine::fs_watch_source::LocalFsSnapshotter::new(
                        &watch_root,
                    )),
                    cfg.watch.clone(),
                )?
                .with_snapshot_identity(&watch_root.to_string_lossy());
                engine::source_runner::SourceRegistration::new(
                    Arc::new(source),
                    domain::model::SourceKind::FsWatch,
                    serde_json::to_value(&cfg.watch).map_err(|e| e.to_string())?,
                    2,
                )
            };
            match build() {
                Ok(source) if cfg.watch.enabled => sources.push(source),
                _ => {
                    tracing::warn!(%id, "disabled or invalid filesystem source is not polled");
                    self.disable_source(
                        id,
                        domain::model::SourceKind::FsWatch,
                        serde_json::to_value(cfg).map_err(|e| e.to_string())?,
                    )
                    .await?;
                }
            }
        }
        let mut source_ids = std::collections::HashSet::new();
        for source in &sources {
            if !source_ids.insert(source.source.id()) {
                return Err("duplicate superagent source instance".into());
            }
            source.initialize(&self.coordinator).await?;
        }

        Ok(PreparedInstance {
            coordinator: self.coordinator.clone(),
            tools,
            sources,
        })
    }
}

impl PreparedInstance {
    fn start(self, context: &PluginContext) -> Result<(), String> {
        for source in self.sources {
            let coordinator = self.coordinator.clone();
            let cancel = context.cancellation();
            context.spawn_task(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(source.poll_seconds));
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = interval.tick() => {
                            tokio::select! {
                                _ = cancel.cancelled() => break,
                                result = source.run_once(&coordinator) => {
                                    if result.is_err() { tracing::warn!(source_id = source.source.id(), "source pass failed; durable cursor retained"); }
                                }
                            }
                        }
                    }
                }
            }).map_err(|e| format!("failed to supervise source task: {e}"))?;
        }

        // 4. Spawn Background Passes Loop (fallback tick: 2s while the
        // realtime watcher is not live, 30s once LIVE SELECT push is up)
        let coord = self.coordinator.clone();
        let cancel = context.cancellation();
        let cancel_watcher = cancel.clone();
        context
            .spawn_task(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(
                    coord.pass_interval_secs(),
                ));
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            coord.shutdown_workers().await;
                            info!("Superagent pass cycle stopped via cancellation token.");
                            break;
                        }
                        _ = interval.tick() => {
                            coord.run_pass_cycle().await;
                            let next = std::time::Duration::from_secs(coord.pass_interval_secs());
                            if interval.period() != next {
                                interval = tokio::time::interval(next);
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn superagent background passes task: {e}"))?;

        // 5. Realtime watcher (U3): LIVE SELECT push wakes the pass; the loop
        //    above is the fallback when the watcher cannot subscribe.
        let coord_wake = self.coordinator.clone();
        let watcher = crate::realtime::RealtimeWatcher::new(self.coordinator.engine().db().clone())
            .in_workspace(self.coordinator.repo().scope().workspace.clone())
            .with_live_flag(self.coordinator.realtime_live_flag())
            .on_change(std::sync::Arc::new(move || coord_wake.request_pass()));
        context
            .spawn_task(async move {
                if let Err(error) = watcher.run_until(cancel_watcher).await {
                    tracing::warn!(
                        %error,
                        "superagent realtime watcher could not subscribe; the pass loop keeps its fallback tick"
                    );
                }
            })
            .map_err(|e| format!("Failed to spawn superagent realtime watcher task: {e}"))?;

        Ok(())
    }
}
