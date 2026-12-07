#![forbid(unsafe_code)]
#![allow(unused_imports, unused_variables, dead_code)]

pub mod advanced;
pub mod budget;
pub mod config;
pub mod error;
pub mod events;
pub mod executor;
pub mod lineage;
pub mod planner;
pub mod control;
pub mod plugin;
pub mod preset;
pub mod recovery;
pub mod registry;
pub mod role;
pub mod runtime;
pub mod spawn;
pub mod state;
pub mod store;
pub mod strategy;
#[cfg(feature = "surreal")]
pub mod surreal_store;
pub mod tools;
pub mod verifier;
pub mod workflow;

pub const CATEGORY: &str = "subagents";

pub const RUNTIME_PLUGIN_ID: &str = "phoenix.subagents.runtime";

pub const RUNTIME_SERVICE_NAME: &str = "phoenix.subagents.runtime";

pub const DELEGATE_TOOL_NAME: &str = "delegate_task";

pub const LIST_TOOL_NAME: &str = "list_subagents";

pub const CONTRIBUTION_PREFIX: &str = "phoenix.subagents.providers";

pub use advanced::{
    advanced_patterns, builtin_scenarios, scenario_registry, A2AHandoff, AgentTrace, BattleRoyale,
    CircuitBreaker, CodeExecutionLoop, ControlPlaneDispatch, CrewFlow, DeadLetterReplay,
    DynamicWorkflow, EvolutionarySearch, GroupChat, GuardrailFilter, GuardrailGate,
    HumanApprovalGate, LoopAgent, Mem0Memory, MemoryCompaction, MultiCriticEnsemble, Negotiation,
    QuorumVoting, RetrievalMemory, Scenario, ScenarioRegistry, SelfConsistency, SelfRefine,
    SessionHandoff, SharedMemoryCoordinator, SpeculativeExecution, SubagentMode, Supervisor, Swarm,
    TournamentDebate, TreeOfThought, WorktreeIsolation,
};
pub use budget::{Budget, BudgetOverride};
pub use config::SubagentsConfig;
pub use error::{SubagentError, SubagentResult};
pub use events::{EventSink, InMemoryEventSink, JournalEntry, NullEventSink, SubagentEvent};
pub use executor::{ClosureExecutor, ExecutorFuture, SubagentExecutor};
pub use lineage::{Lineage, LineageTracker, SharedLineageTracker};
pub use phoenix_core::{RunId, ToolOutput, ToolSpec};
pub use planner::{Assignment, Candidate, KeywordPanelPlanner, PlannedTask, SubagentPlanner};
pub use plugin::{
    SubagentCollectorContributionPlugin, SubagentExecutorContributionPlugin,
    SubagentPlannerContributionPlugin, SubagentPresetContributionPlugin,
    SubagentRecoveryContributionPlugin, SubagentRoleContributionPlugin, SubagentRuntimePlugin,
    SubagentStrategyContributionPlugin, SubagentVerifierContributionPlugin,
    SubagentWorkflowContributionPlugin,
};
#[cfg(feature = "surreal")]
pub use plugin::{SubagentEventSinkService, SubagentRunStoreService, SurrealSubagentStorePlugin};
pub use preset::{BuiltInPresets, SubagentPresetProvider, SubagentPresetSpec};
pub use recovery::{RecoveredKind, RecoveredRun, StoreRecovery, SubagentRecovery};
pub use registry::{Named, TypedRegistry};
pub use role::{narrow_toolsets, BuiltInRoles, RoleSpec, SpecialistRoleProvider};
pub use runtime::{
    builtin_strategy_names, ChildHandle, DurableResultCollector, RuntimeSnapshot,
    SubagentResultCollector, SubagentRuntime,
};
pub use spawn::{
    CancelFlag, ChildContext, ChildResult, ImageRef, ImageRefKind, ProgressReporter, ResolvedSpec,
    RouteHint, SpawnRequest, Usage,
};
pub use state::SubagentState;
pub use store::{InMemorySubagentStore, StoredResult, SubagentRunRecord, SubagentRunStore};
pub use strategy::{
    BatchStrategy, DelegateStrategy, DelegationStrategy, SpawnGate, SpawnStrategy, StrategyKind,
    TransferStrategy,
};
#[cfg(feature = "surreal")]
pub use surreal_store::SurrealSubagentEventSink;
pub use verifier::{
    EvidenceVerifier, OutputSchemaVerifier, SubagentVerifier, Verdict, VerifierChain,
};
pub use workflow::{
    builtin_pattern_names, builtin_patterns, extract_json, workflow_registry, Arena, Blackboard,
    DagWorkflow, Debate, EvaluatorOptimizer, HandoffChain, HierarchicalTeams, MapReduce,
    OrchestratorWorkers, ParallelFanOut, PlanExecute, Reflexion, RouterPattern, SequentialPipeline,
    Voting, WorkerTask, WorkflowPattern, WorkflowRegistry, WorkflowRun, WorkflowStrategy,
};

