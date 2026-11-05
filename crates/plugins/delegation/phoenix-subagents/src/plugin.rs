//! The plugin lifecycle adapters: how the subagent platform mounts as plugins.
//!
//! Three adapters, one pattern each — the same fail-closed register/
//! pointer-equal-unregister discipline the delegation provider plugin uses:
//!
//! - **[`SubagentRuntimePlugin`]** — the platform itself: one plugin that
//!   registers the runtime as a host service (`phoenix.subagents.runtime`) and
//!   contributes the two tools. On deactivate it closes the runtime: live runs
//!   are cancelled, records are sealed, and the tools disappear.
//! - **Preset, role, strategy, planner, verifier and recovery contribution plugins** — third-party contributions: a
//!   plugin wraps its presets/roles/strategies, registers them into the
//!   runtime's registries on activate, and removes exactly its own entries on
//!   deactivate. It can never replace the built-ins (the registries refuse a
//!   duplicate name) and can never evict a later plugin with the same name
//!   (unregister is pointer-equal).
//!
//! Every adapter declares its stable plugin id, category
//! (`subagents/<subcategory>`), capabilities and requested permissions in its
//! manifest; the host's grant machinery does the rest. A plugin cannot grant
//! itself anything.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};

use crate::error::SubagentError;
use crate::executor::SubagentExecutor;
use crate::planner::SubagentPlanner;
use crate::preset::SubagentPresetSpec;
use crate::recovery::SubagentRecovery;
use crate::registry::Named;
use crate::role::RoleSpec;
use crate::runtime::SubagentResultCollector;
use crate::strategy::DelegationStrategy;
use crate::tools::{DelegateTaskTool, ListSubagentsTool};
use crate::verifier::{SubagentVerifier, VerifierChain};
use crate::workflow::WorkflowPattern;
use crate::SubagentRuntime;

#[cfg(feature = "surreal")]
use crate::{store::SubagentRunStore, surreal_store::SurrealSubagentStore};

/// Build a manifest for one subagent plugin.
fn manifest(
    id: String,
    subcategory: &str,
    capabilities: Vec<String>,
    permissions: Vec<&'static str>,
) -> PluginManifest {
    let mut manifest = PluginManifest::new(id, env!("CARGO_PKG_VERSION"));
    manifest.category = Some(PluginCategory::new("subagents", subcategory));
    manifest.capabilities = capabilities;
    manifest.requested_permissions = permissions.into_iter().map(str::to_string).collect();
    manifest
}

/// The platform plugin: runtime service + tools, one lifecycle.
pub struct SubagentRuntimePlugin {
    manifest: PluginManifest,
    runtime: Arc<SubagentRuntime>,
}

impl SubagentRuntimePlugin {
    /// The plugin over one constructed runtime.
    pub fn new(runtime: Arc<SubagentRuntime>) -> Self {
        Self {
            manifest: manifest(
                crate::RUNTIME_PLUGIN_ID.to_string(),
                "runtime",
                vec![
                    "subagent.spawn".into(),
                    "subagent.collect".into(),
                    "subagent.cancel".into(),
                    "subagent.resume".into(),
                    "subagent.recover".into(),
                    "subagent.close".into(),
                ],
                vec!["services.register", "tools.register"],
            ),
            runtime,
        }
    }

