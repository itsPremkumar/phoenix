#[macro_use]
mod macros;

use std::{
    collections::HashMap,
    path::Path,
    str::FromStr,
    sync::{Arc, OnceLock},
};

use anyhow::Result;
use serde::{Deserialize, Deserializer, Serialize};

/// Legacy embedded provider directory removed in Wave 3. Provider metadata
/// now loads at runtime from `config/providers.toml` via ModelConfigHandle;
/// this empty stub keeps old call sites compiling during the transition.
pub static FIXED_PROVIDERS: &str = "";

pub(crate) mod declarative_providers {
    use super::*;

    expose_declarative_providers!(
        aigateway,
        aimlapi,
        alibaba,
        atomic_chat,
        celeris,
        cerebras,
        deepseek,
        empiriolabs,
        eurouter,
        fireworks,
        friendli,
        futurmix,
        groq,
        iflytek,
        iflytek_astron,
        inception,
        ionet,
        llama_swap,
        lmstudio,
        lynkr,
        meta,
        minimax,
        mistral,
        moonshot,
        nearai,
        novita,
        nvidia,
        ollama_cloud,
        omlx,
        opencode_go,
        opencode_zen,
        opper,
        orcarouter,
        ovhcloud,
        perplexity,
        pleumrouter,
        routstr,
        sakana,
        saladcloud,
        saygm,
        scaleway,
        tanzu,
        tensorix,
        together,
        trustedrouter,
        venice,
        vercel_ai_gateway,
        zai,
        zai_coding_plan,
        zhipu,
    );
}

use crate::providers::{
    anthropic,
    api_client::TlsConfig,
    base::{ModelInfo, Provider},
    ollama, openai,
};

/// V2 flag (`PHOENIX_MODEL_CONFIG_V2 = off | shadow | on`, plan §7). The
/// runtime provider overlay is on by default; only an explicit `off` keeps the
/// legacy path for one release. `shadow` is an alias of `on`.
const MODEL_CONFIG_V2_ENV: &str = "PHOENIX_MODEL_CONFIG_V2";

fn v2_enabled() -> bool {
    v2_enabled_from(std::env::var(MODEL_CONFIG_V2_ENV).ok().as_deref())
}

fn v2_enabled_from(value: Option<&str>) -> bool {
    // Default on; `on`/`shadow`/unset all use the service overlay. Only `off`
    // restores the legacy include_dir!/catalog path for one release.
    !value.is_some_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

/// Seam for the planned `ModelConfigHandle` service (architecture plan §5.2/§5.4:
/// `phoenix.model-config`, registered via `ServiceKey` and gated by
/// `services.read`). The service owner implements this by handing the JSON form
/// of the `providers.toml` half of its `snapshot()` to callers that need a
/// provider overlay.
///
/// INTEGRATION RISK: until `ModelConfigHandle` lands, no service adapter is
/// registered here; `fixed_provider_configs()` therefore keeps using the
/// legacy on-disk/embedded catalog. This trait deliberately avoids importing a
/// type that does not exist yet, so there is no competing provider registry.
pub trait ProviderOverlaySource {
    /// JSON serialization of the service's `providers.toml` data, or `None`
    /// when no runtime config is available (which selects the legacy fallback).
    fn providers_overlay_json(&self) -> Option<String>;
}

impl<T: ProviderOverlaySource + ?Sized> ProviderOverlaySource for &T {
    fn providers_overlay_json(&self) -> Option<String> {
        (**self).providers_overlay_json()
    }
}

impl<T: ProviderOverlaySource + ?Sized> ProviderOverlaySource for std::sync::Arc<T> {
    fn providers_overlay_json(&self) -> Option<String> {
        (**self).providers_overlay_json()
    }
}

/// Concrete service adapter: serializes the `providers.toml` half of the
/// `phoenix.model-config` snapshot (plan §5.2) into the overlay JSON format.
/// Reading `snapshot()` clones only `Arc`s under a short lock; no half-built
/// config can be observed. Composition registers the handle under
/// `MODEL_CONFIG_SERVICE` and calls [`set_runtime_overlay_source`] with the
/// same `Arc`; when it is not registered, callers have no source and keep the
/// on-disk / embedded fallback.
impl ProviderOverlaySource for phoenix_config::model_config::service::ModelConfigHandle {
    fn providers_overlay_json(&self) -> Option<String> {
        let snapshot = self.snapshot();
        let providers: Vec<_> = snapshot.catalog.providers().values().collect();
        serde_json::to_string(&providers).ok()
    }
}

/// Process-wide seam for the `phoenix.model-config` service. Registered once at
/// composition; readers do not need a plugin context to reach the overlay.
static RUNTIME_OVERLAY_SOURCE: OnceLock<Arc<dyn ProviderOverlaySource + Send + Sync>> =
    OnceLock::new();

/// Registers the runtime provider-overlay source. Returns `false` if a source
/// was already installed (first registration wins; no half-built swap).
pub fn set_runtime_overlay_source(source: Arc<dyn ProviderOverlaySource + Send + Sync>) -> bool {
    RUNTIME_OVERLAY_SOURCE.set(source).is_ok()
}

fn runtime_overlay_source() -> Option<&'static (dyn ProviderOverlaySource + Send + Sync)> {
    RUNTIME_OVERLAY_SOURCE.get().map(|source| source.as_ref())
}

