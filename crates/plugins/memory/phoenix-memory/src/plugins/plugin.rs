//! Plugin-host composition for Phoenix's shared durable-memory implementation.
//!
//! The plugin exposes the existing service and its reusable retrieval, context and
//! consolidation facets. They all share one repository and record model; registering
//! a facet never creates another database or memory store.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use serde_json::Value;

use phoenix_plugins::{
    PhoenixPlugin, PluginCategory, PluginContext, PluginManifest, SharedServicePlugin,
};

use crate::{
    ConsolidationService, ContextAssembler, FailureRecoveryService, HybridRetriever, MemoryService,
    PreferenceService, Reranker, TrustReranker,
};

/// Stable identities for the memory retrieval extension boundary.
pub const MEMORY_RERANKER_REGISTRY_PLUGIN: &str = "phoenix.memory.reranker.registry";
pub const MEMORY_RERANKER_REGISTRY_SERVICE: &str = "phoenix.memory.reranker.registry.service";
pub const TRUST_RERANKER_PLUGIN: &str = "phoenix.memory.reranker.trust";
pub const FAILURE_RECOVERY_PLUGIN: &str = "phoenix.memory.failure_recovery";
pub const FAILURE_RECOVERY_SERVICE: &str = "phoenix.memory.failure_recovery.service";

/// The host-owned registry for reranker contributions. Registry keys are plugin IDs,
/// so operators and recall traces can refer to one stable strategy name.
#[derive(Default)]
pub struct MemoryRerankerRegistry {
    rerankers: RwLock<BTreeMap<String, Arc<dyn Reranker>>>,
}

impl MemoryRerankerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &self,
        id: impl Into<String>,
        reranker: Arc<dyn Reranker>,
    ) -> Result<(), String> {
        let id = id.into();
        if !phoenix_plugins::is_valid_plugin_id(&id) || !id.starts_with("phoenix.memory.reranker.")
        {
            return Err(format!("`{id}` is not a valid memory reranker plugin ID"));
        }
        let mut rerankers = self
            .rerankers
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if rerankers.contains_key(&id) {
            return Err(format!("memory reranker `{id}` is already registered"));
        }
        rerankers.insert(id, reranker);
        Ok(())
    }

    /// Remove only the exact strategy instance that registered this ID.
    pub fn unregister_if_current(&self, id: &str, expected: &Arc<dyn Reranker>) -> bool {
        let mut rerankers = self
            .rerankers
            .write()
            .unwrap_or_else(|error| error.into_inner());
        if rerankers
            .get(id)
            .is_some_and(|current| Arc::ptr_eq(current, expected))
        {
            rerankers.remove(id);
            true
        } else {
            false
        }
    }

    pub fn resolve(&self, id: &str) -> phoenix_core::Result<Arc<dyn Reranker>> {
        self.rerankers
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(id)
            .cloned()
            .ok_or_else(|| {
                phoenix_core::PhoenixError::Unavailable(format!(
                    "memory reranker plugin `{id}` is not active in this composition"
                ))
            })
    }

    pub fn active_ids(&self) -> Vec<String> {
        self.rerankers
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .keys()
            .cloned()
            .collect()
    }
}

struct RegisteredReranker {
    id: String,
    registry: Arc<MemoryRerankerRegistry>,
}

#[async_trait]
impl Reranker for RegisteredReranker {
    async fn rerank(
        &self,
        query: &str,
        hits: Vec<crate::HybridHit>,
    ) -> phoenix_core::Result<Vec<crate::HybridHit>> {
        self.registry.resolve(&self.id)?.rerank(query, hits).await
    }
}

/// Lifecycle plugin that owns the shared memory reranker registry.
pub struct MemoryRerankerRegistryPlugin {
    manifest: PluginManifest,
    registry: Arc<MemoryRerankerRegistry>,
}

impl MemoryRerankerRegistryPlugin {
    pub fn new(registry: Arc<MemoryRerankerRegistry>) -> Self {
        let mut manifest =
            PluginManifest::new(MEMORY_RERANKER_REGISTRY_PLUGIN, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "reranker_registry"));
        manifest.dependencies.push(MemoryPlugin::ID.into());
        manifest
            .capabilities
            .push("memory.reranker.registry".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, registry }
    }
}

#[async_trait]
impl PhoenixPlugin for MemoryRerankerRegistryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(MEMORY_RERANKER_REGISTRY_SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())
    }
}

