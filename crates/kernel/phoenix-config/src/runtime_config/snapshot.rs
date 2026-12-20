//! Immutable runtime configuration snapshot.
//!
//! [`RuntimeConfig`] bundles the sections that can change without a rebuild:
//! the model catalog, operator selections, plugin enablement and workspace
//! settings. The value is immutable once built; the coordinator serves it
//! behind an atomic pointer and replaces the whole value on reload, so a
//! reader can never observe a half-applied configuration.
//!
//! Nothing here is wired into `Config::load` or the server yet. Phase 1 only
//! provides the types, the validation gate and the boot adapter.

use std::collections::BTreeMap;
use std::sync::Arc;

use phoenix_core::ProviderKind;
use phoenix_model_config::resolve::ResolvedCatalog;
use phoenix_model_config::schema::{
    AuthType, Capabilities, CostPerMillion, Defaults, ModelEntry, ModelsConfig, OperatorConfig,
    Profile, ProviderEntry, ProvidersConfig, WireProtocol,
};
use phoenix_model_config::validate::validate_all;
use phoenix_plugin_sdk::{is_valid_plugin_id, PluginActivation, PluginComposition};

use crate::{Config, ModelConfig as LegacyModel, ProviderConfig, ToolsetConfig};

/// One reloadable section of the runtime configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    ModelCatalog,
    OperatorSelections,
    PluginEnablement,
    WorkspaceSettings,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::ModelCatalog,
        Section::OperatorSelections,
        Section::PluginEnablement,
        Section::WorkspaceSettings,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Section::ModelCatalog => "model_catalog",
            Section::OperatorSelections => "operator_selections",
            Section::PluginEnablement => "plugin_enablement",
            Section::WorkspaceSettings => "workspace_settings",
        }
    }

    /// Attribute a validation issue to the section that owns its dotted path.
    pub fn for_issue_path(path: &str) -> Section {
        if path.starts_with("operator")
            || path.starts_with("profiles")
            || path.starts_with("profile")
            || path.starts_with("defaults")
        {
            Section::OperatorSelections
        } else {
            // `models`, `providers`, `aliases` and cross-file foreign keys all
            // describe the catalog.
            Section::ModelCatalog
        }
    }
}

impl std::fmt::Display for Section {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One section-scoped validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionError {
    pub section: Section,
    pub reason: String,
}

impl std::fmt::Display for SectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.section, self.reason)
    }
}

/// The model catalog section: the raw editable configs plus the resolved
/// indices built from them.
///
/// The raw `ModelsConfig`/`ProvidersConfig` are kept so the whole candidate
/// can be re-validated before a swap without re-reading the files. All three
/// handles are `Arc`s, so cloning a snapshot is cheap.
#[derive(Debug, Clone)]
pub struct ModelCatalogSection {
    pub models: Arc<ModelsConfig>,
    pub providers: Arc<ProvidersConfig>,
    pub catalog: Arc<ResolvedCatalog>,
}

impl Default for ModelCatalogSection {
    fn default() -> Self {
        let models = ModelsConfig {
            schema_version: 1,
            ..ModelsConfig::default()
        };
        let providers = ProvidersConfig {
            schema_version: 1,
            ..ProvidersConfig::default()
        };
        let catalog = ResolvedCatalog::from_configs(&models, &providers);
        Self {
            models: Arc::new(models),
            providers: Arc::new(providers),
            catalog: Arc::new(catalog),
        }
    }
}

impl ModelCatalogSection {
    /// Build from already-parsed configs. The catalog is derived, not
    /// validated; callers validate the whole snapshot before swapping.
    pub fn new(models: ModelsConfig, providers: ProvidersConfig) -> Self {
        let catalog = ResolvedCatalog::from_configs(&models, &providers);
        Self {
            models: Arc::new(models),
            providers: Arc::new(providers),
            catalog: Arc::new(catalog),
        }
    }

    pub fn len(&self) -> usize {
        self.catalog.len()
    }

    pub fn is_empty(&self) -> bool {
        self.catalog.is_empty()
    }
}

/// Operator model selections (`operator.toml`).
#[derive(Debug, Clone)]
pub struct OperatorSelections {
    pub config: Arc<OperatorConfig>,
}

impl Default for OperatorSelections {
    fn default() -> Self {
        Self {
            config: Arc::new(OperatorConfig {
                schema_version: 1,
                ..OperatorConfig::default()
            }),
        }
    }
}