/// Legacy provider definitions: the on-disk catalog is preferred; when it
/// yields at least one definition it is returned verbatim. Otherwise the
/// embedded `FIXED_PROVIDERS` (`include_dir!`) definitions are used, unchanged,
/// as the safety net. This is the fallback only when no service overlay is
/// registered (or V2 is explicitly off); the embed is never deleted in this
/// wave.
fn fixed_provider_configs_base() -> anyhow::Result<Vec<DeclarativeProviderConfig>> {
    crate::declarative_loader::provider_configs_preferring_catalog()
}

/// Returns the provider definitions used by production call sites.
///
/// Default path: the editable `config/providers.toml` data exposed by the
/// `phoenix.model-config` service wins when composition registered a source.
/// `include_dir!`/on-disk catalog definitions are the fallback when no service
/// is present or V2 is explicitly `off`. Ordering of untouched providers is
/// preserved.
pub fn fixed_provider_configs() -> anyhow::Result<Vec<DeclarativeProviderConfig>> {
    if v2_enabled() {
        if let Some(source) = runtime_overlay_source() {
            return fixed_provider_configs_with_overlay(source, true);
        }
    }
    fixed_provider_configs_base()
}

/// Embedded provider definitions only (`include_dir!`).
///
/// Deprecated as an authority: with `PHOENIX_MODEL_CONFIG_V2=on`, the
/// `providers.toml` data exposed by the `phoenix.model-config` service via
/// [`ProviderOverlaySource`] wins. This remains the fallback when the service
/// is absent or the on-disk catalog is empty. It deliberately does not consult
/// the config catalog so the loader can fall back without recursing into
/// [`fixed_provider_configs`].
pub(crate) fn embedded_provider_configs() -> anyhow::Result<Vec<DeclarativeProviderConfig>> {
    declarative_providers::fixed_provider_configs()
}

pub fn fixed_provider_config_entries() -> Vec<(&'static str, &'static str)> {
    declarative_providers::fixed_provider_config_entries()
}

/// Converts service-supplied `providers.toml` data into the existing
/// [`DeclarativeProviderConfig`] type. Two shapes are accepted to keep the
/// adapter resilient while the Wave 1 service is landing:
///
/// 1. full `DeclarativeProviderConfig` records (current bundled JSON shape);
/// 2. planned TOML records: `id`, `base_url`, `api_key_env`, `wire_protocol`,
///    `display_name`, `timeout_ms`, optional `models`, etc. (plan §4.2).
///
/// An envelope object `{"providers": [...]}` and a bare array are both valid.
/// COMPATIBILITY RISK: the service's exact serialization is not defined yet;
/// if it differs, update this one adapter rather than adding a second provider
/// type. No secret values are read here — only the env-var *name*.
pub fn parse_provider_overlay(catalog_json: &str) -> Result<Vec<DeclarativeProviderConfig>> {
    let value: serde_json::Value = serde_json::from_str(catalog_json)
        .map_err(|error| anyhow::anyhow!("invalid runtime provider overlay: {error}"))?;
    let providers = match &value {
        serde_json::Value::Array(_) => &value,
        serde_json::Value::Object(_) => value
            .get("providers")
            .ok_or_else(|| anyhow::anyhow!("runtime provider overlay has no `providers` array"))?,
        _ => anyhow::bail!("runtime provider overlay must be an array or an object"),
    };
    let Some(entries) = providers.as_array() else {
        anyhow::bail!("runtime provider overlay `providers` field must be an array");
    };
    entries
        .iter()
        .map(|entry| {
            match serde_json::from_value::<DeclarativeProviderConfig>(entry.clone()) {
                Ok(config) => Ok(config),
                Err(_) => provider_from_toml_record(entry),
            }
        })
        .collect()
}

