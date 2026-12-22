//! Section views over the runtime configuration snapshot.
//!
//! [`ConfigView`] is the read adapter between the immutable [`RuntimeConfig`]
//! snapshot and the boot [`Config`] it replaces. Every getter is
//! snapshot-first and falls back to the boot value only while a section has
//! not migrated (the "adapter before deletion" window described in the
//! integration architecture, §2.1 and §4). Getters return references or `Arc`
//! clones; nothing is parsed, resolved or re-derived on read.
//!
//! [`ConfigView::section_source`] reports provenance only when the caller
//! supplies the merged-source map: the committed snapshot does not carry one,
//! so the default view has no provenance to report.
//!
//! This file is inert until the runtime-config gate (G1) is recorded:
//! `runtime_config/mod.rs` does not declare it yet.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use phoenix_model_config::resolve::ResolvedCatalog;
use phoenix_model_config::schema::{ModelsConfig, OperatorConfig, ProvidersConfig};
use phoenix_plugin_sdk::{PluginActivation, PluginComposition};

use super::precedence::LayerSource;
use super::snapshot::{
    ModelCatalogSection, OperatorSelections, PluginEnablement, RuntimeConfig, Section,
    WorkspaceSettings,
};
use crate::{Config, ModelConfig as LegacyModel, ToolsetConfig};

/// Where a section value came from, mirroring the migration adapter table
/// (architecture §4.1).
///
/// `Snapshot` owns the value (an `Arc` clone or a cheap owned map);
/// `Boot`/`RestartBound` borrow from the boot [`Config`]. A call site never
/// branches on the variant: it asks the view.
#[derive(Debug, Clone)]
pub enum SectionSource<'a, T> {
    /// Fully migrated: the snapshot owns the value.
    Snapshot(T),
    /// Not migrated: the boot config still owns the value.
    Boot(&'a T),
    /// Documented exception: boot is the only correct source (ports, database,
    /// migrations, compiled flags).
    RestartBound(&'a T),
}

impl<'a, T> SectionSource<'a, T> {
    pub fn is_snapshot(&self) -> bool {
        matches!(self, SectionSource::Snapshot(_))
    }

    pub fn is_restart_bound(&self) -> bool {
        matches!(self, SectionSource::RestartBound(_))
    }

    /// The snapshot value, when the section is migrated.
    pub fn snapshot(&self) -> Option<&T> {
        match self {
            SectionSource::Snapshot(value) => Some(value),
            SectionSource::Boot(_) | SectionSource::RestartBound(_) => None,
        }
    }

    /// The boot value, for `Boot` and `RestartBound` sections.
    pub fn legacy(&self) -> Option<&'a T> {
        match self {
            SectionSource::Boot(value) | SectionSource::RestartBound(value) => Some(*value),
            SectionSource::Snapshot(_) => None,
        }
    }
}

/// Model table source for the migration adapter.
///
/// The snapshot and the boot config use different schemas, so this view keeps
/// both shapes instead of pretending they are one type.
#[derive(Debug, Clone)]
pub enum ModelSource<'a> {
    Snapshot(Arc<ModelsConfig>),
    Boot(&'a [LegacyModel]),
}

impl<'a> ModelSource<'a> {
    #[must_use]
    pub fn is_snapshot(&self) -> bool {
        matches!(self, ModelSource::Snapshot(_))
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<&Arc<ModelsConfig>> {
        match self {
            ModelSource::Snapshot(models) => Some(models),
            ModelSource::Boot(_) => None,
        }
    }

    #[must_use]
    pub fn boot(&self) -> Option<&'a [LegacyModel]> {
        match self {
            ModelSource::Boot(models) => Some(*models),
            ModelSource::Snapshot(_) => None,
        }
    }
}

/// Per-plugin activation merged snapshot-first over the boot table.
///
/// The merge is per key, exactly like [`super::precedence::resolve_layers`]:
/// a snapshot entry overrides only that plugin id, and every other id keeps
/// the boot activation (or stays absent when neither layer sets it).
#[derive(Debug, Clone, Copy)]
pub struct PluginSource<'a> {
    snapshot: Option<&'a PluginEnablement>,
    boot: &'a BTreeMap<String, PluginActivation>,
}