impl OperatorSelections {
    pub fn new(config: OperatorConfig) -> Self {
        Self {
            config: Arc::new(config),
        }
    }

    /// The active profile, falling back to `default` like the boot bridge.
    pub fn active_profile(&self) -> Option<&Profile> {
        self.config
            .profiles
            .get(&self.config.profile)
            .or_else(|| self.config.profiles.get("default"))
    }

    pub fn default_model(&self) -> Option<&str> {
        self.active_profile()
            .map(|profile| profile.default_model.as_str())
            .filter(|model| !model.trim().is_empty())
    }
}

/// Plugin enablement/activation overrides.
#[derive(Debug, Clone, Default)]
pub struct PluginEnablement {
    pub plugins: BTreeMap<String, PluginActivation>,
}

impl PluginEnablement {
    pub fn enabled(&self, id: &str) -> bool {
        self.plugins.get(id).is_some_and(|plugin| plugin.enabled)
    }
}

/// Workspace-level settings that can change without a restart.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceSettings {
    pub default_model: Option<String>,
    pub plugin_composition: PluginComposition,
    pub toolsets: BTreeMap<String, ToolsetConfig>,
}

/// One immutable snapshot of every reloadable configuration section.
///
/// `version` is assigned by the [`super::ConfigCoordinator`] on swap and is
/// monotonic within a process; `0` means "boot snapshot, never swapped".
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub version: u64,
    pub model_catalog: ModelCatalogSection,
    pub operator: OperatorSelections,
    pub plugins: PluginEnablement,
    pub workspace: WorkspaceSettings,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            version: 0,
            model_catalog: ModelCatalogSection::default(),
            operator: OperatorSelections::default(),
            plugins: PluginEnablement::default(),
            workspace: WorkspaceSettings::default(),
        }
    }
}

impl RuntimeConfig {
    /// Validate the whole candidate as a unit.
    ///
    /// Every issue is returned, not just the first, so a rejected reload can
    /// report the complete fix list. A snapshot that passes this gate is safe
    /// to publish atomically.
    pub fn validate(&self) -> Vec<SectionError> {
        let mut errors = Vec::new();
        for issue in validate_all(
            &self.model_catalog.models,
            &self.model_catalog.providers,
            &self.operator.config,
        ) {
            errors.push(SectionError {
                section: Section::for_issue_path(&issue.path),
                reason: issue.to_string(),
            });
        }
        errors.extend(self.validate_selections());
        errors
    }

    /// The sections that are not the model catalog: workspace selections and
    /// plugin enablement.
    ///
    /// Callers that already hold a catalog validated by the model-config
    /// loader (which owns the typed catalog gate) use this instead of
    /// [`Self::validate`] so the same 9,049 entries are not walked again.
    pub fn validate_selections(&self) -> Vec<SectionError> {
        let mut errors = Vec::new();

        if let Some(model) = self
            .workspace
            .default_model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
        {
            if self.model_catalog.catalog.resolve_alias(model).is_none() {
                errors.push(SectionError {
                    section: Section::WorkspaceSettings,
                    reason: format!(
                        "workspace default_model `{model}` does not resolve in the model catalog"
                    ),
                });
            }
        }

        for id in self.plugins.plugins.keys() {
            if !is_valid_plugin_id(id) {
                errors.push(SectionError {
                    section: Section::PluginEnablement,
                    reason: format!("`{id}` is not a valid plugin id"),
                });
            }
        }

        errors
    }

    /// The sections carried by this snapshot, in stable order.
    pub fn sections(&self) -> [Section; 4] {
        Section::ALL
    }

    /// Adapter for the current boot behaviour: seed a snapshot from a
    /// [`Config`] that `Config::load` already resolved.
    ///
    /// This is intentionally a bridge, not a second loader. The legacy tables
    /// carry the effective model/provider set after the model authority merged
    /// into them, so mapping them back to the typed schema reproduces what
    /// boot is using today. The authoritative full catalog is installed later
    /// by the watcher/service, which owns the raw editable files.
    ///
    /// The returned snapshot has `version = 0` and is trusted as-is: it is
    /// the last-good baseline, not a candidate, so it is never rejected.
    pub fn from_boot(config: &Config) -> RuntimeConfig {
        Self::from_boot_with_catalog(config, None)
    }