fn provider_from_toml_record(entry: &serde_json::Value) -> Result<DeclarativeProviderConfig> {
    let text = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
    let id = text("id")
        .or_else(|| text("name"))
        .ok_or_else(|| anyhow::anyhow!("runtime provider record has no `id`"))?;
    let base_url = text("base_url")
        .ok_or_else(|| anyhow::anyhow!("runtime provider `{id}` has no `base_url`"))?;
    let wire = text("wire_protocol")
        .or_else(|| text("api"))
        .unwrap_or("openai_compatible")
        .to_ascii_lowercase();
    // Unknown wire labels (e.g. `gemini`) fall back to the OpenAI-compatible
    // engine rather than rejecting the entire overlay: the typed protocol
    // authority is `providers.toml`, and this is only a provider-construction
    // adapter. One unfamiliar label must not disable the whole runtime config.
    let engine = ProviderEngine::from_str(&wire).unwrap_or(ProviderEngine::OpenAI);
    let api_key_env = text("api_key_env").unwrap_or_default().to_string();
    let models: Vec<ModelInfo> = entry
        .get("models")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect();
    let headers: Option<HashMap<String, String>> = entry
        .get("headers")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok());
    let mut config = DeclarativeProviderConfig {
        name: id.to_string(),
        preserves_thinking: should_preserve_thinking_by_default(&engine),
        engine,
        display_name: text("display_name").unwrap_or(id).to_string(),
        description: text("description").map(str::to_string),
        api_key_env,
        base_url: base_url.to_string(),
        models,
        headers,
        session_id_header_override: None,
        timeout_seconds: entry
            .get("timeout_ms")
            .and_then(serde_json::Value::as_u64)
            .map(|millis| millis / 1_000),
        supports_streaming: None,
        requires_auth: entry
            .get("auth_type")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|auth| auth != "none"),
        catalog_provider_id: None,
        base_path: None,
        env_vars: None,
        auth: None,
        dynamic_models: None,
        skip_canonical_filtering: false,
        model_doc_link: None,
        setup_steps: Vec::new(),
        toolshim: false,
        emit_clear_thinking: false,
        setup: None,
    };
    resolve_config(&mut config)?;
    Ok(config)
}

/// Overlay semantics: a runtime entry with an existing id replaces that entry
/// in place; new ids are appended. The embedded/catalog order of untouched
/// providers is preserved so this remains an additive change.
pub fn merge_provider_overlays(
    base: Vec<DeclarativeProviderConfig>,
    overlay: Vec<DeclarativeProviderConfig>,
) -> Vec<DeclarativeProviderConfig> {
    let mut merged = base;
    for mut entry in overlay {
        if let Some(existing) = merged.iter_mut().find(|config| config.id() == entry.id()) {
            std::mem::swap(existing, &mut entry);
        } else {
            merged.push(entry);
        }
    }
    merged
}

/// Runtime overlay loader. With `runtime_source == false` this is exactly the
/// legacy fallback ([`fixed_provider_configs_base`]). With it true — the
/// default at composition — the service's `providers.toml` overlay replaces
/// matching embedded providers by id and adds new ones; a missing/empty/invalid
/// overlay keeps the legacy path (last-good).
pub fn fixed_provider_configs_with_overlay<S: ProviderOverlaySource + ?Sized>(
    source: &S,
    runtime_source: bool,
) -> Result<Vec<DeclarativeProviderConfig>> {
    if !runtime_source {
        return fixed_provider_configs_base();
    }
    let Some(json) = source.providers_overlay_json() else {
        return fixed_provider_configs_base();
    };
    match parse_provider_overlay(&json) {
        Ok(overlay) if !overlay.is_empty() => Ok(merge_provider_overlays(
            fixed_provider_configs_base()?,
            overlay,
        )),
        Ok(_) => fixed_provider_configs_base(),
        Err(error) => {
            tracing::warn!(%error, "runtime provider overlay rejected; using legacy providers");
            fixed_provider_configs_base()
        }
    }
}

