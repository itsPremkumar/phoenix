//! Immutable resolution indices over the validated configs.
//!
//! Construction is pure and cheap enough to do off-lock during a reload; the
//! resulting catalog is meant to be wrapped in an `Arc` and swapped atomically
//! by the owning config service. No IO and no environment access here.

use std::collections::BTreeMap;

use crate::schema::{ModelEntry, ModelsConfig, OperatorConfig, ProviderEntry, ProvidersConfig};
use crate::validate::{validate_all, ConfigIssue};

/// Why a catalog could not be built from a candidate config.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("candidate model configuration is invalid: {0:?}")]
    Invalid(Vec<ConfigIssue>),
}

/// Alias -> canonical, provider -> entry, and model -> entry indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedCatalog {
    alias_to_canonical: BTreeMap<String, String>,
    provider_alias_to_id: BTreeMap<String, String>,
    providers: BTreeMap<String, ProviderEntry>,
    models: BTreeMap<String, ModelEntry>,
}

impl ResolvedCatalog {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Infallible construction from already-validated configs. Duplicate ids
    /// are last-wins; aliases that do not name a known canonical id are
    /// ignored. Use a `TryFrom` constructor when the config has not been
    /// validated yet.
    #[must_use]
    pub fn from_configs(models: &ModelsConfig, providers: &ProvidersConfig) -> Self {
        let mut catalog = Self::default();

        for provider in &providers.providers {
            catalog
                .providers
                .insert(provider.id.clone(), provider.clone());
            for alias in &provider.aliases {
                catalog
                    .provider_alias_to_id
                    .insert(alias.clone(), provider.id.clone());
            }
        }

        for model in &models.models {
            catalog
                .models
                .insert(model.canonical_id.clone(), model.clone());
        }

        for (alias, target) in &models.aliases {
            if catalog.models.contains_key(target) {
                catalog
                    .alias_to_canonical
                    .insert(alias.clone(), target.clone());
            }
        }
        // A canonical id always wins over an alias of the same spelling.
        for id in catalog.models.keys() {
            catalog.alias_to_canonical.remove(id);
        }

        catalog
    }

    /// Resolve either an alias or a canonical id to a canonical id.
    #[must_use]
    pub fn resolve_alias<'a>(&'a self, alias_or_id: &'a str) -> Option<&'a str> {
        if let Some(canonical) = self.alias_to_canonical.get(alias_or_id) {
            return Some(canonical.as_str());
        }
        if self.models.contains_key(alias_or_id) {
            return Some(alias_or_id);
        }
        None
    }

    /// Look up a model by alias or canonical id.
    #[must_use]
    pub fn model_for(&self, alias_or_id: &str) -> Option<&ModelEntry> {
        self.resolve_alias(alias_or_id)
            .and_then(|canonical| self.models.get(canonical))
    }

    /// Direct canonical-id lookup (never treats the input as an alias).
    #[must_use]
    pub fn model_by_id(&self, canonical_id: &str) -> Option<&ModelEntry> {
        self.models.get(canonical_id)
    }

    /// Look up a provider by id or by one of its declared aliases.
    pub fn provider_for(&self, id_or_alias: &str) -> Option<&ProviderEntry> {
        let id = self
            .provider_alias_to_id
            .get(id_or_alias)
            .map_or(id_or_alias, String::as_str);
        self.providers.get(id)
    }

    /// Direct provider-id lookup (never treats the input as an alias).
    #[must_use]
    pub fn provider_by_id(&self, id: &str) -> Option<&ProviderEntry> {
        self.providers.get(id)
    }

    #[must_use]
    pub fn aliases(&self) -> &BTreeMap<String, String> {
        &self.alias_to_canonical
    }

    #[must_use]
    pub fn models(&self) -> &BTreeMap<String, ModelEntry> {
        &self.models
    }

    #[must_use]
    pub fn providers(&self) -> &BTreeMap<String, ProviderEntry> {
        &self.providers
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.models.is_empty() && self.providers.is_empty()
    }

    /// Number of canonical models in the catalog.
    #[must_use]
    pub fn len(&self) -> usize {
        self.models.len()
    }
}

impl From<(&ModelsConfig, &ProvidersConfig)> for ResolvedCatalog {
    fn from((models, providers): (&ModelsConfig, &ProvidersConfig)) -> Self {
        Self::from_configs(models, providers)
    }
}

impl From<(ModelsConfig, ProvidersConfig)> for ResolvedCatalog {
    fn from((models, providers): (ModelsConfig, ProvidersConfig)) -> Self {
        Self::from_configs(&models, &providers)
    }
}

/// Validate before building. Used on candidate configs before an atomic swap.
impl TryFrom<(&ModelsConfig, &ProvidersConfig, &OperatorConfig)> for ResolvedCatalog {
    type Error = ResolveError;

    fn try_from(
        (models, providers, operator): (&ModelsConfig, &ProvidersConfig, &OperatorConfig),
    ) -> Result<Self, Self::Error> {
        let issues = validate_all(models, providers, operator);
        if !issues.is_empty() {
            return Err(ResolveError::Invalid(issues));
        }
        Ok(Self::from_configs(models, providers))
    }
}

impl TryFrom<(ModelsConfig, ProvidersConfig, OperatorConfig)> for ResolvedCatalog {
    type Error = ResolveError;

