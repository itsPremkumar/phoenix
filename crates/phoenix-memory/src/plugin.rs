//! Plugin-host composition for Phoenix's shared durable-memory implementation.
//!
//! The plugin exposes the existing service and its reusable retrieval, context and
//! consolidation facets. They all share one repository and record model; registering
//! a facet never creates another database or memory store.

use async_trait::async_trait;
use serde_json::Value;

use phoenix_plugins::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use phoenix_plugins::SharedServicePlugin;

use crate::{
    ConsolidationService, ContextAssembler, HybridRetriever, MemoryService, PreferenceService,
};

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
        manifest.requested_permissions.insert("services.register".into());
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
        let mut plugins: Vec<std::sync::Arc<dyn PhoenixPlugin>> = vec![
            std::sync::Arc::new(Self::new(service.clone())),
        ];
        macro_rules! memory_service_plugin {
            ($id:literal, $subcategory:literal, $service_name:literal, $capability:literal, $value:expr) => {{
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
            "phoenix.memory.retrieval",
            "retrieval",
            "phoenix.memory.retrieval.service",
            "memory.hybrid_retrieval",
            HybridRetriever::new(service.clone())
        );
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

    pub async fn report(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::MemoryHealth> {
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

    pub async fn export(
        &self,
        scope: &str,
    ) -> phoenix_core::Result<crate::MemoryBackup> {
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
            Value::Object(_) => Err("memory settings are supplied by the shared host configuration".into()),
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
            phoenix_storage::Store::new(&directory.path().join("memory-plugin.db")).unwrap(),
        );
        let service = MemoryService::new(store);
        let plugin = Arc::new(MemoryPlugin::new(service));
        let mut plugins = PluginSet::new();
        plugins.register(plugin).unwrap();

        let mut activation = PluginActivation::default();
        activation.grants.insert("services.register".into());
        plugins.configure(MemoryPlugin::ID, activation).unwrap();
        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();

        assert!(host
            .service::<MemoryService>(MemoryPlugin::SERVICE)
            .is_ok());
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
            phoenix_storage::Store::new(&directory.path().join("memory-family.db")).unwrap(),
        );
        let service = MemoryService::new(store);
        let plugins = MemoryPlugin::builtin_plugins(service).unwrap();
        let mut plugin_set = PluginSet::new();
        for plugin in plugins {
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            let plugin_id = plugin.manifest().id;
            plugin_set.register(plugin).unwrap();
            plugin_set
                .configure(&plugin_id, activation)
                .unwrap();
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
        host.shutdown().await.unwrap();
    }
}