pub type ChildOutcome = SubagentResult<ChildResult>;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentExtensionKind {
    Preset,
    Role,
    Strategy,
    Planner,
    Executor,
    Verifier,
    Recovery,
    Collector,
}

impl SubagentExtensionKind {
    pub const ALL: &'static [Self] = &[
        Self::Preset,
        Self::Role,
        Self::Strategy,
        Self::Planner,
        Self::Executor,
        Self::Verifier,
        Self::Recovery,
        Self::Collector,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preset => "preset",
            Self::Role => "role",
            Self::Strategy => "strategy",
            Self::Planner => "planner",
            Self::Executor => "executor",
            Self::Verifier => "verifier",
            Self::Recovery => "recovery",
            Self::Collector => "collector",
        }
    }
}

#[async_trait::async_trait]
pub trait SubagentExtension: Send + Sync {
    fn kind(&self) -> SubagentExtensionKind;
    fn id(&self) -> &str;
    fn description(&self) -> &str;

    fn dependencies(&self) -> Vec<String> {
        Vec::new()
    }

    fn requested_permissions(&self) -> std::collections::BTreeSet<String> {
        std::collections::BTreeSet::new()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        if settings.as_object().is_some_and(|object| object.is_empty()) {
            Ok(())
        } else {
            Err("this subagent extension does not accept plugin-specific settings".into())
        }
    }

    async fn activate(&self, _context: phoenix_plugins::PluginContext) -> Result<(), String> {
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        Ok(())
    }

    fn preset_definition(&self) -> Option<SubagentPresetDefinition> {
        None
    }

