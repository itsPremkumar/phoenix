//! Layer precedence for the runtime configuration.
//!
//! Highest precedence first:
//!
//! 1. [`LayerSource::AdminApi`] - runtime writes, audited and persisted
//! 2. [`LayerSource::Environment`] - `PHOENIX_*` overrides
//! 3. [`LayerSource::OperatorConfig`] - `operator.toml`
//! 4. [`LayerSource::WorkspaceConfig`] - `phoenix.toml`
//! 5. [`LayerSource::RepoDefaults`] - `config/models.toml`, `config/providers.toml`
//!
//! Merge is section-level: a higher layer overrides only what it sets. The
//! model catalog, provider table and operator selections are whole-section
//! values; plugin enablement merges per plugin id and workspace settings merge
//! per field. [`resolve_layers`] is pure - no IO, no environment access - so
//! precedence is testable without touching the process.

use std::collections::BTreeMap;
use std::fmt;

use phoenix_model_config::resolve::ResolvedCatalog;
use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, ProvidersConfig};
use phoenix_model_config::validate::validate_all;
use phoenix_plugin_sdk::{PluginActivation, PluginComposition};

use super::snapshot::{
    ModelCatalogSection, OperatorSelections, PluginEnablement, RuntimeConfig, Section,
    WorkspaceSettings,
};
use crate::ToolsetConfig;

/// Where a configuration layer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LayerSource {
    /// `config/models.toml` + `config/providers.toml`.
    RepoDefaults,
    /// `phoenix.toml`.
    WorkspaceConfig,
    /// `operator.toml`.
    OperatorConfig,
    /// `PHOENIX_*` environment overrides.
    Environment,
    /// Runtime writes through the admin API.
    AdminApi,
}

impl LayerSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            LayerSource::RepoDefaults => "repo_defaults",
            LayerSource::WorkspaceConfig => "workspace_config",
            LayerSource::OperatorConfig => "operator_config",
            LayerSource::Environment => "environment",
            LayerSource::AdminApi => "admin_api",
        }
    }
}

impl fmt::Display for LayerSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One source's contribution. Every field is optional: an absent field leaves
/// the lower layer's value untouched.
#[derive(Debug, Clone, Default)]
pub struct Layer {
    pub models: Option<ModelsConfig>,
    pub providers: Option<ProvidersConfig>,
    pub operator: Option<OperatorConfig>,
    /// Per-plugin overrides; merged by plugin id.
    pub plugins: BTreeMap<String, PluginActivation>,
    pub workspace: WorkspaceOverrides,
}

/// Workspace fields a layer may override.
#[derive(Debug, Clone, Default)]
pub struct WorkspaceOverrides {
    pub default_model: Option<String>,
    pub plugin_composition: Option<PluginComposition>,
    /// Per-toolset overrides; merged by toolset name.
    pub toolsets: BTreeMap<String, ToolsetConfig>,
}

impl Layer {
    /// Environment layer from the real process environment. Non-Unicode
    /// entries are read lossily rather than panicking.
    #[must_use]
    pub fn from_env() -> Layer {
        Self::from_vars(std::env::vars_os().map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        }))
    }

    /// Pure environment layer: only the documented `PHOENIX_*` variables are
    /// interpreted, so tests can inject a fake environment.
    ///
    /// - `PHOENIX_DEFAULT_MODEL` overrides the workspace default model
    /// - `PHOENIX_ENABLE_PLUGINS` / `PHOENIX_DISABLE_PLUGINS` are comma lists;
    ///   when a plugin appears in both, disable wins
    pub fn from_vars<I, K, V>(vars: I) -> Layer
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let vars: BTreeMap<String, String> = vars
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        let mut layer = Layer::default();

        if let Some(model) = vars
            .get("PHOENIX_DEFAULT_MODEL")
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
        {
            layer.workspace.default_model = Some(model.to_string());
        }

        for (key, enabled) in [
            ("PHOENIX_ENABLE_PLUGINS", true),
            ("PHOENIX_DISABLE_PLUGINS", false),
        ] {
            let Some(list) = vars.get(key) else {
                continue;
            };
            for id in list.split(',').map(str::trim).filter(|id| !id.is_empty()) {
                let activation = layer.plugins.entry(id.to_string()).or_default();
                activation.enabled = enabled;
            }
        }

        layer
    }
}

/// Every layer, named by source. Precedence is applied by
/// [`resolve_layers`]; field order here is irrelevant.
#[derive(Debug, Clone, Default)]
pub struct ConfigLayers {
    pub admin: Layer,
    pub environment: Layer,
    pub operator: Layer,
    pub workspace: Layer,
    pub repo_defaults: Layer,
}