    fn try_from(
        (models, providers, operator): (ModelsConfig, ProvidersConfig, OperatorConfig),
    ) -> Result<Self, Self::Error> {
        Self::try_from((&models, &providers, &operator))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn models() -> ModelsConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "models": [{
                "canonical_id": "openai/gpt-4o-mini",
                "provider": "openrouter",
                "upstream_name": "openai/gpt-4o-mini",
                "display_name": "GPT-4o mini",
                "context_window": 128_000,
                "max_output_tokens": 16384,
                "cost_per_million": { "input": 0.15, "output": 0.60 },
                "enabled": true
            }],
            "aliases": { "chat": "openai/gpt-4o-mini" }
        }))
        .unwrap()
    }

    fn providers() -> ProvidersConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "providers": [{
                "id": "openrouter",
                "base_url": "https://openrouter.ai/api/v1",
                "api_key_env": "OPENROUTER_API_KEY",
                "wire_protocol": "openai_compatible",
                "aliases": ["or"]
            }]
        }))
        .unwrap()
    }

    fn operator() -> OperatorConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "profile": "default",
            "defaults": { "default_provider": "openrouter" },
            "profiles": {
                "default": { "default_model": "chat", "eval_model": "chat" }
            }
        }))
        .unwrap()
    }

    #[test]
    fn resolves_aliases_and_canonical_ids() {
        let catalog = ResolvedCatalog::from_configs(&models(), &providers());
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog.resolve_alias("chat"), Some("openai/gpt-4o-mini"));
        assert_eq!(
            catalog.resolve_alias("openai/gpt-4o-mini"),
            Some("openai/gpt-4o-mini")
        );
        assert_eq!(catalog.resolve_alias("unknown"), None);

        let model = catalog
            .model_for("chat")
            .expect("alias must resolve to a model");
        assert_eq!(model.canonical_id, "openai/gpt-4o-mini");
        assert!(catalog.model_by_id("openai/gpt-4o-mini").is_some());
        assert!(catalog.model_for("unknown").is_none());
    }

    #[test]
    fn resolves_providers_by_id_and_alias() {
        let catalog = ResolvedCatalog::from_configs(&models(), &providers());
        let by_id = catalog.provider_by_id("openrouter").expect("provider id");
        let by_alias = catalog.provider_for("or").expect("provider alias");
        assert_eq!(by_id.id, by_alias.id);
        assert_eq!(
            by_id.wire_protocol,
            crate::schema::WireProtocol::OpenAiCompatible
        );
        assert!(catalog.provider_for("unknown").is_none());
    }

    #[test]
    fn indices_are_btree_ordered_and_accessible() {
        let catalog = ResolvedCatalog::from_configs(&models(), &providers());
        assert_eq!(catalog.aliases().len(), 1);
        assert_eq!(catalog.models().len(), 1);
        assert_eq!(catalog.providers().len(), 1);
        assert!(!catalog.is_empty());
        assert!(ResolvedCatalog::new().is_empty());
    }

    #[test]
    fn len_is_runtime_derived_from_loaded_models() {
        let mut models = models();
        let catalog = ResolvedCatalog::from_configs(&models, &providers());
        assert_eq!(catalog.len(), catalog.models().len());

        // A watcher reload that adds a model must move the count with it: the
        // count is a property of the loaded catalog, not a compiled constant.
        let mut added = models.models[0].clone();
        added.canonical_id = "openai/gpt-4o".into();
        models.models.push(added);
        let reloaded = ResolvedCatalog::from_configs(&models, &providers());
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded.len(), reloaded.models().len());
    }

    #[test]
    fn from_tuple_constructs_without_validation() {
        let catalog: ResolvedCatalog = (&models(), &providers()).into();
        assert_eq!(catalog.resolve_alias("chat"), Some("openai/gpt-4o-mini"));

        let catalog: ResolvedCatalog = (models(), providers()).into();
        assert!(catalog.model_for("chat").is_some());
    }

    #[test]
    fn try_from_rejects_invalid_candidate() {
        let mut bad_models = models();
        bad_models.models[0].provider = "missing-provider".into();
        let error = ResolvedCatalog::try_from((&bad_models, &providers(), &operator()))
            .expect_err("invalid candidate must be rejected");
        match error {
            ResolveError::Invalid(issues) => {
                assert!(issues.iter().any(|i| i.code == "E_FK_PROVIDER_MISSING"));
            }
        }
    }

    #[test]
    fn try_from_accepts_valid_candidate() {
        let catalog = ResolvedCatalog::try_from((&models(), &providers(), &operator()))
            .expect("valid candidate must build");
        assert!(catalog.model_for("chat").is_some());

        let owned = ResolvedCatalog::try_from((models(), providers(), operator()))
            .expect("owned valid candidate must build");
        assert_eq!(owned.len(), 1);
    }

    #[test]
    fn unresolvable_aliases_are_skipped_by_infallible_constructor() {
        let mut bad_models = models();
        bad_models
            .aliases
            .insert("broken".into(), "not/a/model".into());
        let catalog = ResolvedCatalog::from_configs(&bad_models, &providers());
        assert_eq!(catalog.resolve_alias("broken"), None);
    }
}