    fn role_definition(&self) -> Option<SubagentRoleDefinition> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentPresetDefinition {
    pub id: String,
    pub name: String,
    pub description: String,
    pub role: String,
    pub soul: String,
    pub guidelines: Vec<String>,
    pub max_steps: u64,
    pub budget: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentRoleDefinition {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub instruction: String,
}

#[derive(Default)]
pub struct SubagentExtensionRegistry {
    entries: std::sync::RwLock<
        std::collections::BTreeMap<
            (SubagentExtensionKind, String),
            std::sync::Arc<dyn SubagentExtension>,
        >,
    >,
}

impl SubagentExtensionRegistry {
    pub const PLUGIN_ID: &'static str = "phoenix.subagents.extension_registry";
    pub const SERVICE: &'static str = "phoenix.subagents.extension_registry";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, extension: std::sync::Arc<dyn SubagentExtension>) -> Result<(), String> {
        validate_extension(extension.as_ref())?;
        let key = (extension.kind(), extension.id().to_owned());
        let mut entries = self
            .entries
            .write()
            .map_err(|_| "subagent extension registry lock is poisoned".to_string())?;
        if entries.contains_key(&key) {
            return Err(format!(
                "subagent {} extension `{}` is already registered",
                key.0.as_str(),
                key.1
            ));
        }
        entries.insert(key, extension);
        Ok(())
    }

    pub fn unregister(
        &self,
        kind: SubagentExtensionKind,
        id: &str,
        expected: &std::sync::Arc<dyn SubagentExtension>,
    ) -> bool {
        let Ok(mut entries) = self.entries.write() else {
            return false;
        };
        let key = (kind, id.to_owned());
        let owned = entries
            .get(&key)
            .is_some_and(|current| std::sync::Arc::ptr_eq(current, expected));
        if owned {
            entries.remove(&key);
        }
        owned
    }

    pub fn get(
        &self,
        kind: SubagentExtensionKind,
        id: &str,
    ) -> Option<std::sync::Arc<dyn SubagentExtension>> {
        self.entries
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(&(kind, id.to_owned()))
            .cloned()
    }

    pub fn preset(&self, id: &str) -> Option<SubagentPresetDefinition> {
        self.get(SubagentExtensionKind::Preset, id)
            .and_then(|extension| extension.preset_definition())
    }

    pub fn role(&self, id: &str) -> Option<SubagentRoleDefinition> {
        self.get(SubagentExtensionKind::Role, id)
            .and_then(|extension| extension.role_definition())
    }

    pub fn list(&self, kind: Option<SubagentExtensionKind>) -> Vec<SubagentExtensionInfo> {
        let entries = self
            .entries
            .read()
            .unwrap_or_else(|error| error.into_inner());
        entries
            .iter()
            .filter(|((entry_kind, _), _)| kind.is_none_or(|kind| kind == *entry_kind))
            .map(|((kind, _), extension)| SubagentExtensionInfo {
                kind: *kind,
                id: extension.id().to_owned(),
                description: extension.description().to_owned(),
                preset: extension.preset_definition(),
                role: extension.role_definition(),
            })
            .collect()
    }
}

pub struct SubagentExtensionRegistryPlugin {
    manifest: phoenix_plugins::PluginManifest,
    registry: std::sync::Arc<SubagentExtensionRegistry>,
}

impl SubagentExtensionRegistryPlugin {
    pub fn new(registry: std::sync::Arc<SubagentExtensionRegistry>) -> Self {
        let mut manifest = phoenix_plugins::PluginManifest::new(
            SubagentExtensionRegistry::PLUGIN_ID,
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(phoenix_plugins::PluginCategory::new(
            "subagents",
            "extension_registry",
        ));
        manifest
            .capabilities
            .push("subagents.extension_registry".into());
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self { manifest, registry }
    }
}

#[async_trait::async_trait]
impl phoenix_plugins::PhoenixPlugin for SubagentExtensionRegistryPlugin {
    fn manifest(&self) -> phoenix_plugins::PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: phoenix_plugins::PluginContext) -> Result<(), String> {
        context
            .register_service(SubagentExtensionRegistry::SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubagentExtensionInfo {
    pub kind: SubagentExtensionKind,
    pub id: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<SubagentPresetDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<SubagentRoleDefinition>,
}

pub struct SubagentExtensionPlugin {
    extension: std::sync::Arc<dyn SubagentExtension>,
    registry: std::sync::Mutex<Option<std::sync::Arc<SubagentExtensionRegistry>>>,
    manifest: phoenix_plugins::PluginManifest,
}

impl SubagentExtensionPlugin {
    pub const REGISTRY_SERVICE: &'static str = SubagentExtensionRegistry::SERVICE;
    pub const REGISTRY_PLUGIN: &'static str = SubagentExtensionRegistry::PLUGIN_ID;

    pub fn new(extension: std::sync::Arc<dyn SubagentExtension>) -> Result<Self, String> {
        validate_extension(extension.as_ref())?;
        let kind = extension.kind();
        let mut manifest = phoenix_plugins::PluginManifest::new(
            format!("phoenix.subagents.{}.{}", kind.as_str(), extension.id()),
            env!("CARGO_PKG_VERSION"),
        );
        manifest.category = Some(phoenix_plugins::PluginCategory::new(
            "subagents",
            kind.as_str(),
        ));
        manifest.dependencies.push(Self::REGISTRY_PLUGIN.into());
        manifest.dependencies.extend(extension.dependencies());
        manifest.requested_permissions = extension.requested_permissions();
        manifest
            .capabilities
            .push(format!("subagents.{}.{}", kind.as_str(), extension.id()));
        Ok(Self {
            extension,
            registry: std::sync::Mutex::new(None),
            manifest,
        })
    }
}

#[async_trait::async_trait]
impl phoenix_plugins::PhoenixPlugin for SubagentExtensionPlugin {
    fn manifest(&self) -> phoenix_plugins::PluginManifest {
        self.manifest.clone()
    }

    fn validate_settings(&self, settings: &serde_json::Value) -> Result<(), String> {
        self.extension.validate_settings(settings)
    }

    async fn activate(&self, context: phoenix_plugins::PluginContext) -> Result<(), String> {
        let host_registry = context
            .service::<SubagentExtensionRegistry>(Self::REGISTRY_SERVICE)
            .map_err(|error| error.to_string())?;
        {
            let mut registered = self
                .registry
                .lock()
                .map_err(|_| "subagent extension plugin lifecycle lock is poisoned".to_string())?;
            if registered.is_some() {
                return Err(format!(
                    "plugin `{}` is already active in a subagent extension registry",
                    context.plugin_id()
                ));
            }
            *registered = Some(host_registry.clone());
        }
        if let Err(error) = host_registry.register(self.extension.clone()) {
            self.clear_registry();
            return Err(error);
        }
        if let Err(error) = self.extension.activate(context).await {
            if let Err(cleanup_error) = self.extension.deactivate().await {
                tracing::warn!(
                    extension = %self.extension.id(),
                    %cleanup_error,
                    "subagent extension activation rollback failed"
                );
            }
            host_registry.unregister(self.extension.kind(), self.extension.id(), &self.extension);
            self.clear_registry();
            return Err(error);
        }
        Ok(())
    }

    async fn deactivate(&self) -> Result<(), String> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| "subagent extension plugin lifecycle lock is poisoned".to_string())?
            .take();
        let Some(registry) = registry else {
            return Ok(());
        };
        let extension_result = self.extension.deactivate().await;
        registry.unregister(self.extension.kind(), self.extension.id(), &self.extension);
        extension_result
    }
}

impl SubagentExtensionPlugin {
    fn clear_registry(&self) {
        if let Ok(mut registry) = self.registry.lock() {
            *registry = None;
        }
    }
}

fn validate_extension(extension: &dyn SubagentExtension) -> Result<(), String> {
    let id = extension.id();
    let valid_id = !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
        && id.as_bytes()[0].is_ascii_lowercase();
    if !valid_id {
        return Err("subagent extension ID must be 1..=64 lowercase ASCII letters, digits, underscores, or hyphens, beginning with a letter".into());
    }
    if extension.description().trim().is_empty() || extension.description().len() > 2048 {
        return Err("subagent extension description must be 1..=2048 bytes".into());
    }
    match (extension.kind(), extension.preset_definition()) {
        (SubagentExtensionKind::Preset, Some(preset)) => validate_preset(extension.id(), &preset)?,
        (SubagentExtensionKind::Preset, None) => {
            return Err("preset contributions must provide a preset definition".into())
        }
        (_, Some(_)) => {
            return Err("only preset contributions may provide preset definitions".into())
        }
        (_, None) => {}
    }
    match (extension.kind(), extension.role_definition()) {
        (SubagentExtensionKind::Role, Some(role)) => validate_role(extension.id(), &role)?,
        (SubagentExtensionKind::Role, None) => {
            return Err("role contributions must provide a role definition".into())
        }
        (_, Some(_)) => return Err("only role contributions may provide role definitions".into()),
        (_, None) => {}
    }
    Ok(())
}

fn validate_role(extension_id: &str, role: &SubagentRoleDefinition) -> Result<(), String> {
    if role.id != extension_id {
        return Err("role definition ID must match its extension ID".into());
    }
    for (field, value, max_bytes) in [
        ("display_name", role.display_name.as_str(), 128usize),
        ("description", role.description.as_str(), 2048),
        ("instruction", role.instruction.as_str(), 4096),
    ] {
        if value.trim().is_empty() || value.len() > max_bytes {
            return Err(format!(
                "role `{}` field `{field}` must be 1..={max_bytes} bytes",
                role.id
            ));
        }
    }
    Ok(())
}

fn validate_preset(extension_id: &str, preset: &SubagentPresetDefinition) -> Result<(), String> {
    if preset.id != extension_id {
        return Err("preset definition ID must match its extension ID".into());
    }
    for (field, value, max_bytes) in [
        ("name", preset.name.as_str(), 128usize),
        ("description", preset.description.as_str(), 2048),
        ("role", preset.role.as_str(), 64),
        ("soul", preset.soul.as_str(), 16 * 1024),
    ] {
        if value.trim().is_empty() || value.len() > max_bytes {
            return Err(format!(
                "preset `{}` field `{field}` must be 1..={max_bytes} bytes",
                preset.id
            ));
        }
    }
    if preset.max_steps == 0 || preset.guidelines.len() > 128 {
        return Err(format!(
            "preset `{}` must have positive max_steps and at most 128 guidelines",
            preset.id
        ));
    }
    if preset
        .guidelines
        .iter()
        .any(|guideline| guideline.trim().is_empty() || guideline.len() > 4096)
    {
        return Err(format!(
            "preset `{}` guidelines must be 1..=4096 bytes each",
            preset.id
        ));
    }
    if !preset.budget.is_object()
        || serde_json::to_vec(&preset.budget)
            .map(|encoded| encoded.len() > 8192)
            .unwrap_or(true)
    {
        return Err(format!(
            "preset `{}` budget must be a JSON object no larger than 8192 bytes",
            preset.id
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestExtension {
        kind: SubagentExtensionKind,
        id: String,
        description: String,
    }

    #[async_trait::async_trait]
    impl SubagentExtension for TestExtension {
        fn kind(&self) -> SubagentExtensionKind {
            self.kind
        }

        fn id(&self) -> &str {
            &self.id
        }

        fn description(&self) -> &str {
            &self.description
        }
    }

    struct LifecycleExtension(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    #[async_trait::async_trait]
    impl SubagentExtension for LifecycleExtension {
        fn kind(&self) -> SubagentExtensionKind {
            SubagentExtensionKind::Verifier
        }

        fn id(&self) -> &str {
            "evidence"
        }

        fn description(&self) -> &str {
            "Check the child result against requested evidence."
        }

        async fn activate(&self, _context: phoenix_plugins::PluginContext) -> Result<(), String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        async fn deactivate(&self) -> Result<(), String> {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn registry_keys_contributions_by_kind_and_id_and_prevents_duplicates() {
        let registry = SubagentExtensionRegistry::new();
        let planner: std::sync::Arc<dyn SubagentExtension> = std::sync::Arc::new(TestExtension {
            kind: SubagentExtensionKind::Planner,
            id: "hierarchical".into(),
            description: "Decompose a goal into bounded subtasks.".into(),
        });
        registry.register(planner.clone()).unwrap();
        assert!(registry
            .get(SubagentExtensionKind::Planner, "hierarchical")
            .is_some());
        assert!(registry
            .register(std::sync::Arc::new(TestExtension {
                kind: SubagentExtensionKind::Planner,
                id: "hierarchical".into(),
                description: "Duplicate planner.".into(),
            }))
            .is_err());
        assert!(registry.unregister(SubagentExtensionKind::Planner, "hierarchical", &planner));
        assert!(registry
            .get(SubagentExtensionKind::Planner, "hierarchical")
            .is_none());
    }

    #[tokio::test]
    async fn extension_plugin_uses_host_registry_and_runs_lifecycle_hooks() {
        let registry = std::sync::Arc::new(SubagentExtensionRegistry::new());
        let lifecycle_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let extension: std::sync::Arc<dyn SubagentExtension> =
            std::sync::Arc::new(LifecycleExtension(lifecycle_count.clone()));
        let plugin = SubagentExtensionPlugin::new(extension).unwrap();
        let mut set = phoenix_plugins::PluginSet::new();
        let service = phoenix_plugins::SharedServicePlugin::new(
            SubagentExtensionPlugin::REGISTRY_PLUGIN,
            "1.0.0",
            "subagents",
            "registry",
            SubagentExtensionPlugin::REGISTRY_SERVICE,
            registry.clone(),
        )
        .unwrap();
        set.register(std::sync::Arc::new(service)).unwrap();
        set.register(std::sync::Arc::new(plugin)).unwrap();
        let mut service_activation = phoenix_plugins::PluginActivation::default();
        service_activation.grants.insert("services.register".into());
        set.configure(SubagentExtensionPlugin::REGISTRY_PLUGIN, service_activation)
            .unwrap();
        let mut extension_activation = phoenix_plugins::PluginActivation::default();
        extension_activation
            .accessible_services
            .insert(SubagentExtensionPlugin::REGISTRY_SERVICE.into());
        set.configure("phoenix.subagents.verifier.evidence", extension_activation)
            .unwrap();
        let mut host = phoenix_plugins::PluginHost::new();
        set.mount(&mut host).await.unwrap();
        assert!(registry
            .get(SubagentExtensionKind::Verifier, "evidence")
            .is_some());
        assert_eq!(lifecycle_count.load(std::sync::atomic::Ordering::SeqCst), 1);
        host.shutdown().await.unwrap();
        assert!(registry
            .get(SubagentExtensionKind::Verifier, "evidence")
            .is_none());
        assert_eq!(lifecycle_count.load(std::sync::atomic::Ordering::SeqCst), 0);
    }
}