impl<'a> PluginSource<'a> {
    /// The snapshot plugin section, when one is installed.
    #[must_use]
    pub fn snapshot(&self) -> Option<&'a PluginEnablement> {
        self.snapshot
    }

    /// The boot plugin table.
    #[must_use]
    pub fn boot(&self) -> &'a BTreeMap<String, PluginActivation> {
        self.boot
    }

    /// Activation for `id`: snapshot first, then boot, per key.
    #[must_use]
    pub fn activation(&self, id: &str) -> Option<&'a PluginActivation> {
        if let Some(snapshot) = self.snapshot {
            if let Some(activation) = snapshot.plugins.get(id) {
                return Some(activation);
            }
        }
        self.boot.get(id)
    }

    /// Enabled flag with the same per-key merge; a missing id is disabled,
    /// matching [`PluginEnablement::enabled`].
    #[must_use]
    pub fn enabled(&self, id: &str) -> bool {
        self.activation(id)
            .is_some_and(|activation| activation.enabled)
    }

    /// Merged iteration: snapshot entries in id order, then boot-only entries
    /// in id order. Allocation-free; use [`Self::activation`] for lookup.
    pub fn iter(&self) -> impl Iterator<Item = (&'a str, &'a PluginActivation)> {
        let snapshot = self.snapshot.map(|plugin| &plugin.plugins);
        let snapshot_entries = snapshot
            .into_iter()
            .flat_map(|plugins| plugins.iter())
            .map(|(id, activation)| (id.as_str(), activation));
        let boot_entries = self
            .boot
            .iter()
            .filter(move |(id, _)| snapshot.is_none_or(|plugins| !plugins.contains_key(*id)))
            .map(|(id, activation)| (id.as_str(), activation));
        snapshot_entries.chain(boot_entries)
    }
}

/// Snapshot-first section adapter with a boot fallback.
#[derive(Debug, Clone)]
pub struct ConfigView<'a> {
    snapshot: Option<Arc<RuntimeConfig>>,
    boot: &'a Config,
    sources: Option<&'a BTreeMap<Section, LayerSource>>,
}

impl<'a> ConfigView<'a> {
    /// Build a view over an optional snapshot and the boot config.
    #[must_use]
    pub fn new(snapshot: Option<Arc<RuntimeConfig>>, boot: &'a Config) -> Self {
        Self {
            snapshot,
            boot,
            sources: None,
        }
    }

    /// Attach merged-section provenance (the map a future `resolve_layers`
    /// returns). The committed snapshot carries none of its own.
    #[must_use]
    pub fn with_sources(mut self, sources: &'a BTreeMap<Section, LayerSource>) -> Self {
        self.sources = Some(sources);
        self
    }

    /// The installed snapshot, if any.
    #[must_use]
    pub fn snapshot(&self) -> Option<&RuntimeConfig> {
        self.snapshot.as_deref()
    }

    /// Provenance of `section`, when the caller supplied a source map.
    #[must_use]
    pub fn section_source(&self, section: Section) -> Option<LayerSource> {
        self.sources
            .and_then(|sources| sources.get(&section).copied())
    }

    /// The model catalog section, when a snapshot is installed.
    #[must_use]
    pub fn model_catalog(&self) -> Option<&ModelCatalogSection> {
        self.snapshot
            .as_deref()
            .map(|snapshot| &snapshot.model_catalog)
    }

    /// The raw model table: the snapshot's `Arc` when present, never a default.
    #[must_use]
    pub fn models(&self) -> Option<Arc<ModelsConfig>> {
        self.model_catalog()
            .map(|section| Arc::clone(&section.models))
    }

    /// The raw provider table: the snapshot's `Arc` when present.
    #[must_use]
    pub fn providers(&self) -> Option<Arc<ProvidersConfig>> {
        self.model_catalog()
            .map(|section| Arc::clone(&section.providers))
    }

    /// The resolved catalog: the snapshot's `Arc` when present.
    #[must_use]
    pub fn catalog(&self) -> Option<Arc<ResolvedCatalog>> {
        self.model_catalog()
            .map(|section| Arc::clone(&section.catalog))
    }