    /// [`Self::from_boot`], reusing an already-validated [`ResolvedCatalog`]
    /// when the caller has one (the model-config loader's snapshot). The
    /// legacy tables still supply the raw sections; only the derived catalog
    /// is taken from the caller, so nothing is resolved twice.
    pub fn from_boot_with_catalog(
        config: &Config,
        catalog: Option<Arc<ResolvedCatalog>>,
    ) -> RuntimeConfig {
        let models = ModelsConfig {
            schema_version: 1,
            models: config.models.iter().map(model_entry_from_legacy).collect(),
            aliases: config
                .models
                .iter()
                .flat_map(|model| {
                    model
                        .aliases
                        .iter()
                        .map(move |alias| (alias.clone(), model.id.clone()))
                })
                .collect(),
        };
        let providers = ProvidersConfig {
            schema_version: 1,
            providers: config
                .providers
                .iter()
                .map(provider_entry_from_legacy)
                .collect(),
            shared_env: BTreeMap::new(),
        };
        let catalog =
            catalog.unwrap_or_else(|| Arc::new(ResolvedCatalog::from_configs(&models, &providers)));
        let default_model = config
            .default_model_id()
            .map(str::to_owned)
            .or_else(|| config.default_model.clone());
        let operator = OperatorConfig {
            schema_version: 1,
            profile: "default".to_string(),
            defaults: Defaults {
                default_provider: config
                    .providers
                    .first()
                    .map(|provider| provider.id.clone())
                    .unwrap_or_default(),
                ..Defaults::default()
            },
            profiles: BTreeMap::from([(
                "default".to_string(),
                Profile {
                    default_model: default_model.clone().unwrap_or_default(),
                    eval_model: non_empty(&config.evolution.eval_model),
                    judge_model: non_empty(&config.evolution.judge_model),
                    models: BTreeMap::new(),
                },
            )]),
        };

        RuntimeConfig {
            version: 0,
            model_catalog: ModelCatalogSection {
                models: Arc::new(models),
                providers: Arc::new(providers),
                catalog,
            },
            operator: OperatorSelections::new(operator),
            plugins: PluginEnablement {
                plugins: config.plugins.clone(),
            },
            workspace: WorkspaceSettings {
                default_model,
                plugin_composition: config.plugin_composition.clone(),
                toolsets: config.toolsets.clone(),
            },
        }
    }
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn model_entry_from_legacy(model: &LegacyModel) -> ModelEntry {
    ModelEntry {
        canonical_id: model.id.clone(),
        provider: model.provider.clone(),
        upstream_name: if model.model.is_empty() {
            model.id.clone()
        } else {
            model.model.clone()
        },
        display_name: if model.display_name.is_empty() {
            model.id.clone()
        } else {
            model.display_name.clone()
        },
        context_window: u64::from(model.context_window.unwrap_or(0)),
        max_output_tokens: u64::from(model.max_output_tokens.unwrap_or(0)),
        cost_per_million: CostPerMillion {
            input: model.pricing.input_per_million,
            output: model.pricing.output_per_million,
            ..CostPerMillion::default()
        },
        capabilities: Capabilities::default(),
        tags: model.tags.clone(),
        tiers: Vec::new(),
        enabled: true,
    }
}

fn provider_entry_from_legacy(provider: &ProviderConfig) -> ProviderEntry {
    ProviderEntry {
        id: provider.id.clone(),
        display_name: provider.id.clone(),
        api: String::new(),
        wire_protocol: wire_protocol_from_kind(provider.kind),
        base_url: provider.base_url.clone(),
        api_key_env: None,
        auth_type: AuthType::default(),
        aliases: Vec::new(),
        extra_env: Vec::new(),
        models_url: None,
        timeout_ms: Some(provider.timeout_ms),
        enabled: provider.enabled,
    }
}

fn wire_protocol_from_kind(kind: ProviderKind) -> WireProtocol {
    match kind {
        ProviderKind::OpenAiCompatible => WireProtocol::OpenAiCompatible,
        ProviderKind::Anthropic => WireProtocol::Anthropic,
        ProviderKind::Gemini => WireProtocol::Gemini,
        ProviderKind::Ollama => WireProtocol::Ollama,
    }
}

/// Whether `catalog` resolves every model id and alias the legacy tables name.
///
/// A resolved catalog may stand in for the one the legacy tables would build
/// only when it answers for all of them; a legacy-only entry (a hand-written
/// `[[models]]` in `phoenix.toml`, or the `default-chat` placeholder) means the
/// caller must build from the legacy tables instead.
pub fn catalog_covers_legacy(catalog: &ResolvedCatalog, config: &Config) -> bool {
    config.models.iter().all(|model| {
        catalog.resolve_alias(&model.id).is_some()
            && model
                .aliases
                .iter()
                .all(|alias| catalog.resolve_alias(alias).is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_snapshot() -> RuntimeConfig {
        let models = ModelsConfig {
            schema_version: 1,
            models: vec![ModelEntry {
                canonical_id: "p/m".into(),
                provider: "p".into(),
                upstream_name: "m".into(),
                display_name: "M".into(),
                context_window: 1,
                max_output_tokens: 1,
                cost_per_million: CostPerMillion::default(),
                capabilities: Capabilities::default(),
                tags: Vec::new(),
                tiers: Vec::new(),
                enabled: true,
            }],
            aliases: BTreeMap::new(),
        };
        let providers = ProvidersConfig {
            schema_version: 1,
            providers: vec![ProviderEntry {
                id: "p".into(),
                base_url: "https://example.invalid/v1".into(),
                ..ProviderEntry::default()
            }],
            shared_env: BTreeMap::new(),
        };
        let operator = OperatorConfig {
            schema_version: 1,
            profile: "default".into(),
            defaults: Defaults {
                default_provider: "p".into(),
                ..Defaults::default()
            },
            profiles: BTreeMap::from([(
                "default".into(),
                Profile {
                    default_model: "p/m".into(),
                    ..Profile::default()
                },
            )]),
        };
        RuntimeConfig {
            version: 0,
            model_catalog: ModelCatalogSection::new(models, providers),
            operator: OperatorSelections::new(operator),
            plugins: PluginEnablement::default(),
            workspace: WorkspaceSettings::default(),
        }
    }

    #[test]
    fn a_valid_snapshot_passes_the_unit_gate() {
        assert!(minimal_snapshot().validate().is_empty());
    }

    #[test]
    fn unresolved_workspace_default_is_rejected() {
        let mut snapshot = minimal_snapshot();
        snapshot.workspace.default_model = Some("missing/model".into());
        let errors = snapshot.validate();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].section, Section::WorkspaceSettings);
    }

    #[test]
    fn invalid_plugin_id_is_rejected_in_its_section() {
        let mut snapshot = minimal_snapshot();
        snapshot
            .plugins
            .plugins
            .insert("not a plugin id".into(), PluginActivation::default());
        let errors = snapshot.validate();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].section, Section::PluginEnablement);
    }