    /// The runtime the plugin mounts.
    pub fn runtime(&self) -> &Arc<SubagentRuntime> {
        &self.runtime
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentRuntimePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        // Plugin-owned settings are optional; validate supplied fields against
        // the config the runtime was already built from, so a mismatch is a
        // startup error rather than a silently ignored override.
        if settings.is_null() || settings.as_object().is_some_and(|object| object.is_empty()) {
            return Ok(());
        }
        let parsed: Result<crate::config::SubagentsConfig, _> =
            serde_json::from_value(settings.clone());
        match parsed {
            Ok(config) => {
                config.validate().map_err(|error| error.to_string())?;
                let configured = serde_json::to_value(self.runtime.config())
                    .map_err(|error| format!("cannot inspect runtime settings: {error}"))?;
                let supplied = settings
                    .as_object()
                    .ok_or_else(|| "subagents plugin settings must be a JSON object".to_string())?;
                let configured = configured.as_object().ok_or_else(|| {
                    "the runtime settings did not serialize as a JSON object".to_string()
                })?;
                for (key, value) in supplied {
                    if configured.get(key) != Some(value) {
                        return Err(format!(
                            "subagents plugin setting `{key}` differs from the value used to construct the runtime"
                        ));
                    }
                }
                Ok(())
            }
            Err(error) => Err(format!("invalid subagents settings: {error}")),
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(crate::RUNTIME_SERVICE_NAME, self.runtime.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(DelegateTaskTool::new(self.runtime.clone())))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(Arc::new(ListSubagentsTool::new(self.runtime.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    async fn health_check(&self) -> Result<(), String> {
        let snapshot = self.runtime.snapshot();
        if snapshot.closing {
            return Err("the runtime is closing".into());
        }
        if snapshot.strategies == 0 {
            return Err("no execution strategy is registered; delegation cannot run".into());
        }
        if snapshot.executor.trim().is_empty() {
            return Err("the configured subagent executor has no diagnostic name".into());
        }
        if snapshot.planner.trim().is_empty() {
            return Err("the configured subagent planner has no diagnostic name".into());
        }
        if snapshot.recovery.trim().is_empty() {
            return Err("the configured subagent recovery policy has no diagnostic name".into());
        }
        if snapshot.collector.trim().is_empty() {
            return Err("the configured subagent result collector has no diagnostic name".into());
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        // Seal history: cancel live runs, close their records. The tools and
        // service registrations are removed by the host's rollback.
        self.runtime
            .close(true)
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

/// Typed host service for the shared subagent run store.
#[cfg(feature = "surreal")]
pub struct SubagentRunStoreService(pub Arc<dyn SubagentRunStore>);

/// Typed host service for the same database's durable subagent event journal.
#[cfg(feature = "surreal")]
pub struct SubagentEventSinkService(pub Arc<dyn crate::events::EventSink>);

/// The primary SurrealDB storage contribution for subagent history.
///
/// The caller supplies a store built from Phoenix's already-selected database handle;
/// activation applies its namespaced schema and registers the same instance for consumers.
#[cfg(feature = "surreal")]
pub struct SurrealSubagentStorePlugin {
    manifest: PluginManifest,
    store: Arc<SurrealSubagentStore>,
}

#[cfg(feature = "surreal")]
impl SurrealSubagentStorePlugin {
    pub const ID: &'static str = "phoenix.subagents.storage.surreal";
    pub const SERVICE: &'static str = "phoenix.subagents.run_store";
    pub const EVENT_SERVICE: &'static str = "phoenix.subagents.event_sink";

    pub fn new(store: Arc<SurrealSubagentStore>) -> Self {
        let manifest = manifest(
            Self::ID.into(),
            "storage",
            vec![
                "subagent.run_store".into(),
                "subagent.run_history".into(),
                "subagent.event_journal".into(),
            ],
            vec!["services.register"],
        );
        Self { manifest, store }
    }
}

#[cfg(feature = "surreal")]
#[async_trait]
impl PhoenixPlugin for SurrealSubagentStorePlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        if settings.as_object().is_some_and(|object| object.is_empty()) {
            Ok(())
        } else {
            Err("the primary SurrealDB handle is supplied by the Phoenix host".into())
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        self.store
            .migrate()
            .await
            .map_err(|error| error.to_string())?;
        let store: Arc<dyn SubagentRunStore> = self.store.clone();
        context
            .register_service(Self::SERVICE, Arc::new(SubagentRunStoreService(store)))
            .map_err(|error| error.to_string())?;
        let event_sink: Arc<dyn crate::events::EventSink> = self.store.event_sink();
        context
            .register_service(
                Self::EVENT_SERVICE,
                Arc::new(SubagentEventSinkService(event_sink)),
            )
            .map_err(|error| error.to_string())
    }
}

#[cfg(all(test, feature = "surreal"))]
mod surreal_store_plugin_tests {
    use super::*;
    use crate::{budget::Budget, lineage::Lineage, store::SubagentRunRecord};
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};
    use surrealdb::engine::any::Any;
    use surrealdb::Surreal;

    #[tokio::test]
    async fn activation_migrates_and_exposes_the_shared_primary_run_store() {
        let db: Surreal<Any> = surrealdb::engine::any::connect("memory")
            .await
            .expect("the in-memory SurrealDB engine opens");
        db.use_ns("phoenix")
            .use_db("primary")
            .await
            .expect("the primary database is selected");
        let store = Arc::new(SurrealSubagentStore::from_primary_database(db));
        let mut plugins = PluginSet::new();
        plugins
            .register(Arc::new(SurrealSubagentStorePlugin::new(store)))
            .unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        plugins
            .configure(SurrealSubagentStorePlugin::ID, activation)
            .unwrap();

        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();
        let service = host
            .service::<SubagentRunStoreService>(SurrealSubagentStorePlugin::SERVICE)
            .unwrap();
        let event_sink = host
            .service::<SubagentEventSinkService>(SurrealSubagentStorePlugin::EVENT_SERVICE)
            .unwrap();
        let record = SubagentRunRecord::new(
            &crate::RunId::new(),
            Lineage::root(&crate::RunId::new()),
            "owner-a",
            "persist on primary SurrealDB",
            "delegate",
            Budget::default(),
        );
        service.0.create(record.clone()).await.unwrap();
        assert!(service.0.get(&record.run_id).await.unwrap().is_some());
        event_sink
            .0
            .append(crate::events::SubagentEvent::Created {
                run_id: record.run_id.clone(),
                preset: None,
                role: None,
                strategy: "delegate".into(),
            })
            .await
            .unwrap();
        assert_eq!(event_sink.0.list(&record.run_id).await.unwrap().len(), 1);
        host.shutdown().await.unwrap();
    }
}

/// A third-party preset contribution as a plugin.
pub struct SubagentPresetContributionPlugin {
    manifest: PluginManifest,
    presets: Vec<SubagentPresetSpec>,
    /// The exact instances registered at activate, so deactivate removes
    /// precisely what this plugin installed.
    registered: Vec<Arc<SubagentPresetSpec>>,
    runtime: Arc<SubagentRuntime>,
}

impl SubagentPresetContributionPlugin {
    /// A plugin contributing named presets.
    pub fn new(
        provider_name: impl Into<String>,
        presets: Vec<SubagentPresetSpec>,
        runtime: Arc<SubagentRuntime>,
    ) -> Result<Self, SubagentError> {
        let slug = slugify(&provider_name.into());
        for preset in &presets {
            validate_preset(preset)?;
        }
        let registered = presets
            .iter()
            .map(|preset| Arc::new(preset.clone()))
            .collect();
        Ok(Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.presets.{slug}"),
                "preset",
                vec![format!("subagent.preset.{slug}")],
                vec![],
            ),
            presets,
            registered,
            runtime,
        })
    }

    /// The presets the plugin contributes.
    pub fn presets(&self) -> &[SubagentPresetSpec] {
        &self.presets
    }
}

impl std::fmt::Debug for SubagentPresetContributionPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubagentPresetContributionPlugin")
            .field("id", &self.manifest.id)
            .field(
                "presets",
                &self
                    .presets
                    .iter()
                    .map(|p| p.id.clone())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentPresetContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let registry = self.runtime.presets();
        let mut installed: Vec<Arc<SubagentPresetSpec>> = Vec::new();
        for preset in &self.registered {
            if let Err(error) = registry.register_plugin(preset.clone()) {
                // Activation is atomic from the host's point of view. A later conflict
                // must not leave earlier entries from this contribution installed.
                for registered in installed.into_iter().rev() {
                    registry.unregister_plugin(&registered.id, &registered);
                }
                return Err(error.to_string());
            }
            installed.push(preset.clone());
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        for (index, preset) in self.presets.iter().enumerate() {
            if let Some(registered) = self.registered.get(index) {
                self.runtime
                    .presets()
                    .unregister_plugin(&preset.id, registered);
            }
        }
        Ok(())
    }
}

/// A third-party role contribution as a plugin.
pub struct SubagentRoleContributionPlugin {
    manifest: PluginManifest,
    roles: Vec<RoleSpec>,
    registered: Vec<Arc<RoleSpec>>,
    runtime: Arc<SubagentRuntime>,
}

impl SubagentRoleContributionPlugin {
    /// A plugin contributing named roles.
    pub fn new(
        provider_name: impl Into<String>,
        roles: Vec<RoleSpec>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        let registered = roles.iter().map(|role| Arc::new(role.clone())).collect();
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.roles.{slug}"),
                "role",
                vec![format!("subagent.role.{slug}")],
                vec![],
            ),
            roles,
            registered,
            runtime,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentRoleContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let registry = self.runtime.roles();
        let mut installed: Vec<Arc<RoleSpec>> = Vec::new();
        for role in &self.registered {
            if let Err(error) = registry.register_plugin(role.clone()) {
                for registered in installed.into_iter().rev() {
                    registry.unregister_plugin(&registered.id, &registered);
                }
                return Err(error.to_string());
            }
            installed.push(role.clone());
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        for (index, role) in self.roles.iter().enumerate() {
            if let Some(registered) = self.registered.get(index) {
                self.runtime.roles().unregister_plugin(&role.id, registered);
            }
        }
        Ok(())
    }
}

/// A third-party strategy contribution as a plugin.
pub struct SubagentStrategyContributionPlugin {
    manifest: PluginManifest,
    strategies: Vec<Arc<Box<dyn DelegationStrategy>>>,
    runtime: Arc<SubagentRuntime>,
}

impl SubagentStrategyContributionPlugin {
    /// A plugin contributing named strategies.
    pub fn new(
        provider_name: impl Into<String>,
        strategies: Vec<Box<dyn DelegationStrategy>>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        let capabilities = strategies
            .iter()
            .map(|strategy| format!("subagent.strategy.{}", strategy.name()))
            .collect();
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.strategies.{slug}"),
                "delegation",
                capabilities,
                vec![],
            ),
            strategies: strategies
                .into_iter()
                .map(|strategy| Arc::new(strategy))
                .collect(),
            runtime,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentStrategyContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let registry = self.runtime.strategies();
        let mut installed: Vec<Arc<Box<dyn DelegationStrategy>>> = Vec::new();
        for strategy in &self.strategies {
            if let Err(error) = registry.register_plugin(strategy.clone()) {
                for registered in installed.into_iter().rev() {
                    registry.unregister_plugin(registered.name(), &registered);
                }
                return Err(error.to_string());
            }
            installed.push(strategy.clone());
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        for strategy in &self.strategies {
            self.runtime
                .strategies()
                .unregister_plugin(strategy.name(), strategy);
        }
        Ok(())
    }
}

/// A lifecycle-managed workflow pattern contribution plugin. The plugin wraps a
/// set of advanced [`WorkflowPattern`]s (built from [`crate::advanced::SubagentMode`]
/// selection or supplied directly) and registers them into the runtime's
/// workflow pattern registry on activate, removing exactly its own entries on
/// deactivate via the registry's pointer-equal unregister.
pub struct SubagentWorkflowContributionPlugin {
    manifest: PluginManifest,
    patterns: Vec<Arc<Box<dyn WorkflowPattern>>>,
    runtime: Arc<SubagentRuntime>,
}

impl SubagentWorkflowContributionPlugin {
    /// A plugin contributing the advanced patterns enabled by a mode selection.
    pub fn from_modes(
        provider_name: impl Into<String>,
        modes: &[crate::advanced::SubagentMode],
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        Self::new(
            provider_name,
            crate::advanced::SubagentMode::patterns(modes),
            runtime,
        )
    }

    /// A plugin contributing a fixed set of workflow patterns.
    pub fn new(
        provider_name: impl Into<String>,
        patterns: Vec<Box<dyn WorkflowPattern>>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        let capabilities = patterns
            .iter()
            .map(|pattern| format!("subagent.workflow.{}", pattern.name()))
            .collect();
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.workflows.{slug}"),
                "workflow",
                capabilities,
                vec![],
            ),
            patterns: patterns.into_iter().map(Arc::new).collect(),
            runtime,
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentWorkflowContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let registry = self.runtime.workflow_registry();
        let mut installed: Vec<Arc<Box<dyn WorkflowPattern>>> = Vec::new();
        for pattern in &self.patterns {
            if let Err(error) = registry.register_plugin(pattern.clone()) {
                for registered in installed.into_iter().rev() {
                    registry.unregister_plugin(registered.name(), &registered);
                }
                return Err(error.to_string());
            }
            installed.push(pattern.clone());
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        for pattern in &self.patterns {
            self.runtime
                .workflow_registry()
                .unregister_plugin(pattern.name(), pattern);
        }
        Ok(())
    }
}

/// A lifecycle-managed planner plugin. The planner is the exact implementation
/// used by `spawn_planned`; deactivation restores the prior planner only when
/// this contribution is still selected.
pub struct SubagentPlannerContributionPlugin {
    manifest: PluginManifest,
    planner: Arc<dyn SubagentPlanner>,
    runtime: Arc<SubagentRuntime>,
    previous: std::sync::Mutex<Option<Arc<dyn SubagentPlanner>>>,
}

impl SubagentPlannerContributionPlugin {
    pub fn new(
        provider_name: impl Into<String>,
        planner: Arc<dyn SubagentPlanner>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.planners.{slug}"),
                "planner",
                vec![format!("subagent.planner.{}", planner.planner_name())],
                vec![],
            ),
            planner,
            runtime,
            previous: std::sync::Mutex::new(None),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentPlannerContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "planner plugin lifecycle lock is poisoned")?;
        if previous.is_some() {
            return Err(format!(
                "planner plugin '{}' is already active",
                self.manifest.id
            ));
        }
        *previous = Some(self.runtime.replace_planner(self.planner.clone()));
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "planner plugin lifecycle lock is poisoned")?;
        let Some(old) = previous.take() else {
            return Ok(());
        };
        if !self
            .runtime
            .restore_planner_if_current(&self.planner, old.clone())
        {
            *previous = Some(old);
            return Err(format!(
                "planner plugin '{}' cannot deactivate because a later planner replaced it",
                self.manifest.id
            ));
        }
        Ok(())
    }
}

/// A recovery policy contribution. The runtime calls this implementation from
/// `recover`; it is not a catalog-only marker. Deactivation restores the
/// previous policy only while this exact instance remains selected.
pub struct SubagentRecoveryContributionPlugin {
    manifest: PluginManifest,
    recovery: Arc<dyn SubagentRecovery>,
    runtime: Arc<SubagentRuntime>,
    previous: std::sync::Mutex<Option<Arc<dyn SubagentRecovery>>>,
}

impl SubagentRecoveryContributionPlugin {
    pub fn new(
        provider_name: impl Into<String>,
        recovery: Arc<dyn SubagentRecovery>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.recovery.{slug}"),
                "recovery",
                vec![format!("subagent.recovery.{}", recovery.recovery_name())],
                vec![],
            ),
            recovery,
            runtime,
            previous: std::sync::Mutex::new(None),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentRecoveryContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "recovery plugin lifecycle lock is poisoned")?;
        if previous.is_some() {
            return Err(format!(
                "recovery plugin '{}' is already active",
                self.manifest.id
            ));
        }
        *previous = Some(self.runtime.replace_recovery(self.recovery.clone()));
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "recovery plugin lifecycle lock is poisoned")?;
        let Some(old) = previous.take() else {
            return Ok(());
        };
        if !self
            .runtime
            .restore_recovery_if_current(&self.recovery, old.clone())
        {
            *previous = Some(old);
            return Err(format!("recovery plugin '{}' cannot deactivate because a later recovery policy replaced it", self.manifest.id));
        }
        Ok(())
    }
}