    /// Model table with the boot fallback, for call sites that have not
    /// migrated yet.
    #[must_use]
    pub fn model_source(&self) -> ModelSource<'a> {
        match self.models() {
            Some(models) => ModelSource::Snapshot(models),
            None => ModelSource::Boot(self.boot.models.as_slice()),
        }
    }

    /// The operator selections section, when a snapshot is installed.
    #[must_use]
    pub fn operator(&self) -> Option<&OperatorSelections> {
        self.snapshot.as_deref().map(|snapshot| &snapshot.operator)
    }

    /// The raw operator config: the snapshot's `Arc` when present.
    #[must_use]
    pub fn operator_config(&self) -> Option<&OperatorConfig> {
        self.operator().map(|operator| operator.config.as_ref())
    }

    /// Per-plugin activation, merged snapshot-first over the boot table.
    #[must_use]
    pub fn plugins(&self) -> PluginSource<'_> {
        PluginSource {
            snapshot: self.snapshot.as_deref().map(|snapshot| &snapshot.plugins),
            boot: &self.boot.plugins,
        }
    }

    /// The workspace settings section, when a snapshot is installed.
    #[must_use]
    pub fn workspace(&self) -> Option<&WorkspaceSettings> {
        self.snapshot.as_deref().map(|snapshot| &snapshot.workspace)
    }

    /// Effective default model: workspace, then operator, then boot.
    ///
    /// The boot arm uses [`Config::default_model_id`] first so an alias is
    /// resolved exactly like the rest of boot, and falls back to the raw
    /// `default_model` string only when it does not resolve.
    pub fn default_model(&self) -> Option<Cow<'_, str>> {
        if let Some(snapshot) = self.snapshot.as_deref() {
            if let Some(model) = snapshot
                .workspace
                .default_model
                .as_deref()
                .map(str::trim)
                .filter(|model| !model.is_empty())
            {
                return Some(Cow::Borrowed(model));
            }
            if let Some(model) = snapshot.operator.default_model() {
                return Some(Cow::Borrowed(model));
            }
        }
        if let Some(model) = self.boot.default_model_id() {
            return Some(Cow::Borrowed(model));
        }
        self.boot.default_model.as_deref().map(Cow::Borrowed)
    }

    /// Plugin composition: the snapshot value when installed, else boot.
    #[must_use]
    pub fn plugin_composition(&self) -> SectionSource<'_, PluginComposition> {
        match self.workspace() {
            Some(workspace) => SectionSource::Snapshot(workspace.plugin_composition.clone()),
            None => SectionSource::Boot(&self.boot.plugin_composition),
        }
    }

    /// Toolset table: the snapshot value when installed, else boot.
    #[must_use]
    pub fn toolsets(&self) -> SectionSource<'_, BTreeMap<String, ToolsetConfig>> {
        match self.workspace() {
            Some(workspace) => SectionSource::Snapshot(workspace.toolsets.clone()),
            None => SectionSource::Boot(&self.boot.toolsets),
        }
    }
}

#[cfg(test)]
mod tests {
    use phoenix_model_config::schema::{Defaults, Profile};

    use super::*;

    fn activation(enabled: bool) -> PluginActivation {
        PluginActivation {
            enabled,
            ..PluginActivation::default()
        }
    }

    fn operator(default_model: &str) -> OperatorSelections {
        OperatorSelections::new(OperatorConfig {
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
        })
    }

    #[test]
    fn section_views_read_the_snapshot_arcs_by_identity() {
        let snapshot = Arc::new(RuntimeConfig::default());
        let boot = Config::default();
        let view = ConfigView::new(Some(Arc::clone(&snapshot)), &boot);

        let models = view.models().expect("snapshot models");
        assert!(Arc::ptr_eq(&models, &snapshot.model_catalog.models));
        let providers = view.providers().expect("snapshot providers");
        assert!(Arc::ptr_eq(&providers, &snapshot.model_catalog.providers));
        let catalog = view.catalog().expect("snapshot catalog");
        assert!(Arc::ptr_eq(&catalog, &snapshot.model_catalog.catalog));
        assert!(std::ptr::eq(
            view.operator().expect("snapshot operator"),
            &raw const snapshot.operator
        ));
        assert!(std::ptr::eq(
            view.workspace().expect("snapshot workspace"),
            &raw const snapshot.workspace
        ));
    }

    #[test]
    fn an_absent_snapshot_yields_none_not_a_default() {
        let boot = Config::default();
        let view = ConfigView::new(None, &boot);

        assert!(view.snapshot().is_none());
        assert!(view.models().is_none());
        assert!(view.providers().is_none());
        assert!(view.catalog().is_none());
        assert!(view.operator().is_none());
        assert!(view.operator_config().is_none());
        assert!(view.workspace().is_none());
        assert_eq!(view.default_model(), None);
    }