    #[test]
    fn boot_adapter_bridges_the_legacy_tables() {
        let mut config = Config::default();
        config.providers.push(ProviderConfig {
            id: "local".into(),
            kind: ProviderKind::Ollama,
            base_url: "http://127.0.0.1:11434".into(),
            ..ProviderConfig::default()
        });
        config.models.push(LegacyModel {
            id: "local/llama".into(),
            provider: "local".into(),
            model: "llama".into(),
            display_name: "Llama".into(),
            aliases: vec!["chat".into()],
            ..LegacyModel::default()
        });
        config.default_model = Some("chat".into());

        let snapshot = RuntimeConfig::from_boot(&config);
        assert_eq!(snapshot.version, 0);
        assert_eq!(snapshot.model_catalog.len(), 1);
        assert_eq!(
            snapshot.model_catalog.catalog.resolve_alias("chat"),
            Some("local/llama")
        );
        assert_eq!(
            snapshot.workspace.default_model.as_deref(),
            Some("local/llama")
        );
        assert_eq!(snapshot.operator.default_model(), Some("local/llama"));
        assert!(snapshot.validate().is_empty(), "{:?}", snapshot.validate());
    }

    #[test]
    fn boot_adapter_tolerates_an_empty_config() {
        let snapshot = RuntimeConfig::from_boot(&Config::default());
        assert!(snapshot.model_catalog.is_empty());
        assert_eq!(snapshot.version, 0);
    }