/// An additive verifier plugin. It appends to the active verifier chain, so
/// activating an extension never silently removes existing verification.
pub struct SubagentVerifierContributionPlugin {
    manifest: PluginManifest,
    verifier: Arc<dyn SubagentVerifier>,
    runtime: Arc<SubagentRuntime>,
    active: std::sync::Mutex<Option<(Arc<VerifierChain>, Arc<VerifierChain>)>>,
}

/// A lifecycle-managed durable result collector contribution.
pub struct SubagentCollectorContributionPlugin {
    manifest: PluginManifest,
    collector: Arc<dyn SubagentResultCollector>,
    runtime: Arc<SubagentRuntime>,
    previous: std::sync::Mutex<Option<Arc<dyn SubagentResultCollector>>>,
}

/// Lifecycle-managed child executor contribution.
pub struct SubagentExecutorContributionPlugin {
    manifest: PluginManifest,
    executor: Arc<dyn SubagentExecutor>,
    runtime: Arc<SubagentRuntime>,
    previous: std::sync::Mutex<Option<Arc<dyn SubagentExecutor>>>,
}

impl SubagentExecutorContributionPlugin {
    pub fn new(
        provider_name: impl Into<String>,
        executor: Arc<dyn SubagentExecutor>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.executors.{slug}"),
                "executor",
                vec![format!("subagent.executor.{}", executor.executor_name())],
                vec![],
            ),
            executor,
            runtime,
            previous: std::sync::Mutex::new(None),
        }
    }

    /// Require another plugin to be active before this executor is installed.
    pub fn depends_on(mut self, plugin_id: impl Into<String>) -> Self {
        self.manifest.dependencies.push(plugin_id.into());
        self
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentExecutorContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn health_check(&self) -> Result<(), String> {
        if self.executor.executor_name().trim().is_empty() {
            return Err("the executor contribution must have a diagnostic name".into());
        }
        Ok(())
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "executor plugin lifecycle lock is poisoned")?;
        if previous.is_some() {
            return Err(format!(
                "executor plugin '{}' is already active",
                self.manifest.id
            ));
        }
        *previous = Some(self.runtime.replace_executor(self.executor.clone()));
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "executor plugin lifecycle lock is poisoned")?;
        let Some(old) = previous.take() else {
            return Ok(());
        };
        if !self
            .runtime
            .restore_executor_if_current(&self.executor, old.clone())
        {
            *previous = Some(old);
            return Err(format!(
                "executor plugin '{}' cannot deactivate because a later executor replaced it",
                self.manifest.id
            ));
        }
        Ok(())
    }
}