/// A lifecycle-managed reranker contribution. Third-party rerankers implement the same
/// `Reranker` interface and use this adapter to join the host-selected memory pipeline.
pub struct MemoryRerankerPlugin {
    manifest: PluginManifest,
    id: String,
    reranker: Arc<dyn Reranker>,
    registry: Arc<MemoryRerankerRegistry>,
}

impl MemoryRerankerPlugin {
    pub fn new(
        id: impl Into<String>,
        reranker: Arc<dyn Reranker>,
        registry: Arc<MemoryRerankerRegistry>,
    ) -> Result<Self, phoenix_plugins::PluginError> {
        let id = id.into();
        if !phoenix_plugins::is_valid_plugin_id(&id) || !id.starts_with("phoenix.memory.reranker.")
        {
            return Err(phoenix_plugins::PluginError::InvalidManifest(format!(
                "`{id}` is not a valid memory reranker plugin ID"
            )));
        }
        let mut manifest = PluginManifest::new(&id, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "reranking"));
        manifest
            .dependencies
            .push(MEMORY_RERANKER_REGISTRY_PLUGIN.into());
        manifest.capabilities.push(format!(
            "memory.reranker.{}",
            id.rsplit('.').next().unwrap_or("custom")
        ));
        manifest
            .requested_permissions
            .insert("services.register".into());
        Ok(Self {
            manifest,
            id,
            reranker,
            registry,
        })
    }

    pub fn trust(registry: Arc<MemoryRerankerRegistry>) -> Self {
        Self::new(TRUST_RERANKER_PLUGIN, Arc::new(TrustReranker), registry)
            .expect("the built-in trust reranker ID is valid")
    }
}

#[async_trait]
impl PhoenixPlugin for MemoryRerankerPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, _context: PluginContext) -> Result<(), String> {
        self.registry
            .register(self.id.clone(), self.reranker.clone())
    }

    async fn deactivate(&self) -> Result<(), String> {
        if self
            .registry
            .unregister_if_current(&self.id, &self.reranker)
        {
            Ok(())
        } else {
            Err(format!(
                "reranker plugin `{}` no longer owns its registry entry",
                self.id
            ))
        }
    }
}

/// The configurable retrieval plugin. It preserves hybrid RRF when no reranker is
/// selected and resolves a named contribution on use, so a disabled strategy fails
/// explicitly rather than silently changing the recall pipeline.
pub struct MemoryRetrievalPlugin {
    manifest: PluginManifest,
    service: MemoryService,
    registry: Arc<MemoryRerankerRegistry>,
    selected_reranker: RwLock<Option<String>>,
}

impl MemoryRetrievalPlugin {
    pub fn new(service: MemoryService, registry: Arc<MemoryRerankerRegistry>) -> Self {
        let mut manifest =
            PluginManifest::new(MemoryPlugin::RETRIEVAL_PLUGIN, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "retrieval"));
        manifest.dependencies.extend([
            MemoryPlugin::ID.into(),
            MEMORY_RERANKER_REGISTRY_PLUGIN.into(),
        ]);
        manifest.capabilities.push("memory.hybrid_retrieval".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            service,
            registry,
            selected_reranker: RwLock::new(None),
        }
    }

    fn selected_reranker(settings: &Value) -> Option<&str> {
        settings
            .get("reranker")
            .and_then(Value::as_str)
            .filter(|id| *id != "none")
    }
}

#[async_trait]
impl PhoenixPlugin for MemoryRetrievalPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        let Some(object) = settings.as_object() else {
            return Err("memory retrieval settings must be a JSON object".into());
        };
        if object.keys().any(|key| key != "reranker") {
            return Err("memory retrieval settings accept only `reranker`".into());
        }
        if let Some(value) = object.get("reranker") {
            let id = value
                .as_str()
                .ok_or_else(|| "`reranker` must be a plugin ID string".to_string())?;
            if id != "none"
                && (!phoenix_plugins::is_valid_plugin_id(id)
                    || !id.starts_with("phoenix.memory.reranker."))
            {
                return Err(
                    "`reranker` must be `none` or a phoenix.memory.reranker.* plugin ID".into(),
                );
            }
        }
        Ok(())
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let mut retriever = HybridRetriever::new(self.service.clone());
        let selected = Self::selected_reranker(context.settings()).map(|id| id.to_string());
        if let Some(id) = selected.as_deref() {
            retriever = retriever.with_named_reranker(
                id,
                Arc::new(RegisteredReranker {
                    id: id.to_string(),
                    registry: self.registry.clone(),
                }),
            );
        }
        *self
            .selected_reranker
            .write()
            .unwrap_or_else(|error| error.into_inner()) = selected;
        context
            .register_service(MemoryPlugin::RETRIEVAL_SERVICE, Arc::new(retriever))
            .map_err(|error| error.to_string())
    }

    async fn health_check(&self) -> Result<(), String> {
        let selected = self
            .selected_reranker
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(id) = selected {
            self.registry
                .resolve(&id)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// A plugin service that must be rebound to the request or job's scoped memory repository
/// before use. The host stores shared service prototypes; callers receive a lightweight clone
/// bound to their authorized repository view.
pub trait MemoryServiceBinding: Clone + Send + Sync + 'static {
    fn bind_memory(&self, service: MemoryService) -> Self;
}

impl MemoryServiceBinding for MemoryService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        service
    }
}

