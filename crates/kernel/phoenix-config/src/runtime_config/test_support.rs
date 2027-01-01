use std::collections::BTreeMap;

use phoenix_model_config::schema::{
    Capabilities, CostPerMillion, Defaults, ModelEntry, ModelsConfig, OperatorConfig, Profile,
    ProviderEntry, ProvidersConfig,
};

use super::snapshot::{
    ModelCatalogSection, OperatorSelections, PluginEnablement, RuntimeConfig, WorkspaceSettings,
};

pub(crate) fn valid_runtime_config() -> RuntimeConfig {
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