impl SubagentCollectorContributionPlugin {
    pub fn new(
        provider_name: impl Into<String>,
        collector: Arc<dyn SubagentResultCollector>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.collectors.{slug}"),
                "collector",
                vec![format!("subagent.collector.{}", collector.collector_name())],
                vec![],
            ),
            collector,
            runtime,
            previous: std::sync::Mutex::new(None),
        }
    }

    /// Require another plugin to be active before this collector is installed.
    pub fn depends_on(mut self, plugin_id: impl Into<String>) -> Self {
        self.manifest.dependencies.push(plugin_id.into());
        self
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentCollectorContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn health_check(&self) -> Result<(), String> {
        if self.collector.collector_name().trim().is_empty() {
            return Err("the collector contribution must have a diagnostic name".into());
        }
        Ok(())
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "collector plugin lifecycle lock is poisoned")?;
        if previous.is_some() {
            return Err(format!(
                "collector plugin '{}' is already active",
                self.manifest.id
            ));
        }
        *previous = Some(self.runtime.replace_collector(self.collector.clone()));
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mut previous = self
            .previous
            .lock()
            .map_err(|_| "collector plugin lifecycle lock is poisoned")?;
        let Some(old) = previous.take() else {
            return Ok(());
        };
        if !self
            .runtime
            .restore_collector_if_current(&self.collector, old.clone())
        {
            *previous = Some(old);
            return Err(format!(
                "collector plugin '{}' cannot deactivate because a later collector replaced it",
                self.manifest.id
            ));
        }
        Ok(())
    }
}