impl MemoryServiceBinding for FailureRecoveryService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        FailureRecoveryService::bind_memory(self, service)
    }
}

pub struct MemoryPlugin {
    manifest: PluginManifest,
    service: MemoryService,
}

impl MemoryPlugin {
    pub const ID: &'static str = "phoenix.memory.core";
    pub const SERVICE: &'static str = "phoenix.memory.service";
    pub const RETRIEVER_SERVICE: &'static str = "phoenix.memory.retriever";
    pub const CONTEXT_SERVICE: &'static str = "phoenix.memory.context";
    pub const CONSOLIDATION_SERVICE: &'static str = "phoenix.memory.consolidation";
    pub const PREFERENCE_SERVICE: &'static str = "phoenix.memory.preferences";
    pub const RETRIEVAL_PLUGIN: &'static str = "phoenix.memory.retrieval";
    pub const RETRIEVAL_SERVICE: &'static str = "phoenix.memory.retrieval.service";
    pub const CONTEXT_PLUGIN: &'static str = "phoenix.memory.context";
    pub const CONTEXT_ASSEMBLER_SERVICE: &'static str = "phoenix.memory.context.assembler";
    pub const CONSOLIDATION_PLUGIN: &'static str = "phoenix.memory.consolidation";
    pub const CONSOLIDATION_ENGINE_SERVICE: &'static str = "phoenix.memory.consolidation.engine";
    pub const PREFERENCES_PLUGIN: &'static str = "phoenix.memory.preferences";
    pub const PREFERENCES_SERVICE: &'static str = "phoenix.memory.preferences.service";