/// Composition entry point that reads `PHOENIX_MODEL_CONFIG_V2` itself.
pub fn fixed_provider_configs_from_service<S: ProviderOverlaySource + ?Sized>(
    source: &S,
) -> Result<Vec<DeclarativeProviderConfig>> {
    fixed_provider_configs_with_overlay(source, v2_enabled())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvVarConfig {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    pub primary: Option<bool>,
    pub description: Option<String>,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderEngine {
    #[serde(alias = "openai_compatible")]
    OpenAI,
    #[serde(alias = "ollama_compatible")]
    Ollama,
    #[serde(alias = "anthropic_compatible")]
    Anthropic,
}

impl FromStr for ProviderEngine {
    type Err = anyhow::Error;

    fn from_str(engine: &str) -> Result<Self> {
        match engine.trim().to_lowercase().as_str() {
            "openai" | "openai_compatible" => Ok(Self::OpenAI),
            "anthropic" | "anthropic_compatible" => Ok(Self::Anthropic),
            "ollama" | "ollama_compatible" => Ok(Self::Ollama),
            _ => Err(anyhow::anyhow!("Invalid provider type: {}", engine)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_refresh_interval")]
    pub refresh_interval: u64,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    #[serde(default)]
    pub cwd: Option<String>,
}

fn default_refresh_interval() -> u64 {
    3600
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeclarativeProviderConfig {
    pub name: String,
    pub engine: ProviderEngine,
    pub display_name: String,
    pub description: Option<String>,
    #[serde(default)]
    pub api_key_env: String,
    pub base_url: String,
    pub models: Vec<ModelInfo>,
    pub headers: Option<HashMap<String, String>>,
    #[serde(default)]
    pub session_id_header_override: Option<String>,
    pub timeout_seconds: Option<u64>,
    pub supports_streaming: Option<bool>,
    #[serde(default = "default_requires_auth")]
    pub requires_auth: bool,
    #[serde(default)]
    pub catalog_provider_id: Option<String>,
    #[serde(default)]
    pub base_path: Option<String>,
    #[serde(default)]
    pub env_vars: Option<Vec<EnvVarConfig>>,
    #[serde(default)]
    pub auth: Option<AuthConfig>,
    #[serde(default)]
    pub dynamic_models: Option<bool>,
    #[serde(default)]
    pub skip_canonical_filtering: bool,
    #[serde(default, deserialize_with = "deserialize_non_empty_string")]
    pub model_doc_link: Option<String>,
    #[serde(default)]
    pub setup_steps: Vec<String>,
    #[serde(default)]
    pub toolshim: bool,
    #[serde(default)]
    pub preserves_thinking: bool,
    #[serde(default)]
    pub emit_clear_thinking: bool,
    #[serde(default)]
    pub setup: Option<phoenix_provider_types::canonical::catalog::ProviderSetupMetadata>,
}

fn default_requires_auth() -> bool {
    true
}

pub fn should_preserve_thinking_by_default(engine: &ProviderEngine) -> bool {
    matches!(engine, ProviderEngine::OpenAI)
}

fn deserialize_non_empty_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt: Option<String> = Option::deserialize(deserializer)?;
    Ok(opt.filter(|s| !s.trim().is_empty()))
}

impl DeclarativeProviderConfig {
    pub fn id(&self) -> &str {
        &self.name
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn models(&self) -> &[ModelInfo] {
        &self.models
    }

    pub fn validate_auth(&self) -> anyhow::Result<()> {
        if self.auth.is_some() && !self.api_key_env.is_empty() {
            anyhow::bail!(
                "Provider '{}' sets both `api_key_env` and `auth.command`; these are mutually exclusive.",
                self.name
            );
        }
        Ok(())
    }
}

pub trait KeyResolver {
    type Error: std::error::Error + Send + Sync + 'static;

    fn resolve_key(&self, key: &str) -> std::result::Result<String, Self::Error>;
}

pub struct EnvKeyResolver;

impl EnvKeyResolver {
    pub fn new() -> Self {
        EnvKeyResolver {}
    }
}

impl Default for EnvKeyResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyResolver for EnvKeyResolver {
    type Error = std::env::VarError;

    fn resolve_key(&self, key: &str) -> std::result::Result<String, Self::Error> {
        std::env::var(key)
    }
}

fn expand_env_vars(template: &str, env_vars: &[EnvVarConfig]) -> Result<String> {
    let mut result = template.to_string();

    for var in env_vars {
        let placeholder = format!("${{{}}}", var.name);
        if !result.contains(&placeholder) {
            continue;
        }

        let value = match std::env::var(&var.name) {
            Ok(value) => value,
            Err(_) => match &var.default {
                Some(default) => default.clone(),
                None if var.required => {
                    anyhow::bail!("Required environment variable {} is not set", var.name)
                }
                None => continue,
            },
        };

        result = result.replace(&placeholder, &value);
    }

    Ok(result)
}

fn resolve_config(config: &mut DeclarativeProviderConfig) -> Result<()> {
    if let Some(env_vars) = &config.env_vars {
        config.base_url = expand_env_vars(&config.base_url, env_vars)?;

        for var in env_vars {
            if var.name.ends_with("_STREAMING") {
                let value = std::env::var(&var.name)
                    .ok()
                    .or_else(|| var.default.clone())
                    .map(|value| value.eq_ignore_ascii_case("true"));
                if let Some(value) = value {
                    config.supports_streaming = Some(value);
                }
            }
        }
    }

    Ok(())
}

pub fn deserialize_provider_config(json: &str) -> Result<DeclarativeProviderConfig> {
    let raw: serde_json::Value = serde_json::from_str(json)?;
    let preserves_thinking_was_set = raw.get("preserves_thinking").is_some();
    let mut config: DeclarativeProviderConfig = serde_json::from_value(raw)?;

    if !preserves_thinking_was_set {
        config.preserves_thinking = should_preserve_thinking_by_default(&config.engine);
    }

    Ok(config)
}

fn config_from_json(json: &str) -> Result<DeclarativeProviderConfig> {
    let mut config = deserialize_provider_config(json)?;
    resolve_config(&mut config)?;
    Ok(config)
}

pub fn load_custom_providers(dir: &Path) -> Result<Vec<DeclarativeProviderConfig>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    std::fs::read_dir(dir)?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "json").then_some(path)
        })
        .map(|path| {
            let content = std::fs::read_to_string(&path)?;
            deserialize_provider_config(&content)
                .map_err(|e| anyhow::anyhow!("Failed to parse {}: {}", path.display(), e))
        })
        .collect()
}

pub fn from_json(
    json: &str,
    tls_config: Option<TlsConfig>,
    key_resolver: impl KeyResolver,
) -> Result<Box<dyn Provider>> {
    let config = config_from_json(json)?;

    match config.engine {
        ProviderEngine::OpenAI => openai::from_declarative_config(config, tls_config, key_resolver)
            .map(|provider| Box::new(provider.build()) as Box<dyn Provider>),
        ProviderEngine::Ollama => ollama::from_declarative_config(config, tls_config, key_resolver)
            .map(|provider| Box::new(provider.build()) as Box<dyn Provider>),
        ProviderEngine::Anthropic => {
            anthropic::from_declarative_config(config, tls_config, key_resolver)
                .map(|provider| Box::new(provider.build()) as Box<dyn Provider>)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashSet;

    fn model_json() -> serde_json::Value {
        json!({
            "name": "test-model",
            "context_limit": 4096,
            "input_token_cost": null,
            "output_token_cost": null,
            "currency": null,
            "supports_cache_control": null,
            "reasoning": false
        })
    }

    #[test]
    fn provider_engine_deserializes_compatible_aliases() {
        let openai: DeclarativeProviderConfig = serde_json::from_value(json!({
            "name": "test-openai",
            "engine": "openai_compatible",
            "display_name": "Test OpenAI",
            "base_url": "http://localhost:1234",
            "models": [model_json()]
        }))
        .unwrap();
        assert_eq!(openai.engine, ProviderEngine::OpenAI);

        let anthropic: DeclarativeProviderConfig = serde_json::from_value(json!({
            "name": "test-anthropic",
            "engine": "anthropic_compatible",
            "display_name": "Test Anthropic",
            "base_url": "http://localhost:1234",
            "models": [model_json()]
        }))
        .unwrap();
        assert_eq!(anthropic.engine, ProviderEngine::Anthropic);

        let ollama: DeclarativeProviderConfig = serde_json::from_value(json!({
            "name": "test-ollama",
            "engine": "ollama_compatible",
            "display_name": "Test Ollama",
            "base_url": "http://localhost:11434",
            "models": [model_json()]
        }))
        .unwrap();
        assert_eq!(ollama.engine, ProviderEngine::Ollama);
    }

    #[test]
    fn groq_json_disables_thinking_preservation() {
        let config = deserialize_provider_config(crate::providers::groq::JSON)
            .expect("groq.json should parse");

        assert!(!config.preserves_thinking);
    }

    #[test]
    fn setup_metadata_rejects_unknown_fields() {
        let mut definition: serde_json::Value =
            serde_json::from_str(crate::providers::groq::JSON).unwrap();
        definition["setup"]["description"] = json!("This field would be ignored");

        let error = deserialize_provider_config(&definition.to_string()).unwrap_err();

        assert!(error.to_string().contains("unknown field `description`"));
    }

    fn placeholder_var_names(template: &str) -> Vec<String> {
        template
            .split("${")
            .skip(1)
            .filter_map(|chunk| chunk.split_once('}'))
            .map(|(name, _)| name.to_string())
            .collect()
    }

    fn validate_provider_id(id: &str) -> Result<()> {
        let mut chars = id.chars();
        let Some(first) = chars.next() else {
            anyhow::bail!("Invalid provider id: provider id cannot be empty");
        };

        if !(first.is_ascii_lowercase() || first.is_ascii_digit() || first == '_') {
            anyhow::bail!("Invalid provider id: {id}");
        }

        if chars.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-')
        {
            Ok(())
        } else {
            anyhow::bail!("Invalid provider id: {id}")
        }
    }

    #[test]
    fn expose_declarative_providers_enumerates_all_bundled_json_files() {
        let enumerated: HashSet<_> = fixed_provider_config_entries()
            .into_iter()
            .map(|(path, _)| path.to_string())
            .collect();
        let bundled: HashSet<_> = FIXED_PROVIDERS
            .files()
            .filter(|file| file.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .map(|file| {
                file.path()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();

        assert_eq!(enumerated, bundled);
    }

    #[test]
    fn all_bundled_providers_are_valid() {
        let mut seen_ids = HashSet::new();

        for (path, json) in fixed_provider_config_entries() {
            let config = deserialize_provider_config(json)
                .unwrap_or_else(|e| panic!("{path} failed to parse: {e}"));

            validate_provider_id(config.id())
                .unwrap_or_else(|e| panic!("{path} has an invalid provider id: {e}"));
            assert!(
                seen_ids.insert(config.id().to_string()),
                "{path} has a duplicate provider id: {}",
                config.id()
            );
            assert!(!config.base_url.is_empty(), "{path} has an empty base_url");

            if config.dynamic_models == Some(false) {
                assert!(
                    !config.models.is_empty(),
                    "{path} disables dynamic_models but lists no static models"
                );
            }

            let declared: HashSet<&str> = config
                .env_vars
                .iter()
                .flatten()
                .map(|v| v.name.as_str())
                .collect();
            let templates = std::iter::once(config.base_url.as_str())
                .chain(config.base_path.as_deref())
                .chain(
                    config
                        .headers
                        .iter()
                        .flat_map(|h| h.values())
                        .map(String::as_str),
                );
            for template in templates {
                for var in placeholder_var_names(template) {
                    assert!(
                        declared.contains(var.as_str()),
                        "{path} references ${{{var}}} but declares no matching env_var"
                    );
                }
            }
        }

        assert!(!seen_ids.is_empty(), "no bundled providers were found");
    }

    #[test]
    fn opencode_go_overrides_session_id_header() {
        let config = fixed_provider_configs()
            .expect("bundled providers should load")
            .into_iter()
            .find(|config| config.name == "opencode_go")
            .expect("opencode_go should be bundled");

        assert_eq!(
            config.session_id_header_override.as_deref(),
            Some("x-opencode-session")
        );
    }

    #[test]
    fn fixed_provider_configs_are_unresolved() {
        let configs = fixed_provider_configs().expect("bundled providers should load");
        let config = configs
            .iter()
            .find(|config| config.env_vars.is_some())
            .expect("at least one bundled provider should declare env_vars");

        assert!(
            config.base_url.contains("${"),
            "{} should keep base_url placeholders unresolved",
            config.id()
        );
    }

    #[test]
    fn from_json_defaults_openai_preserves_thinking_to_true() {
        let json = json!({
            "name": "test-provider",
            "engine": "openai",
            "display_name": "Test Provider",
            "base_url": "http://localhost:1234/v1/chat/completions",
            "models": [model_json()],
            "requires_auth": false,
            "dynamic_models": false
        })
        .to_string();

        let config = config_from_json(&json).unwrap();

        assert!(config.preserves_thinking);
    }

    #[test]
    fn from_json_preserves_explicit_openai_preserves_thinking_false() {
        let json = json!({
            "name": "test-provider",
            "engine": "openai",
            "display_name": "Test Provider",
            "base_url": "http://localhost:1234/v1/chat/completions",
            "models": [model_json()],
            "requires_auth": false,
            "dynamic_models": false,
            "preserves_thinking": false
        })
        .to_string();

        let config = config_from_json(&json).unwrap();

        assert!(!config.preserves_thinking);
    }

    #[test]
    fn from_json_expands_base_url_from_env_var_default() {
        let _guard = env_lock::lock_env([("TEST_PROVIDER_HOST", None::<&str>)]);
        let json = json!({
            "name": "test-provider",
            "engine": "openai",
            "display_name": "Test Provider",
            "base_url": "${TEST_PROVIDER_HOST}/v1/chat/completions",
            "models": [model_json()],
            "requires_auth": false,
            "dynamic_models": false,
            "env_vars": [{
                "name": "TEST_PROVIDER_HOST",
                "default": "http://localhost:1234"
            }]
        })
        .to_string();

        let provider = from_json(&json, None, EnvKeyResolver).unwrap();

        assert_eq!(provider.get_name(), "test-provider");
    }

    #[tokio::test]
    async fn from_json_ollama_returns_static_models_when_dynamic_models_false() {
        let json = json!({
            "name": "test-ollama",
            "engine": "ollama",
            "display_name": "Test Ollama",
            "base_url": "http://localhost:11434",
            "models": [model_json()],
            "requires_auth": false,
            "dynamic_models": false
        })
        .to_string();

        let provider = from_json(&json, None, EnvKeyResolver).unwrap();

        assert_eq!(
            provider.fetch_supported_models().await.unwrap(),
            vec!["test-model".to_string()]
        );
    }

    #[test]
    fn from_json_errors_when_required_env_var_is_missing() {
        let _guard = env_lock::lock_env([("TEST_PROVIDER_REQUIRED_HOST", None::<&str>)]);
        let json = json!({
            "name": "test-provider",
            "engine": "openai",
            "display_name": "Test Provider",
            "base_url": "${TEST_PROVIDER_REQUIRED_HOST}/v1/chat/completions",
            "models": [model_json()],
            "requires_auth": false,
            "dynamic_models": false,
            "env_vars": [{
                "name": "TEST_PROVIDER_REQUIRED_HOST",
                "required": true
            }]
        })
        .to_string();

        let err = match from_json(&json, None, EnvKeyResolver) {
            Ok(_) => panic!("expected missing required env var error"),
            Err(err) => err,
        };

        assert!(err
            .to_string()
            .contains("Required environment variable TEST_PROVIDER_REQUIRED_HOST is not set"));
    }

    #[test]
    fn provider_overlay_is_enabled_by_default_and_off_only_when_explicit() {
        assert!(v2_enabled_from(None));
        assert!(v2_enabled_from(Some("")));
        assert!(v2_enabled_from(Some("on")));
        assert!(v2_enabled_from(Some(" ON ")));
        // `shadow` is an alias of `on`, not a third mode.
        assert!(v2_enabled_from(Some("shadow")));
        assert!(!v2_enabled_from(Some("off")));
        assert!(!v2_enabled_from(Some(" OFF ")));
    }

    fn overlay_json(id: &str, base_url: &str) -> String {
        json!({
            "providers": [{
                "id": id,
                "display_name": "Runtime Overlay",
                "wire_protocol": "openai_compatible",
                "api_key_env": "RUNTIME_API_KEY",
                "base_url": base_url,
                "timeout_ms": 120_000,
            }],
        })
        .to_string()
    }

    struct TestSource(Option<String>);

    impl ProviderOverlaySource for TestSource {
        fn providers_overlay_json(&self) -> Option<String> {
            self.0.clone()
        }
    }

    #[test]
    fn service_overlay_replaces_a_provider_by_id_and_adds_new_ones() {
        let overlay = parse_provider_overlay(&overlay_json("groq", "https://overlay.example/v1"))
            .expect("planned providers.toml shape");
        assert_eq!(overlay.len(), 1);
        assert_eq!(overlay[0].id(), "groq");
        assert_eq!(overlay[0].engine, ProviderEngine::OpenAI);
        assert_eq!(overlay[0].api_key_env, "RUNTIME_API_KEY");
        assert_eq!(overlay[0].timeout_seconds, Some(120));

        let base = embedded_provider_configs().expect("embedded providers");
        let merged = merge_provider_overlays(base.clone(), overlay);
        assert_eq!(merged.len(), base.len());
        let replaced = merged.iter().find(|config| config.id() == "groq").unwrap();
        assert_eq!(replaced.base_url, "https://overlay.example/v1");
        assert_eq!(replaced.display_name, "Runtime Overlay");

        let extra = parse_provider_overlay(&overlay_json("new_runtime_provider", "https://new.example"))
            .expect("new provider");
        let extended = merge_provider_overlays(base.clone(), extra);
        assert_eq!(extended.len(), base.len() + 1);
    }

    #[test]
    fn runtime_loader_keeps_the_legacy_path_when_v2_is_off_or_source_is_empty() {
        let source = TestSource(Some(overlay_json(
            "groq",
            "https://overlay.example/v1",
        )));
        let legacy = fixed_provider_configs().expect("legacy providers");
        let off = fixed_provider_configs_with_overlay(&source, false).expect("off path");
        assert_eq!(off.len(), legacy.len());
        assert!(!off.iter().any(|config| config.base_url.contains("overlay.example")));

        let empty = fixed_provider_configs_with_overlay(&TestSource(None), true).expect("no source");
        assert_eq!(empty.len(), legacy.len());

        let on = fixed_provider_configs_with_overlay(&source, true).expect("on path");
        assert!(on
            .iter()
            .any(|config| config.base_url == "https://overlay.example/v1"));
    }

    #[test]
    fn service_overlay_is_the_default_path_and_missing_or_invalid_source_falls_back() {
        let legacy = fixed_provider_configs_base().expect("legacy providers");

        // The default composition path prefers the service overlay.
        let source = TestSource(Some(overlay_json(
            "groq",
            "https://overlay.example/v1",
        )));
        let default = fixed_provider_configs_from_service(&source).expect("default service path");
        assert_eq!(default.len(), legacy.len());
        assert!(default
            .iter()
            .any(|config| config.base_url == "https://overlay.example/v1"));

        // No service registered, or an invalid overlay: keep the last-good
        // embedded/on-disk definitions rather than crashing.
        let absent = fixed_provider_configs_from_service(&TestSource(None)).expect("no source");
        assert_eq!(absent.len(), legacy.len());
        assert!(!absent
            .iter()
            .any(|config| config.base_url.contains("overlay.example")));

        let invalid = fixed_provider_configs_from_service(&TestSource(Some("{broken".into())))
            .expect("invalid overlay");
        assert_eq!(invalid.len(), legacy.len());
    }
}