impl SubagentVerifierContributionPlugin {
    pub fn new(
        provider_name: impl Into<String>,
        verifier: Arc<dyn SubagentVerifier>,
        runtime: Arc<SubagentRuntime>,
    ) -> Self {
        let slug = slugify(&provider_name.into());
        Self {
            manifest: manifest(
                format!("{CONTRIBUTION_PREFIX}.verifiers.{slug}"),
                "verifier",
                vec![format!("subagent.verifier.{}", verifier.verifier_name())],
                vec![],
            ),
            verifier,
            runtime,
            active: std::sync::Mutex::new(None),
        }
    }
}

#[async_trait]
impl PhoenixPlugin for SubagentVerifierContributionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        let mut active = self
            .active
            .lock()
            .map_err(|_| "verifier plugin lifecycle lock is poisoned")?;
        if active.is_some() {
            return Err(format!(
                "verifier plugin '{}' is already active",
                self.manifest.id
            ));
        }
        let contributed = Arc::new(
            self.runtime
                .verifier()
                .with_appended_shared(self.verifier.clone()),
        );
        let previous = self.runtime.replace_verifier(contributed.clone());
        *active = Some((contributed, previous));
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let mut active = self
            .active
            .lock()
            .map_err(|_| "verifier plugin lifecycle lock is poisoned")?;
        let Some((contributed, previous)) = active.take() else {
            return Ok(());
        };
        if !self
            .runtime
            .restore_verifier_if_current(&contributed, previous.clone())
        {
            *active = Some((contributed, previous));
            return Err(format!(
                "verifier plugin '{}' cannot deactivate because a later verifier chain replaced it",
                self.manifest.id
            ));
        }
        Ok(())
    }
}