    pub fn new(service: MemoryService) -> Self {
        let mut manifest = PluginManifest::new(Self::ID, env!("CARGO_PKG_VERSION"));
        manifest.category = Some(PluginCategory::new("memory", "runtime"));
        manifest.capabilities.extend([
            "memory.record_store".into(),
            "memory.hybrid_retrieval".into(),
            "memory.context_assembly".into(),
            "memory.consolidation".into(),
            "memory.preferences".into(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest
            .requested_permissions
            .insert("routes.register".into());
        Self { manifest, service }
    }

    pub fn service(&self) -> &MemoryService {
        &self.service
    }

    /// Build the built-in memory plugin family over one shared repository-backed service.
    ///
    /// The core plugin retains its stable service names for existing callers. The additional
    /// plugins expose the memory crate's already implemented specialist systems behind their
    /// own lifecycle and dependency boundaries. Every adapter receives a clone of the same
    /// `MemoryService`, which shares its repository and does not open another database.
    pub fn builtin_plugins(
        service: MemoryService,
    ) -> Result<Vec<std::sync::Arc<dyn PhoenixPlugin>>, phoenix_plugins::PluginError> {
        let reranker_registry = Arc::new(MemoryRerankerRegistry::new());
        let mut plugins: Vec<std::sync::Arc<dyn PhoenixPlugin>> = vec![
            std::sync::Arc::new(Self::new(service.clone())),
            Arc::new(MemoryRerankerRegistryPlugin::new(reranker_registry.clone())),
            Arc::new(MemoryRerankerPlugin::trust(reranker_registry.clone())),
            Arc::new(MemoryRetrievalPlugin::new(
                service.clone(),
                reranker_registry,
            )),
        ];
        macro_rules! memory_service_plugin {
            ($id:expr, $subcategory:literal, $service_name:expr, $capability:literal, $value:expr) => {{
                let plugin = SharedServicePlugin::new(
                    $id,
                    env!("CARGO_PKG_VERSION"),
                    "memory",
                    $subcategory,
                    $service_name,
                    std::sync::Arc::new($value),
                )?
                .depends_on(Self::ID)
                .provides($capability);
                plugins.push(std::sync::Arc::new(plugin));
            }};
        }

        memory_service_plugin!(
            "phoenix.memory.context",
            "context_assembly",
            "phoenix.memory.context.assembler",
            "memory.context_assembly",
            ContextAssembler::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.consolidation",
            "consolidation",
            "phoenix.memory.consolidation.engine",
            "memory.consolidation",
            ConsolidationService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.preferences",
            "preferences",
            "phoenix.memory.preferences.service",
            "memory.preferences",
            PreferenceService::new(service.clone())
        );
        memory_service_plugin!(
            FAILURE_RECOVERY_PLUGIN,
            "failure_recovery",
            FAILURE_RECOVERY_SERVICE,
            "memory.failure_recovery",
            FailureRecoveryService::new(service.clone())
        );

        memory_service_plugin!(
            "phoenix.memory.epistemic",
            "epistemic",
            "phoenix.memory.epistemic",
            "memory.belief_revision",
            crate::EpistemicService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.consensus",
            "multi_agent_consensus",
            "phoenix.memory.consensus",
            "memory.multi_agent_consensus",
            crate::ConsensusService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.consequence",
            "prospective_reasoning",
            "phoenix.memory.consequence",
            "memory.consequence_simulation",
            crate::ConsequenceSimulator::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.grounding",
            "evidence_grounding",
            "phoenix.memory.grounding",
            "memory.claim_grounding",
            crate::ClaimGrounder::new()
        );
        memory_service_plugin!(
            "phoenix.memory.repair",
            "integrity_repair",
            "phoenix.memory.repair",
            "memory.integrity_repair",
            crate::Sentinel::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.summarization",
            "summarization",
            "phoenix.memory.summarization",
            "memory.conversation_summarization",
            crate::SummaryService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.health",
            "health_diagnostics",
            "phoenix.memory.health",
            "memory.health_diagnostics",
            MemoryHealthService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.backup",
            "backup_recovery",
            "phoenix.memory.backup",
            "memory.backup_recovery",
            MemoryBackupService::new(service.clone())
        );
        memory_service_plugin!(
            "phoenix.memory.benchmark",
            "retrieval_evaluation",
            "phoenix.memory.benchmark",
            "memory.retrieval_evaluation",
            MemoryBenchmarkService::new(service)
        );
        memory_service_plugin!(
            "phoenix.memory.decay",
            "forgetting_curve",
            "phoenix.memory.decay",
            "memory.forgetting_curve",
            MemoryDecayService
        );

        Ok(plugins)
    }
}

/// Lifecycle-managed access to memory-store health diagnostics.
#[derive(Clone)]
pub struct MemoryHealthService(MemoryService);

impl MemoryHealthService {
    pub fn new(service: MemoryService) -> Self {
        Self(service)
    }

    pub async fn report(&self, scope: &str) -> phoenix_core::Result<crate::MemoryHealth> {
        crate::health::report(&self.0, scope).await
    }
}

impl MemoryServiceBinding for MemoryHealthService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

/// Lifecycle-managed backup and restore over the configured memory repository.
#[derive(Clone)]
pub struct MemoryBackupService(MemoryService);

impl MemoryBackupService {
    pub fn new(service: MemoryService) -> Self {
        Self(service)
    }

    pub async fn export(&self, scope: &str) -> phoenix_core::Result<crate::MemoryBackup> {
        crate::backup::export(&self.0, scope).await
    }

    pub async fn import(
        &self,
        backup: &crate::MemoryBackup,
    ) -> phoenix_core::Result<crate::RestoreReport> {
        crate::backup::import(&self.0, backup).await
    }
}

impl MemoryServiceBinding for MemoryBackupService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

/// Lifecycle-managed retrieval evaluation over the configured memory repository.
#[derive(Clone)]
pub struct MemoryBenchmarkService(MemoryService);

impl MemoryBenchmarkService {
    pub fn new(service: MemoryService) -> Self {
        Self(service)
    }

    pub async fn run(
        &self,
        options: &crate::BenchmarkOptions,
    ) -> phoenix_core::Result<crate::RetrievalBenchmark> {
        crate::benchmark::run_benchmark(&self.0, options).await
    }

    pub async fn run_strategies(
        &self,
        workspace: &str,
        cleanup_after: bool,
    ) -> phoenix_core::Result<crate::StrategyBenchmarkReport> {
        crate::benchmark::run_strategy_benchmark(&self.0, workspace, cleanup_after).await
    }
}

impl MemoryServiceBinding for MemoryBenchmarkService {
    fn bind_memory(&self, service: MemoryService) -> Self {
        Self::new(service)
    }
}

/// Lifecycle-managed assessment of memory fading using Phoenix's canonical decay policy.
/// The service is stateless; it contributes the shared policy rather than a second store.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryDecayService;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryDecayAssessment {
    pub daily_rate: f64,
    pub factor: f64,
    pub salience: f64,
    pub importance: f64,
}

impl MemoryDecayService {
    pub fn assess(&self, item: &crate::MemoryItem) -> MemoryDecayAssessment {
        let daily_rate = crate::daily_decay_rate(item.memory_type);
        let factor = crate::decay_factor(item, daily_rate);
        MemoryDecayAssessment {
            daily_rate,
            factor,
            salience: item.salience.clamp(0.0, 1.0) * factor,
            importance: item.importance.clamp(0.0, 1.0) * factor,
        }
    }
}

impl MemoryServiceBinding for MemoryDecayService {
    fn bind_memory(&self, _service: MemoryService) -> Self {
        *self
    }
}

#[async_trait]
impl PhoenixPlugin for MemoryPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        match settings {
            Value::Null => Ok(()),
            Value::Object(values) if values.is_empty() => Ok(()),
            Value::Object(_) => {
                Err("memory settings are supplied by the shared host configuration".into())
            }
            _ => Err("memory plugin settings must be a JSON object".into()),
        }
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        let service = self.service.clone();
        context
            .register_service(Self::SERVICE, std::sync::Arc::new(service.clone()))
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::RETRIEVER_SERVICE,
                std::sync::Arc::new(HybridRetriever::new(service.clone())),
            )
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::CONTEXT_SERVICE,
                std::sync::Arc::new(ContextAssembler::new(service.clone())),
            )
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::CONSOLIDATION_SERVICE,
                std::sync::Arc::new(ConsolidationService::new(service)),
            )
            .map_err(|error| error.to_string())?;
        context
            .register_service(
                Self::PREFERENCE_SERVICE,
                std::sync::Arc::new(PreferenceService::new(self.service.clone())),
            )
            .map_err(|error| error.to_string())?;
        context
            .register_route(
                "/api/plugins/phoenix.memory.core/v1",
                crate::router::create_router(self.service.clone()),
            )
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use phoenix_plugins::{PhoenixPlugin, PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn mounts_all_memory_facets_from_one_shared_service() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("memory-plugin.db"))
                .unwrap(),
        );
        let service = MemoryService::new(store);
        let plugin = Arc::new(MemoryPlugin::new(service));
        let mut plugins = PluginSet::new();
        plugins.register(plugin).unwrap();

        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        activation.grants.insert("routes.register".into());
        plugins.configure(MemoryPlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();

        assert!(host.service::<MemoryService>(MemoryPlugin::SERVICE).is_ok());
        assert!(host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVER_SERVICE)
            .is_ok());
        assert!(host
            .service::<ContextAssembler>(MemoryPlugin::CONTEXT_SERVICE)
            .is_ok());
        assert!(host
            .service::<ConsolidationService>(MemoryPlugin::CONSOLIDATION_SERVICE)
            .is_ok());
        assert!(host
            .service::<PreferenceService>(MemoryPlugin::PREFERENCE_SERVICE)
            .is_ok());

        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn built_in_memory_plugins_mount_specialist_systems_over_the_same_host() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("memory-family.db"))
                .unwrap(),
        );
        let service = MemoryService::new(store);
        let plugins = MemoryPlugin::builtin_plugins(service).unwrap();
        let mut plugin_set = PluginSet::new();
        for plugin in plugins {
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            let manifest = plugin.manifest();
            if manifest.requested_permissions.contains("routes.register") {
                activation.grants.insert("routes.register".into());
            }
            let plugin_id = manifest.id;
            plugin_set.register(plugin).unwrap();
            plugin_set.configure(&plugin_id, activation).unwrap();
        }

        let mut host = PluginHost::new();
        plugin_set.mount(&mut host).await.unwrap();
        assert!(host
            .service::<crate::EpistemicService>("phoenix.memory.epistemic")
            .is_ok());
        assert!(host
            .service::<crate::ConsensusService>("phoenix.memory.consensus")
            .is_ok());
        assert!(host
            .service::<crate::ConsequenceSimulator>("phoenix.memory.consequence")
            .is_ok());
        assert!(host
            .service::<crate::ClaimGrounder>("phoenix.memory.grounding")
            .is_ok());
        assert!(host
            .service::<crate::Sentinel>("phoenix.memory.repair")
            .is_ok());
        assert!(host
            .service::<crate::SummaryService>("phoenix.memory.summarization")
            .is_ok());
        assert!(host
            .service::<MemoryHealthService>("phoenix.memory.health")
            .is_ok());
        assert!(host
            .service::<MemoryBackupService>("phoenix.memory.backup")
            .is_ok());
        assert!(host
            .service::<MemoryBenchmarkService>("phoenix.memory.benchmark")
            .is_ok());
        assert!(host
            .service::<MemoryDecayService>("phoenix.memory.decay")
            .is_ok());
        assert!(host
            .service::<FailureRecoveryService>(FAILURE_RECOVERY_SERVICE)
            .is_ok());
        assert!(host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVAL_SERVICE)
            .is_ok());
        assert!(host
            .service::<ContextAssembler>(MemoryPlugin::CONTEXT_ASSEMBLER_SERVICE)
            .is_ok());
        assert!(host
            .service::<ConsolidationService>(MemoryPlugin::CONSOLIDATION_ENGINE_SERVICE)
            .is_ok());
        assert!(host
            .service::<PreferenceService>(MemoryPlugin::PREFERENCES_SERVICE)
            .is_ok());
        let retrieval = host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVAL_SERVICE)
            .unwrap();
        assert_eq!(retrieval.reranker_id(), None);
        let registry = host
            .service::<MemoryRerankerRegistry>(MEMORY_RERANKER_REGISTRY_SERVICE)
            .unwrap();
        assert!(registry
            .active_ids()
            .contains(&TRUST_RERANKER_PLUGIN.to_string()));
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn retrieval_plugin_selects_a_named_reranker_from_settings() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("memory-reranker.db"))
                .unwrap(),
        );
        let plugins = MemoryPlugin::builtin_plugins(MemoryService::new(store)).unwrap();
        let mut plugin_set = PluginSet::new();
        for plugin in plugins {
            let manifest = plugin.manifest();
            let id = manifest.id.clone();
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            if manifest.requested_permissions.contains("routes.register") {
                activation.grants.insert("routes.register".into());
            }
            if id == MemoryPlugin::RETRIEVAL_PLUGIN {
                activation.settings = serde_json::json!({"reranker": TRUST_RERANKER_PLUGIN});
            }
            plugin_set.register(plugin).unwrap();
            plugin_set.configure(&id, activation).unwrap();
        }

        let mut host = PluginHost::new();
        plugin_set.mount(&mut host).await.unwrap();
        let retrieval = host
            .service::<HybridRetriever>(MemoryPlugin::RETRIEVAL_SERVICE)
            .unwrap();
        assert_eq!(retrieval.reranker_id(), Some(TRUST_RERANKER_PLUGIN));
        host.shutdown().await.unwrap();
    }

    #[test]
    fn hosted_memory_facets_rebind_to_a_scoped_repository() {
        let directory = tempfile::tempdir().unwrap();
        let original = MemoryService::new(Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("memory-original.db"))
                .unwrap(),
        ));
        let scoped = MemoryService::new(Arc::new(
            phoenix_storage_surrealdb::Store::new(&directory.path().join("memory-scoped.db"))
                .unwrap(),
        ));
        let expected_repository = scoped.store().clone();

        let retriever = HybridRetriever::new(original.clone());
        let retriever = retriever.bind_memory(scoped.clone());
        assert!(std::sync::Arc::ptr_eq(
            retriever.service().store(),
            &expected_repository
        ));

        let assembler = ContextAssembler::new(original.clone()).bind_memory(scoped.clone());
        assert!(std::sync::Arc::ptr_eq(
            assembler.service().store(),
            &expected_repository
        ));

        let preferences = PreferenceService::new(original).bind_memory(scoped);
        assert!(std::sync::Arc::ptr_eq(
            preferences.service().store(),
            &expected_repository
        ));
    }
}