    #[test]
    fn plugin_lookup_merges_per_key_with_the_snapshot_first() {
        let boot = Config {
            plugins: BTreeMap::from([
                ("alpha".to_string(), activation(true)),
                ("beta".to_string(), activation(true)),
            ]),
            ..Config::default()
        };
        let mut snapshot = RuntimeConfig::default();
        snapshot
            .plugins
            .plugins
            .insert("alpha".into(), activation(false));
        snapshot
            .plugins
            .plugins
            .insert("gamma".into(), activation(true));
        let snapshot = Arc::new(snapshot);

        let view = ConfigView::new(Some(Arc::clone(&snapshot)), &boot);
        let plugins = view.plugins();

        assert!(!plugins.enabled("alpha"), "the snapshot disables alpha");
        assert!(plugins.enabled("beta"), "an untouched boot value is kept");
        assert!(plugins.enabled("gamma"), "the snapshot adds gamma");
        assert!(!plugins.enabled("missing"), "a missing id is disabled");
        assert!(std::ptr::eq(
            plugins.activation("alpha").expect("alpha"),
            snapshot.plugins.plugins.get("alpha").expect("alpha")
        ));
        assert!(std::ptr::eq(
            plugins.activation("beta").expect("beta"),
            boot.plugins.get("beta").expect("beta")
        ));

        let ids: Vec<&str> = plugins.iter().map(|(id, _)| id).collect();
        assert_eq!(
            ids,
            vec!["alpha", "gamma", "beta"],
            "snapshot entries first, then boot-only entries"
        );
    }

    #[test]
    fn default_model_prefers_workspace_then_operator_then_boot() {
        let boot = Config {
            default_model: Some("boot/model".into()),
            ..Config::default()
        };

        let mut snapshot = RuntimeConfig {
            operator: operator("operator/model"),
            ..RuntimeConfig::default()
        };
        let view = ConfigView::new(Some(Arc::new(snapshot.clone())), &boot);
        assert_eq!(view.default_model().as_deref(), Some("operator/model"));

        snapshot.workspace.default_model = Some("workspace/model".into());
        let view = ConfigView::new(Some(Arc::new(snapshot)), &boot);
        assert_eq!(view.default_model().as_deref(), Some("workspace/model"));

        let view = ConfigView::new(None, &boot);
        assert_eq!(view.default_model().as_deref(), Some("boot/model"));
    }

    #[test]
    fn model_source_is_snapshot_first_and_boot_only_without_one() {
        let boot = Config {
            models: vec![LegacyModel {
                id: "boot/model".into(),
                ..LegacyModel::default()
            }],
            ..Config::default()
        };
        let view = ConfigView::new(None, &boot);
        match view.model_source() {
            ModelSource::Boot(models) => assert_eq!(models.len(), 1),
            ModelSource::Snapshot(_) => panic!("no snapshot is installed"),
        }

        let snapshot = Arc::new(RuntimeConfig::default());
        let view = ConfigView::new(Some(Arc::clone(&snapshot)), &boot);
        match view.model_source() {
            ModelSource::Snapshot(models) => {
                assert!(Arc::ptr_eq(&models, &snapshot.model_catalog.models));
            }
            ModelSource::Boot(_) => panic!("a snapshot is installed"),
        }
    }

    #[test]
    fn workspace_sections_report_their_source() {
        let boot = Config::default();
        let view = ConfigView::new(None, &boot);
        assert!(matches!(view.plugin_composition(), SectionSource::Boot(_)));
        assert!(matches!(view.toolsets(), SectionSource::Boot(_)));

        let view = ConfigView::new(Some(Arc::new(RuntimeConfig::default())), &boot);
        assert!(matches!(
            view.plugin_composition(),
            SectionSource::Snapshot(_)
        ));
        assert!(matches!(view.toolsets(), SectionSource::Snapshot(_)));
    }

    #[test]
    fn section_source_reports_only_supplied_provenance() {
        let boot = Config::default();
        let sources = BTreeMap::from([(Section::PluginEnablement, LayerSource::AdminApi)]);

        let view = ConfigView::new(None, &boot).with_sources(&sources);
        assert_eq!(
            view.section_source(Section::PluginEnablement),
            Some(LayerSource::AdminApi)
        );
        assert_eq!(view.section_source(Section::ModelCatalog), None);

        let without = ConfigView::new(None, &boot);
        assert_eq!(without.section_source(Section::PluginEnablement), None);
    }
}