    #[test]
    fn catalog_coverage_requires_every_legacy_id_and_alias() {
        let mut config = Config::default();
        config.models.push(LegacyModel {
            id: "p/m".into(),
            aliases: vec!["chat".into()],
            ..LegacyModel::default()
        });
        let model_entry = || ModelEntry {
            canonical_id: "p/m".into(),
            provider: "p".into(),
            upstream_name: "m".into(),
            display_name: "M".into(),
            context_window: 1,
            max_output_tokens: 1,
            cost_per_million: CostPerMillion::default(),
            capabilities: Capabilities::default(),
            tags: Vec::new(),
            tiers: Vec::new(),
            enabled: true,
        };

        let without_alias = ResolvedCatalog::from_configs(
            &ModelsConfig {
                schema_version: 1,
                models: vec![model_entry()],
                aliases: BTreeMap::new(),
            },
            &ProvidersConfig::default(),
        );
        assert!(
            !catalog_covers_legacy(&without_alias, &config),
            "a legacy alias the catalog cannot resolve must block reuse"
        );

        let with_alias = ResolvedCatalog::from_configs(
            &ModelsConfig {
                schema_version: 1,
                models: vec![model_entry()],
                aliases: BTreeMap::from([("chat".to_string(), "p/m".to_string())]),
            },
            &ProvidersConfig::default(),
        );
        assert!(catalog_covers_legacy(&with_alias, &config));
    }

    #[test]
    fn boot_adapter_reuses_a_supplied_resolved_catalog() {
        let mut config = Config::default();
        config.default_model = Some("p/m".into());
        let models = ModelsConfig {
            schema_version: 1,
            models: vec![ModelEntry {
                canonical_id: "p/m".into(),
                provider: "p".into(),
                upstream_name: "m".into(),
                display_name: "M".into(),
                context_window: 1,
                max_output_tokens: 1,
                cost_per_million: CostPerMillion::default(),
                capabilities: Capabilities::default(),
                tags: Vec::new(),
                tiers: Vec::new(),
                enabled: true,
            }],
            aliases: BTreeMap::new(),
        };
        let providers = ProvidersConfig {
            schema_version: 1,
            providers: vec![ProviderEntry {
                id: "p".into(),
                base_url: "https://example.invalid/v1".into(),
                ..ProviderEntry::default()
            }],
            shared_env: BTreeMap::new(),
        };
        let supplied = Arc::new(ResolvedCatalog::from_configs(&models, &providers));

        let snapshot = RuntimeConfig::from_boot_with_catalog(&config, Some(Arc::clone(&supplied)));

        assert!(
            Arc::ptr_eq(&snapshot.model_catalog.catalog, &supplied),
            "the boot adapter must keep the validated catalog instead of resolving it again"
        );
    }

    #[test]
    fn selection_validation_reports_workspace_and_plugin_sections() {
        let mut snapshot = minimal_snapshot();
        snapshot.workspace.default_model = Some("missing/model".into());
        snapshot
            .plugins
            .plugins
            .insert("not a plugin id".into(), PluginActivation::default());

        let errors = snapshot.validate_selections();

        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors
            .iter()
            .any(|error| error.section == Section::WorkspaceSettings));
        assert!(errors
            .iter()
            .any(|error| error.section == Section::PluginEnablement));
    }

    #[test]
    fn full_validation_covers_the_catalog_while_selection_validation_does_not() {
        let mut snapshot = minimal_snapshot();
        snapshot.model_catalog = ModelCatalogSection::new(
            ModelsConfig {
                schema_version: 1,
                models: vec![ModelEntry {
                    canonical_id: "p/m".into(),
                    provider: "missing".into(),
                    upstream_name: "m".into(),
                    display_name: "M".into(),
                    context_window: 1,
                    max_output_tokens: 1,
                    cost_per_million: CostPerMillion::default(),
                    capabilities: Capabilities::default(),
                    tags: Vec::new(),
                    tiers: Vec::new(),
                    enabled: true,
                }],
                aliases: BTreeMap::new(),
            },
            ProvidersConfig {
                schema_version: 1,
                ..ProvidersConfig::default()
            },
        );

        assert!(
            snapshot
                .validate()
                .iter()
                .any(|error| error.section == Section::ModelCatalog),
            "the full gate must still reject a catalog with a foreign-key error"
        );
        assert!(
            snapshot.validate_selections().is_empty(),
            "the selection gate must not re-walk an already validated catalog"
        );
    }
}