impl ConfigLayers {
    /// All layers, highest precedence first.
    #[must_use]
    pub fn in_precedence_order(&self) -> [(LayerSource, &Layer); 5] {
        [
            (LayerSource::AdminApi, &self.admin),
            (LayerSource::Environment, &self.environment),
            (LayerSource::OperatorConfig, &self.operator),
            (LayerSource::WorkspaceConfig, &self.workspace),
            (LayerSource::RepoDefaults, &self.repo_defaults),
        ]
    }
}

/// A layer-scoped resolution error, reported when a candidate is rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerError {
    pub layer: LayerSource,
    pub section: Section,
    pub reason: String,
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} layer, {}: {}", self.layer, self.section, self.reason)
    }
}

/// Merge all layers and validate the result as one unit.
///
/// On success the returned snapshot has `version = 0`; the coordinator stamps
/// the monotonic version when it publishes it.
///
/// # Errors
///
/// Returns one [`LayerError`] per validation issue, attributed to the layer
/// that supplied the offending value.
pub fn resolve_layers(layers: &ConfigLayers) -> Result<RuntimeConfig, Vec<LayerError>> {
    let mut merged = Merged::default();
    // Lowest precedence first so each higher layer overwrites only its fields.
    for (source, layer) in layers.in_precedence_order().into_iter().rev() {
        merged.apply(source, layer);
    }

    let mut errors = Vec::new();
    for issue in validate_all(&merged.models, &merged.providers, &merged.operator) {
        let section = Section::for_issue_path(&issue.path);
        errors.push(LayerError {
            layer: merged.source_for(section),
            section,
            reason: issue.to_string(),
        });
    }

    let catalog = ResolvedCatalog::from_configs(&merged.models, &merged.providers);
    if let Some(model) = merged
        .workspace
        .default_model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        if catalog.resolve_alias(model).is_none() {
            errors.push(LayerError {
                layer: merged.source_for(Section::WorkspaceSettings),
                section: Section::WorkspaceSettings,
                reason: format!("default_model `{model}` does not resolve in the model catalog"),
            });
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    // `validate_all` above is exactly the gate `ResolvedCatalog::try_from`
    // would re-run, so building from the validated configs cannot fail.
    Ok(RuntimeConfig {
        version: 0,
        model_catalog: ModelCatalogSection {
            models: merged.models.into(),
            providers: merged.providers.into(),
            catalog: catalog.into(),
        },
        operator: OperatorSelections::new(merged.operator),
        plugins: PluginEnablement {
            plugins: merged.plugins,
        },
        workspace: merged.workspace,
    })
}

#[derive(Default)]
struct Merged {
    models: ModelsConfig,
    providers: ProvidersConfig,
    operator: OperatorConfig,
    plugins: BTreeMap<String, PluginActivation>,
    workspace: WorkspaceSettings,
    sources: BTreeMap<Section, LayerSource>,
}

impl Merged {
    fn apply(&mut self, source: LayerSource, layer: &Layer) {
        if let Some(models) = &layer.models {
            self.models = models.clone();
            self.sources.insert(Section::ModelCatalog, source);
        }
        if let Some(providers) = &layer.providers {
            self.providers = providers.clone();
            self.sources.insert(Section::ModelCatalog, source);
        }
        if let Some(operator) = &layer.operator {
            self.operator = operator.clone();
            self.sources.insert(Section::OperatorSelections, source);
        }
        if !layer.plugins.is_empty() {
            for (id, activation) in &layer.plugins {
                self.plugins.insert(id.clone(), activation.clone());
            }
            self.sources.insert(Section::PluginEnablement, source);
        }
        if layer.workspace.default_model.is_some() {
            self.workspace
                .default_model
                .clone_from(&layer.workspace.default_model);
            self.sources.insert(Section::WorkspaceSettings, source);
        }
        if let Some(composition) = &layer.workspace.plugin_composition {
            self.workspace.plugin_composition = composition.clone();
            self.sources.insert(Section::WorkspaceSettings, source);
        }
        if !layer.workspace.toolsets.is_empty() {
            for (name, toolset) in &layer.workspace.toolsets {
                self.workspace
                    .toolsets
                    .insert(name.clone(), toolset.clone());
            }
            self.sources.insert(Section::WorkspaceSettings, source);
        }
    }

    fn source_for(&self, section: Section) -> LayerSource {
        self.sources
            .get(&section)
            .copied()
            .unwrap_or(LayerSource::RepoDefaults)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_model_config::schema::{
        Capabilities, CostPerMillion, Defaults, ModelEntry, Profile, ProviderEntry,
    };

    fn models_with_aliases(aliases: &[&str]) -> ModelsConfig {
        ModelsConfig {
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
            aliases: aliases
                .iter()
                .map(|alias| ((*alias).to_string(), "p/m".to_string()))
                .collect(),
        }
    }

    fn providers() -> ProvidersConfig {
        ProvidersConfig {
            schema_version: 1,
            providers: vec![ProviderEntry {
                id: "p".into(),
                base_url: "https://example.invalid/v1".into(),
                ..ProviderEntry::default()
            }],
            shared_env: BTreeMap::new(),
        }
    }

    fn operator(default_model: &str) -> OperatorConfig {
        OperatorConfig {
            schema_version: 1,
            profile: "default".into(),
            defaults: Defaults {
                default_provider: "p".into(),
                ..Defaults::default()
            },
            profiles: BTreeMap::from([(
                "default".into(),
                Profile {
                    default_model: default_model.into(),
                    ..Profile::default()
                },
            )]),
        }
    }

    fn base_layers() -> ConfigLayers {
        let mut layers = ConfigLayers::default();
        layers.repo_defaults.models = Some(models_with_aliases(&["a", "b", "c", "d", "e"]));
        layers.repo_defaults.providers = Some(providers());
        layers.operator.operator = Some(operator("p/m"));
        layers
    }

    fn activation(enabled: bool) -> PluginActivation {
        PluginActivation {
            enabled,
            ..PluginActivation::default()
        }
    }

    #[test]
    fn every_layer_overrides_the_one_below_it() {
        let mut layers = base_layers();
        layers.workspace.workspace.default_model = Some("a".into());
        layers.operator.workspace.default_model = Some("b".into());
        layers.environment.workspace.default_model = Some("c".into());
        layers.admin.workspace.default_model = Some("d".into());

        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(resolved.workspace.default_model.as_deref(), Some("d"));

        // Removing the top layer exposes the next one, proving the chain.
        layers.admin = Layer::default();
        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(resolved.workspace.default_model.as_deref(), Some("c"));
        layers.environment = Layer::default();
        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(resolved.workspace.default_model.as_deref(), Some("b"));
        layers.operator.workspace = WorkspaceOverrides::default();
        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(resolved.workspace.default_model.as_deref(), Some("a"));
    }

    #[test]
    fn partial_layers_merge_section_by_section() {
        let mut layers = base_layers();
        layers.workspace.workspace.plugin_composition = Some(PluginComposition::default());
        layers
            .environment
            .plugins
            .insert("alpha".into(), activation(true));

        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(
            resolved.model_catalog.len(),
            1,
            "catalog from repo defaults"
        );
        assert_eq!(resolved.operator.default_model(), Some("p/m"));
        assert!(resolved.plugins.enabled("alpha"));
        // The plugin layer must not have wiped the workspace layer.
        assert_eq!(
            resolved.workspace.plugin_composition,
            PluginComposition::default()
        );
    }

    #[test]
    fn plugin_maps_merge_per_key_and_the_higher_layer_wins() {
        let mut layers = base_layers();
        layers
            .repo_defaults
            .plugins
            .insert("a".into(), activation(true));
        layers
            .repo_defaults
            .plugins
            .insert("b".into(), activation(true));
        layers.admin.plugins.insert("a".into(), activation(false));
        layers.admin.plugins.insert("c".into(), activation(true));

        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert!(!resolved.plugins.enabled("a"), "admin disables a");
        assert!(resolved.plugins.enabled("b"), "untouched lower value kept");
        assert!(resolved.plugins.enabled("c"), "admin adds c");
    }

    #[test]
    fn invalid_candidate_reports_the_owning_layer_and_section() {
        let mut layers = base_layers();
        layers.operator.operator = Some(operator("p/missing"));

        let errors = resolve_layers(&layers).expect_err("missing model must be rejected");
        assert!(
            errors
                .iter()
                .any(|error| error.section == Section::OperatorSelections
                    && error.layer == LayerSource::OperatorConfig),
            "{errors:?}"
        );
    }

    #[test]
    fn unresolved_workspace_default_is_attributed_to_workspace() {
        let mut layers = base_layers();
        layers.workspace.workspace.default_model = Some("nope".into());

        let errors = resolve_layers(&layers).expect_err("unresolved default must be rejected");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].section, Section::WorkspaceSettings);
        assert_eq!(errors[0].layer, LayerSource::WorkspaceConfig);
    }

    #[test]
    fn environment_layer_understands_only_documented_variables() {
        let layer = Layer::from_vars([
            ("PHOENIX_DEFAULT_MODEL", "p/m"),
            ("PHOENIX_ENABLE_PLUGINS", "alpha, beta"),
            ("PHOENIX_DISABLE_PLUGINS", "beta,gamma"),
            ("UNRELATED", "ignored"),
        ]);
        assert_eq!(layer.workspace.default_model.as_deref(), Some("p/m"));
        assert!(layer.plugins["alpha"].enabled);
        assert!(!layer.plugins["beta"].enabled, "disable wins over enable");
        assert!(!layer.plugins["gamma"].enabled);
    }

    #[test]
    fn an_empty_environment_layer_changes_nothing() {
        let layers = base_layers();
        let resolved = resolve_layers(&layers).expect("layers resolve");
        assert_eq!(resolved.workspace.default_model, None);
        assert!(resolved.plugins.plugins.is_empty());
    }
}