/// The stable prefix every contribution plugin's id starts with.
pub const CONTRIBUTION_PREFIX: &str = "phoenix.subagents.providers";

/// A contribution name becomes a slug: lowercase, `_` for `-`.
fn slugify(name: &str) -> String {
    let spaced = name
        .trim()
        .to_lowercase()
        .replace('-', "_")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    let slug = spaced;
    let slug: String = slug
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
        .collect();
    if slug.is_empty() {
        "contrib".into()
    } else {
        slug
    }
}

/// Validate one contributed preset before it can activate.
fn validate_preset(preset: &SubagentPresetSpec) -> Result<(), SubagentError> {
    if preset.id.trim().is_empty() {
        return Err(SubagentError::InvalidRequest(
            "a contributed preset needs a non-empty id".into(),
        ));
    }
    if preset.id != preset.id.trim().to_lowercase() {
        return Err(SubagentError::InvalidRequest(format!(
            "preset id '{}' must be lowercase and trimmed",
            preset.id
        )));
    }
    if preset.max_steps == 0 {
        return Err(SubagentError::InvalidRequest(format!(
            "preset '{}' must grant at least one step",
            preset.id
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SubagentsConfig;
    use crate::events::InMemoryEventSink;
    use crate::executor::SubagentExecutor;
    use crate::runtime::test_support::ScriptedExecutor;
    use crate::spawn::ChildContext;
    use crate::store::InMemorySubagentStore;
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};
    use std::collections::BTreeSet;

    struct NoopExecutor;

    #[async_trait]
    impl SubagentExecutor for NoopExecutor {
        async fn execute(
            &self,
            ctx: ChildContext,
        ) -> crate::error::SubagentResult<crate::ChildResult> {
            Ok(crate::ChildResult::simple(&ctx.run_id, "noop"))
        }

        fn executor_name(&self) -> &str {
            "noop_test"
        }
    }

    fn runtime() -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    struct FixedPlanner;

    impl SubagentPlanner for FixedPlanner {
        fn assign(
            &self,
            tasks: &[crate::planner::PlannedTask],
            _candidates: &[crate::planner::Candidate],
        ) -> Vec<crate::planner::Assignment> {
            tasks
                .iter()
                .map(|task| crate::planner::Assignment {
                    index: task.index,
                    preset: None,
                    matched_words: Vec::new(),
                    score: 0,
                    reason: "fixed test planner".into(),
                })
                .collect()
        }

        fn planner_name(&self) -> &str {
            "fixed_test"
        }
    }

    struct RejectRecovery;

    #[async_trait]
    impl SubagentRecovery for RejectRecovery {
        async fn survey(&self) -> crate::error::SubagentResult<Vec<crate::recovery::RecoveredRun>> {
            Err(SubagentError::Other("test recovery policy invoked".into()))
        }

        fn recovery_name(&self) -> &str {
            "reject_test"
        }
    }

    struct NamedCollector;

    #[async_trait]
    impl SubagentResultCollector for NamedCollector {
        fn collector_name(&self) -> &str {
            "named_test_collector"
        }

        async fn collect(
            &self,
            store: &dyn crate::store::SubagentRunStore,
            run_id: &crate::RunId,
        ) -> crate::error::SubagentResult<crate::ChildResult> {
            crate::runtime::DurableResultCollector
                .collect(store, run_id)
                .await
        }
    }

    #[tokio::test]
    async fn collector_plugin_is_used_and_restores_previous_on_deactivation() {
        let runtime = runtime();
        let original = runtime.collector();
        let collector: Arc<dyn SubagentResultCollector> = Arc::new(NamedCollector);
        let plugin = SubagentCollectorContributionPlugin::new("named", collector, runtime.clone());
        let context = PluginContext::for_test(plugin.manifest().id.clone(), BTreeSet::new());

        plugin.activate(context).await.unwrap();
        assert_eq!(runtime.snapshot().collector, "named_test_collector");
        plugin.deactivate().await.unwrap();
        assert!(Arc::ptr_eq(&runtime.collector(), &original));
    }

    #[tokio::test]
    async fn executor_plugin_replaces_and_restores_runtime_executor() {
        let runtime = runtime();
        let original = runtime.executor();
        let executor: Arc<dyn SubagentExecutor> = Arc::new(NoopExecutor);
        let plugin = SubagentExecutorContributionPlugin::new("noop", executor, runtime.clone())
            .depends_on("phoenix.model_runtime");
        assert_eq!(
            plugin.manifest().dependencies,
            vec!["phoenix.model_runtime"]
        );
        let context = PluginContext::for_test(plugin.manifest().id.clone(), BTreeSet::new());

        plugin.activate(context).await.unwrap();
        assert_eq!(runtime.snapshot().executor, "noop_test");
        plugin.deactivate().await.unwrap();
        assert!(Arc::ptr_eq(&runtime.executor(), &original));
    }

    #[tokio::test]
    async fn planner_plugin_is_the_runtime_planner_and_restores_previous_on_deactivation() {
        let runtime = runtime();
        let original = runtime.planner();
        let planner: Arc<dyn SubagentPlanner> = Arc::new(FixedPlanner);
        let plugin = SubagentPlannerContributionPlugin::new("test", planner, runtime.clone());
        let context = PluginContext::for_test(plugin.manifest().id.clone(), BTreeSet::new());

        plugin.activate(context).await.unwrap();
        assert_eq!(runtime.planner().planner_name(), "fixed_test");
        assert_eq!(runtime.snapshot().planner, "fixed_test");
        plugin.deactivate().await.unwrap();
        assert!(Arc::ptr_eq(&runtime.planner(), &original));
    }

    #[tokio::test]
    async fn verifier_plugin_adds_to_and_restores_the_runtime_chain() {
        let runtime = runtime();
        let mut existing = VerifierChain::empty();
        existing.push(Box::new(crate::verifier::EvidenceVerifier::lenient()));
        runtime.set_verifier(existing);
        let original = runtime.verifier();
        let verifier: Arc<dyn SubagentVerifier> = Arc::new(crate::verifier::OutputSchemaVerifier);
        let plugin = SubagentVerifierContributionPlugin::new("schema", verifier, runtime.clone());
        let context = PluginContext::for_test(plugin.manifest().id.clone(), BTreeSet::new());

        plugin.activate(context).await.unwrap();
        let active = runtime.verifier();
        assert_eq!(active.verifier_names(), vec!["evidence", "output_schema"]);
        assert_eq!(
            runtime.snapshot().verifiers,
            vec!["evidence", "output_schema"]
        );
        plugin.deactivate().await.unwrap();
        assert!(Arc::ptr_eq(&runtime.verifier(), &original));
    }

    #[tokio::test]
    async fn recovery_plugin_is_called_by_runtime_and_restores_store_policy() {
        let runtime = runtime();
        let original = runtime.recovery();
        let recovery: Arc<dyn SubagentRecovery> = Arc::new(RejectRecovery);
        let plugin = SubagentRecoveryContributionPlugin::new("reject", recovery, runtime.clone());
        let context = PluginContext::for_test(plugin.manifest().id.clone(), BTreeSet::new());

        plugin.activate(context).await.unwrap();
        assert_eq!(runtime.snapshot().recovery, "reject_test");
        let error = runtime
            .recover()
            .await
            .expect_err("the active recovery plugin must be invoked");
        assert!(error.to_string().contains("test recovery policy invoked"));
        plugin.deactivate().await.unwrap();
        assert!(Arc::ptr_eq(&runtime.recovery(), &original));
    }

    #[tokio::test]
    async fn the_runtime_plugin_joins_and_leaves_the_live_host() {
        let plugin = SubagentRuntimePlugin::new(runtime());
        let plugin_id = plugin.manifest().id;
        let mut set = PluginSet::new();
        set.register(Arc::new(plugin)).unwrap();
        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        activation.grants.insert("tools.register".into());
        set.configure(&plugin_id, activation).unwrap();

        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert_eq!(host.statuses()[0].id, plugin_id);
        let runtime: Arc<SubagentRuntime> = host
            .service(crate::RUNTIME_SERVICE_NAME)
            .expect("the runtime service resolved");
        assert!(runtime.presets().get("deep-research").is_some());

        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn the_tools_register_through_the_plugin_context() {
        let plugin = SubagentRuntimePlugin::new(runtime());
        let context = PluginContext::for_test(
            plugin.manifest().id.clone(),
            BTreeSet::from([
                "services.register".to_string(),
                "tools.register".to_string(),
            ]),
        );
        plugin.activate(context.clone()).await.unwrap();
        let names = context.tool_names();
        assert!(names.contains(&"delegate_task".to_string()), "{names:?}");
        assert!(names.contains(&"list_subagents".to_string()));
    }

    #[tokio::test]
    async fn settings_validation_refuses_a_broken_block() {
        let plugin = SubagentRuntimePlugin::new(runtime());
        assert!(plugin.validate_settings(&serde_json::Value::Null).is_ok());
        assert!(plugin.validate_settings(&serde_json::json!({})).is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"max_concurrent_children": 8}))
            .is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"max_concurrent_children": 9}))
            .is_err());
        assert!(plugin
            .validate_settings(&serde_json::json!({"max_concurrent_children": 0}))
            .is_err());
        assert!(plugin
            .validate_settings(&serde_json::json!("junk"))
            .is_err());
    }

    #[tokio::test]
    async fn partial_settings_compare_only_fields_the_plugin_supplied() {
        let config = SubagentsConfig {
            max_concurrent_children: 4,
            default_max_steps: 75,
            ..SubagentsConfig::default()
        };
        let runtime = SubagentRuntime::new(
            config,
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(NoopExecutor),
        )
        .unwrap();
        let plugin = SubagentRuntimePlugin::new(runtime);

        assert!(plugin
            .validate_settings(&serde_json::json!({"max_concurrent_children": 4}))
            .is_ok());
        assert!(plugin
            .validate_settings(&serde_json::json!({"max_concurrent_children": 8}))
            .is_err());
    }

    #[tokio::test]
    async fn a_preset_contribution_registers_and_unregisters_its_own_entries() {
        let runtime = runtime();
        let contribution = SubagentPresetContributionPlugin::new(
            "my-team",
            vec![SubagentPresetSpec::new(
                "my-preset",
                "my-preset",
                "A contributed preset.",
                "general",
                "You are mine.",
                vec![],
                10,
            )],
            runtime.clone(),
        )
        .unwrap();

        let mut set = PluginSet::new();
        set.register(Arc::new(contribution)).unwrap();
        let id = "phoenix.subagents.providers.presets.my_team".to_string();
        set.configure(&id, PluginActivation::default()).unwrap();
        let mut host = PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert!(runtime.presets().get("my-preset").is_some());

        host.shutdown().await.unwrap();
        assert!(runtime.presets().get("my-preset").is_none());
    }

    #[tokio::test]
    async fn a_broken_preset_never_activates() {
        let error = SubagentPresetContributionPlugin::new(
            "broken",
            vec![SubagentPresetSpec::new(
                "BAD ID",
                "bad",
                "x",
                "general",
                "y",
                vec![],
                0,
            )],
            runtime(),
        )
        .expect_err("an uppercase id and a zero budget are refused");
        assert!(
            error.to_string().contains("lowercase")
                || error.to_string().contains("at least one step"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn failed_multi_preset_activation_rolls_back_its_prior_entries() {
        let runtime = runtime();
        let contribution = SubagentPresetContributionPlugin::new(
            "atomic-presets",
            vec![
                SubagentPresetSpec::new(
                    "plugin-extra",
                    "Plugin extra",
                    "An extra preset.",
                    "general",
                    "Focus on the task.",
                    vec![],
                    10,
                ),
                SubagentPresetSpec::new(
                    "deep-research",
                    "Conflicting preset",
                    "Conflicts with builtin.",
                    "researcher",
                    "Research carefully.",
                    vec![],
                    10,
                ),
            ],
            runtime.clone(),
        )
        .unwrap();

        assert!(contribution
            .activate(PluginContext::for_test(
                contribution.manifest().id,
                BTreeSet::new(),
            ))
            .await
            .is_err());
        assert!(runtime.presets().get("plugin-extra").is_none());
        assert!(runtime.presets().get("deep-research").is_some());
    }

    #[tokio::test]
    async fn failed_multi_role_activation_rolls_back_its_prior_entries() {
        let runtime = runtime();
        let contribution = SubagentRoleContributionPlugin::new(
            "atomic-roles",
            vec![
                RoleSpec::new("plugin_extra", "Extra", "Focus safely.", vec![]),
                RoleSpec::new("researcher", "Conflict", "Preserve builtin.", vec![]),
            ],
            runtime.clone(),
        );

        assert!(contribution
            .activate(PluginContext::for_test(
                contribution.manifest().id,
                BTreeSet::new(),
            ))
            .await
            .is_err());
        assert!(runtime.roles().get("plugin_extra").is_none());
        assert!(runtime.roles().get("researcher").is_some());
    }

    #[tokio::test]
    async fn failed_multi_strategy_activation_rolls_back_its_prior_entries() {
        let runtime = runtime();
        let contribution = SubagentStrategyContributionPlugin::new(
            "atomic-strategies",
            vec![
                // The first entry installs; the second conflicts with a
                // built-in, so activation fails and the first is rolled back.
                Box::new(crate::strategy::TestOnlyStrategy {
                    name: "plugin_extra_strategy",
                }),
                Box::new(crate::strategy::TestOnlyStrategy { name: "delegate" }),
            ],
            runtime.clone(),
        );

        assert!(contribution
            .activate(PluginContext::for_test(
                contribution.manifest().id,
                BTreeSet::new(),
            ))
            .await
            .is_err());
        let names = runtime.strategies().names();
        assert!(!names.contains(&"plugin_extra_strategy".to_string()));
        // The built-in is untouched: a contribution can never evict it.
        assert!(names.contains(&"delegate".to_string()));
        assert!(names.contains(&"spawn".to_string()));
    }

    #[tokio::test]
    async fn slugs_are_clean_for_manifest_ids() {
        assert_eq!(slugify("My-Team 2"), "my_team_2");
        assert_eq!(slugify("  "), "contrib");
    }
}
