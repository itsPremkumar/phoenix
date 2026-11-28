use std::path::PathBuf;
use std::sync::Arc;

use hmac::{Hmac, Mac};
use phoenix_agent_types::ai::{
    CompatKind, Model, ModelCompat, ModelCost, ModelInput, ModelThinkingLevel,
    OpenAiCompletionsCompat, ThinkingFormat, ThinkingLevelMap,
};
use phoenix_agent_types::JsNumber;
use serde::Deserialize;
use sha2::Sha256;

use crate::model_catalog::cache::{CatalogCache, RefreshOptions};
use crate::model_catalog::fetch::CatalogFetcher;
use crate::model_catalog::transports;

/// Last-resort hard-coded (HC) fallback endpoint.
///
/// This is *only* a documented default for deployments that supply no
/// configuration. New code should resolve the endpoint with
/// [`phoenix_inference_base_url`] or accept an explicit base URL.
pub const PHOENIX_INFERENCE_BASE_URL_FALLBACK: &str = "https://api.pinference.ai/api/v1";

/// Backwards-compatible alias for the HC fallback constant.
///
/// Kept so existing callers continue to compile; it is not a source of truth
/// for live deployments.
pub const PHOENIX_INFERENCE_BASE_URL: &str = PHOENIX_INFERENCE_BASE_URL_FALLBACK;

/// Environment variable that overrides the Phoenix Inference endpoint.
pub const PHOENIX_INFERENCE_BASE_URL_ENV: &str = "PHOENIX_INFERENCE_BASE_URL";

/// Resolves the catalog endpoint from deployment configuration.
///
/// Precedence: the `PHOENIX_INFERENCE_BASE_URL` environment variable, then
/// [`PHOENIX_INFERENCE_BASE_URL_FALLBACK`]. Empty/whitespace values are
/// ignored, and a trailing slash is removed because callers append `/models`.
#[must_use]
pub fn phoenix_inference_base_url() -> String {
    base_url_from(|key| std::env::var(key))
}

fn base_url_from(lookup: impl Fn(&str) -> Result<String, std::env::VarError>) -> String {
    lookup(PHOENIX_INFERENCE_BASE_URL_ENV)
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| PHOENIX_INFERENCE_BASE_URL_FALLBACK.to_string())
}

/// Empty `baseUrl` emitted by the generated catalog for `phoenix-inference`
/// models (plan §2.4 Patch C/F). The real endpoint is resolved once at the
/// catalog boundary by [`phoenix_inference_base_url`].
pub const PHOENIX_INFERENCE_BASE_URL_SENTINEL: &str = "";

/// True when a bundled/catalog entry belongs to the resolved Phoenix Inference
/// endpoint: either it carries the unresolved sentinel or the exact resolved
/// URL produced by [`phoenix_inference_base_url`].
#[must_use]
pub fn is_phoenix_inference_sentinel(model: &Model, resolved_base_url: &str) -> bool {
    model.provider == "phoenix-inference"
        && (model.base_url == PHOENIX_INFERENCE_BASE_URL_SENTINEL
            || model.base_url == resolved_base_url)
}

/// Bundled Phoenix Inference joins also require the OpenAI-compatible wire
/// protocol and a public (non-private) model id (plan §2.4 Patch E).
#[must_use]
pub fn is_joinable_bundled_phoenix_inference_model(
    model: &Model,
    resolved_base_url: &str,
) -> bool {
    model.provider == "phoenix-inference"
        && model.api == "openai-completions"
        && !is_private_phoenix_inference_model_id(&model.id)
        && is_phoenix_inference_sentinel(model, resolved_base_url)
}

/// Rewrites unresolved sentinels to the endpoint resolved at construction time.
/// Non-inference models and already-resolved URLs are left untouched, so this
/// is safe to apply to runtime catalogs, bundled assets and compiled clones.
pub fn resolve_phoenix_inference_sentinels(models: &mut [Model], resolved_base_url: &str) {
    for model in models {
        if model.provider == "phoenix-inference"
            && model.base_url == PHOENIX_INFERENCE_BASE_URL_SENTINEL
        {
            model.base_url = resolved_base_url.to_string();
        }
    }
}

const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

const MIN_CATALOG_COVERAGE: f64 = 0.5;

const CACHE_FILE: &str = "phoenix-inference-models-cache.json";

#[derive(Debug, Clone, Default)]
pub struct PhoenixInferenceEntry {
    pub id: String,
    pub name: Option<String>,
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub context_window: Option<u64>,
    pub max_tokens: Option<u64>,
    pub vision: Option<bool>,
    pub reasoning: Option<bool>,
    pub supported_parameters: Option<Vec<String>>,
    pub reasoning_efforts: Option<Vec<String>>,
    pub reasoning_mandatory: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhoenixInferenceReasoningControls {
    pub supports_reasoning_effort: bool,
    pub thinking_format: Option<ThinkingFormat>,
    pub thinking_level_map: Option<ThinkingLevelMap>,
}

const REASONING_EFFORT_LEVELS: [ModelThinkingLevel; 6] = [
    ModelThinkingLevel::Minimal,
    ModelThinkingLevel::Low,
    ModelThinkingLevel::Medium,
    ModelThinkingLevel::High,
    ModelThinkingLevel::Xhigh,
    ModelThinkingLevel::Max,
];

#[must_use]
pub fn phoenix_inference_reasoning_controls(
    entry: &PhoenixInferenceEntry,
) -> Option<PhoenixInferenceReasoningControls> {
    let supported = entry.supported_parameters.as_ref()?;
    let includes = |parameter: &str| supported.iter().any(|p| p == parameter);
    let supports_reasoning_effort = includes("reasoning_effort");
    let mandatory = entry.reasoning_mandatory == Some(true);
    let mut thinking_level_map = None;
    if supports_reasoning_effort && entry.reasoning_efforts.is_some() {
        let efforts = entry.reasoning_efforts.as_deref().unwrap_or_default();
        let mut map = ThinkingLevelMap::new();
        map.insert(
            ModelThinkingLevel::Off,
            (!mandatory).then(|| "none".to_string()),
        );
        for level in REASONING_EFFORT_LEVELS {
            map.insert(
                level,
                efforts
                    .contains(&level.wire_name().to_string())
                    .then(|| level.wire_name().to_string()),
            );
        }
        thinking_level_map = Some(map);
    } else if includes("reasoning") {
        let mut map = ThinkingLevelMap::new();
        if mandatory {
            map.insert(ModelThinkingLevel::Off, None);
        }
        for level in [
            ModelThinkingLevel::Minimal,
            ModelThinkingLevel::Low,
            ModelThinkingLevel::Medium,
            ModelThinkingLevel::Xhigh,
            ModelThinkingLevel::Max,
        ] {
            map.insert(level, None);
        }
        map.insert(ModelThinkingLevel::High, Some("high".to_string()));
        thinking_level_map = Some(map);
    }
    let thinking_format = if includes("enable_thinking") {
        Some(ThinkingFormat::Zai)
    } else if includes("reasoning") && !supports_reasoning_effort {
        Some(ThinkingFormat::Openrouter)
    } else {
        None
    };
    Some(PhoenixInferenceReasoningControls {
        supports_reasoning_effort,
        thinking_format,
        thinking_level_map,
    })
}

#[derive(Debug, Clone)]
pub struct PhoenixInferenceCredentials {
    pub api_key: String,
    pub team_id: Option<String>,
}

#[must_use]
pub fn is_private_phoenix_inference_model_id(model_id: &str) -> bool {
    let normalized = model_id.to_ascii_lowercase();
    normalized.starts_with("internal/")
        || normalized.starts_with("dev/")
        || normalized.contains(':')
}

#[must_use]
pub fn scope_key(api_key: &str, team_id: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(api_key.as_bytes()).expect("HMAC accepts any key length");
    mac.update(b"phoenix-agent:private-phoenix-authorization:v1\0");
    mac.update(team_id.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

#[derive(Debug, Deserialize)]
struct WireItem {
    id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    pricing: WirePricing,
    #[serde(default)]
    specs: WireSpecs,
    #[serde(default)]
    supported_parameters: Option<serde_json::Value>,
    #[serde(default)]
    reasoning: Option<serde_json::Value>,
}

#[allow(clippy::struct_field_names)]
#[derive(Debug, Default, Deserialize)]
struct WirePricing {
    #[serde(default)]
    input_usd_per_mtok: Option<f64>,
    #[serde(default)]
    output_usd_per_mtok: Option<f64>,
    #[serde(default)]
    cache_read_usd_per_mtok: Option<f64>,
    #[serde(default)]
    cache_write_usd_per_mtok: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
struct WireSpecs {
    #[serde(default)]
    context_window: Option<u64>,
    #[serde(default)]
    max_output_tokens: Option<u64>,
    #[serde(default)]
    supports_reasoning: Option<bool>,
    #[serde(default)]
    modalities: WireModalities,
}

#[derive(Debug, Default, Deserialize)]
struct WireModalities {
    #[serde(default)]
    input: Vec<String>,
    #[serde(default)]
    output: Vec<String>,
}

fn positive_integer(value: Option<u64>) -> Option<u64> {
    value.filter(|value| *value > 0)
}

fn parse_string_array(value: Option<&serde_json::Value>) -> Option<Vec<String>> {
    let items = value?.as_array()?;
    let mut entries: Vec<String> = Vec::with_capacity(items.len());
    let mut seen: std::collections::HashSet<&str> =
        std::collections::HashSet::with_capacity(items.len());
    for item in items {
        if let Some(text) = item.as_str() {
            if !text.is_empty() && seen.insert(text) {
                entries.push(text.to_string());
            }
        }
    }
    (!entries.is_empty()).then_some(entries)
}

#[allow(clippy::too_many_lines)]
pub fn parse_phoenix_inference_model_catalog(
    value: &serde_json::Value,
    allow_empty: bool,
) -> Result<Vec<PhoenixInferenceEntry>, String> {
    let Some(items) = value.get("data").and_then(serde_json::Value::as_array) else {
        return Err("Invalid Phoenix Inference model catalog".into());
    };
    let mut entries = Vec::with_capacity(items.len());
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for item in items {
        let wire: WireItem = match serde_json::from_value(item.clone()) {
            Ok(wire) => wire,
            Err(_) => continue,
        };
        if wire.id.is_empty() || wire.id.chars().count() > 1_024 {
            continue;
        }
        if wire
            .id
            .chars()
            .any(|c| (c as u32) <= 0x1f || (0x7f..=0x9f).contains(&(c as u32)))
        {
            continue;
        }
        let Some(input) = wire
            .pricing
            .input_usd_per_mtok
            .filter(|v| v.is_finite() && *v >= 0.0)
        else {
            continue;
        };
        let Some(output) = wire
            .pricing
            .output_usd_per_mtok
            .filter(|v| v.is_finite() && *v >= 0.0)
        else {
            continue;
        };
        if !seen.insert(wire.id.clone()) {
            return Err(format!("Duplicate Phoenix Inference model {}", wire.id));
        }
        let supported_parameters = parse_string_array(wire.supported_parameters.as_ref());
        if supported_parameters
            .as_ref()
            .is_some_and(|parameters| !parameters.iter().any(|parameter| parameter == "tools"))
        {
            continue;
        }
        let name = wire
            .display_name
            .map(|name| {
                name.chars()
                    .filter(|c| (*c as u32) > 0x1f && !(0x7f..=0x9f).contains(&(*c as u32)))
                    .collect::<String>()
                    .trim()
                    .to_string()
            })
            .filter(|name| !name.is_empty());
        let has_specs = wire.specs.context_window.is_some()
            && wire.specs.max_output_tokens.is_some()
            && wire.specs.supports_reasoning.is_some()
            && !wire.specs.modalities.input.is_empty()
            && !wire.specs.modalities.output.is_empty();
        let reasoning_spec = wire
            .reasoning
            .as_ref()
            .and_then(serde_json::Value::as_object);
        let reasoning_efforts =
            reasoning_spec.and_then(|spec| parse_string_array(spec.get("supported_efforts")));
        let reasoning_mandatory = reasoning_spec
            .and_then(|spec| spec.get("mandatory"))
            .and_then(serde_json::Value::as_bool)
            .filter(|mandatory| *mandatory);
        let mut entry = PhoenixInferenceEntry {
            id: wire.id,
            name,
            input,
            output,
            cache_read: wire
                .pricing
                .cache_read_usd_per_mtok
                .filter(|v| v.is_finite() && *v >= 0.0),
            cache_write: wire
                .pricing
                .cache_write_usd_per_mtok
                .filter(|v| v.is_finite() && *v >= 0.0),
            supported_parameters,
            reasoning_efforts,
            reasoning_mandatory,
            ..PhoenixInferenceEntry::default()
        };
        if has_specs {
            let context_window = positive_integer(wire.specs.context_window).unwrap_or_default();
            let max_tokens = positive_integer(wire.specs.max_output_tokens)
                .map(|max| max.min(context_window))
                .unwrap_or_default();
            entry.context_window = Some(context_window);
            entry.max_tokens = Some(max_tokens);
            entry.vision = Some(wire.specs.modalities.input.iter().any(|m| m == "image"));
            entry.reasoning = wire.specs.supports_reasoning;
        }
        entries.push(entry);
    }
    if entries.is_empty() && !allow_empty {
        return Err("Phoenix Inference model catalog is empty".into());
    }
    Ok(entries)
}

fn default_compat() -> ModelCompat {
    ModelCompat::from_kind(CompatKind::OpenAiCompletions(Box::new(
        OpenAiCompletionsCompat {
            supports_store: Some(false),
            supports_developer_role: Some(false),
            supports_reasoning_effort: Some(false),
            max_tokens_field: Some(phoenix_agent_types::ai::MaxTokensField::MaxTokens),
            supports_strict_mode: Some(false),
            ..OpenAiCompletionsCompat::default()
        },
    )))
}

#[allow(clippy::too_many_lines)]
pub fn build_phoenix_inference_models(
    bundled: &[Model],
    entries: &[PhoenixInferenceEntry],
    include_private: bool,
    minimum_models: Option<usize>,
) -> Option<Vec<Model>> {
    let templates: std::collections::HashMap<String, &Model> = bundled
        .iter()
        .map(|model| (model.id.to_ascii_lowercase(), model))
        .collect();
    let mut models = Vec::with_capacity(entries.len());
    let base_url = phoenix_inference_base_url();
    for entry in entries {
        if !include_private && is_private_phoenix_inference_model_id(&entry.id) {
            continue;
        }
        let template = templates.get(&entry.id.to_ascii_lowercase()).copied();
        if template.is_none()
            && (entry.context_window.is_none()
                || entry.max_tokens.is_none()
                || entry.reasoning.is_none())
        {
            continue;
        }
        let context_window = entry
            .context_window
            .or_else(|| template.map(|t| t.context_window))
            .unwrap_or_default();
        let max_tokens = entry
            .max_tokens
            .or_else(|| template.map(|t| t.max_tokens))
            .unwrap_or_default()
            .min(context_window);
        let anthropic = entry.id.to_ascii_lowercase().starts_with("anthropic/");
        let mut compat = template
            .and_then(|t| t.compat.clone())
            .unwrap_or_else(default_compat);
        if anthropic {
            let mut raw = compat.raw.clone();
            raw.insert("cacheControlFormat".into(), serde_json::json!("anthropic"));
            compat = ModelCompat { raw };
        }
        let controls = phoenix_inference_reasoning_controls(entry);
        if let Some(controls) = &controls {
            compat.raw.insert(
                "supportsReasoningEffort".into(),
                serde_json::json!(controls.supports_reasoning_effort),
            );
            match controls.thinking_format {
                Some(format) => {
                    compat.raw.insert(
                        "thinkingFormat".into(),
                        serde_json::to_value(format).expect("thinking format serializes"),
                    );
                }
                None => {
                    compat.raw.remove("thinkingFormat");
                }
            }
        }
        let thinking_level_map = match &controls {
            Some(controls) => controls.thinking_level_map.clone(),
            None => template.and_then(|t| t.thinking_level_map.clone()),
        };
        let cache_read = entry.cache_read.or_else(|| {
            template.map(|t| t.cost.cache_read.as_f64()).or({
                if anthropic {
                    Some(entry.input * 0.1)
                } else {
                    Some(0.0)
                }
            })
        });
        let cache_write = entry.cache_write.or_else(|| {
            template.map(|t| t.cost.cache_write.as_f64()).or({
                if anthropic {
                    Some(entry.input * 1.25)
                } else {
                    Some(0.0)
                }
            })
        });
        let vision = entry
            .vision
            .or_else(|| {
                template.map(|t| t.input.iter().any(|mode| matches!(mode, ModelInput::Image)))
            })
            .unwrap_or(false);
        models.push(Model {
            id: entry.id.clone(),
            name: entry
                .name
                .clone()
                .or_else(|| template.map(|t| t.name.clone()))
                .unwrap_or_else(|| entry.id.clone()),
            api: "openai-completions".into(),
            provider: "phoenix-inference".into(),
            base_url: base_url.clone(),
            reasoning: entry
                .reasoning
                .or_else(|| template.map(|t| t.reasoning))
                .unwrap_or_default(),
            thinking_level_map,
            input: if vision {
                vec![ModelInput::Text, ModelInput::Image]
            } else {
                vec![ModelInput::Text]
            },
            cost: ModelCost {
                input: JsNumber::from(entry.input),
                output: JsNumber::from(entry.output),
                cache_read: JsNumber::from(cache_read.unwrap_or_default()),
                cache_write: JsNumber::from(cache_write.unwrap_or_default()),
            },
            context_window,
            max_tokens,
            max_tokens_explicit: false,
            featured: template.and_then(|t| t.featured),
            headers: None,
            compat: Some(compat),
        });
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    let minimum_models = minimum_models
        .unwrap_or_else(|| ((bundled.len() as f64) * MIN_CATALOG_COVERAGE).ceil() as usize);
    let covered = models
        .iter()
        .filter(|model| templates.contains_key(&model.id.to_ascii_lowercase()))
        .count();
    (covered >= minimum_models).then_some(models)
}

#[must_use]
pub fn merge_phoenix_inference_models(bundled: &[Model], live: Option<&[Model]>) -> Vec<Model> {
    match live {
        None => bundled.to_vec(),
        Some(live) => {
            let mut merged: Vec<Model> = bundled
                .iter()
                .filter(|model| model.provider != "phoenix-inference")
                .cloned()
                .collect();
            merged.extend(live.iter().cloned());
            merged
        }
    }
}

pub struct PhoenixInferenceCatalog {
    cache: CatalogCache<Vec<Model>>,
}

impl PhoenixInferenceCatalog {
    #[must_use]
    pub fn new(models_dir: Option<PathBuf>) -> Self {
        let templates = Arc::new(transports::phoenix_inference_offline_entries());
        let cache_path = models_dir.map(|dir| dir.join(CACHE_FILE));
        let parse_templates = Arc::clone(&templates);
        let parse: crate::model_catalog::cache::CatalogParse<Vec<Model>> =
            Arc::new(move |payload, _scope| {
                let entries = parse_phoenix_inference_model_catalog(payload, false)?;
                build_phoenix_inference_models(&parse_templates, &entries, false, None)
                    .ok_or_else(|| "Phoenix Inference catalog coverage gate failed".to_string())
            });
        Self {
            cache: CatalogCache::new(
                &format!("{}/models", phoenix_inference_base_url()),
                cache_path,
                Arc::new(CatalogFetcher::with_limits(
                    crate::model_catalog::fetch::FETCH_TIMEOUT,
                    MAX_RESPONSE_BYTES,
                )),
                parse,
            ),
        }
    }

    #[must_use]
    pub fn with_base_url(models_dir: Option<PathBuf>, base_url: &str) -> Self {
        let templates = Arc::new(transports::phoenix_inference_offline_entries());
        let cache_path = models_dir.map(|dir| dir.join(CACHE_FILE));
        let parse_templates = Arc::clone(&templates);
        let parse: crate::model_catalog::cache::CatalogParse<Vec<Model>> =
            Arc::new(move |payload, _scope| {
                let entries = parse_phoenix_inference_model_catalog(payload, false)?;
                build_phoenix_inference_models(&parse_templates, &entries, false, None)
                    .ok_or_else(|| "Phoenix Inference catalog coverage gate failed".to_string())
            });
        Self {
            cache: CatalogCache::new(
                &format!("{base_url}/models"),
                cache_path,
                Arc::new(CatalogFetcher::with_limits(
                    crate::model_catalog::fetch::FETCH_TIMEOUT,
                    MAX_RESPONSE_BYTES,
                )),
                parse,
            ),
        }
    }

    pub fn scope_for(&self, credentials: &PhoenixInferenceCredentials) -> String {
        scope_key(
            &credentials.api_key,
            credentials.team_id.as_deref().unwrap_or_default(),
        )
    }

    pub fn stored_scope(&self) -> Option<String> {
        self.cache.stored_scope()
    }

    pub fn get(&self, credentials: &PhoenixInferenceCredentials) -> Option<Vec<Model>> {
        self.cache.get(&self.scope_for(credentials))
    }

    pub fn clear(&self, credentials: &PhoenixInferenceCredentials) {
        self.cache.clear(&self.scope_for(credentials));
    }

    pub async fn refresh(
        &self,
        credentials: &PhoenixInferenceCredentials,
        force: bool,
    ) -> Option<Vec<Model>> {
        let mut headers = vec![(
            "Authorization".to_string(),
            format!("Bearer {}", credentials.api_key),
        )];
        if let Some(team_id) = &credentials.team_id {
            headers.push(("X-Prime-Team-ID".to_string(), team_id.clone()));
        }
        self.cache
            .refresh(
                &self.scope_for(credentials),
                RefreshOptions {
                    force,
                    headers,
                    is_current: None,
                },
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn wire_entry(id: &str, input: f64, output: f64) -> serde_json::Value {
        json!({
            "id": id,
            "display_name": id,
            "pricing": {"input_usd_per_mtok": input, "output_usd_per_mtok": output},
            "specs": {
                "context_window": 200_000,
                "max_output_tokens": 32_768,
                "supports_reasoning": true,
                "modalities": {"input": ["text", "image"], "output": ["text"]},
            },
        })
    }

    fn payload(ids: &[&str]) -> serde_json::Value {
        json!({"data": ids.iter().map(|id| wire_entry(id, 1.0, 2.0)).collect::<Vec<_>>()})
    }

    #[test]
    fn endpoint_comes_from_the_environment_when_configured() {
        let _guard = env_lock::lock_env([(
            PHOENIX_INFERENCE_BASE_URL_ENV,
            Some("https://gateway.example/api/v1/"),
        )]);
        assert_eq!(
            phoenix_inference_base_url(),
            "https://gateway.example/api/v1",
            "a configured endpoint wins and a trailing slash is normalized"
        );
    }

    #[test]
    fn endpoint_falls_back_when_unconfigured() {
        let _guard = env_lock::lock_env([(PHOENIX_INFERENCE_BASE_URL_ENV, None::<&str>)]);
        assert_eq!(
            phoenix_inference_base_url(),
            PHOENIX_INFERENCE_BASE_URL_FALLBACK
        );
    }

    #[test]
    fn endpoint_falls_back_when_configured_value_is_blank() {
        let _guard = env_lock::lock_env([(PHOENIX_INFERENCE_BASE_URL_ENV, Some("   "))]);
        assert_eq!(
            phoenix_inference_base_url(),
            PHOENIX_INFERENCE_BASE_URL_FALLBACK
        );
    }

    #[test]
    fn built_models_use_the_configured_endpoint() {
        let _guard = env_lock::lock_env([(
            PHOENIX_INFERENCE_BASE_URL_ENV,
            Some("https://gateway.example/api/v1"),
        )]);
        let built =
            build_phoenix_inference_models(&[], &[route_entry("vendor/new")], false, Some(0))
                .expect("built");
        assert_eq!(built[0].base_url, "https://gateway.example/api/v1");
    }

    #[test]
    fn private_ids_are_recognized() {
        assert!(is_private_phoenix_inference_model_id("internal/foo"));
        assert!(is_private_phoenix_inference_model_id("DEV/bar"));
        assert!(is_private_phoenix_inference_model_id("x:y"));
        assert!(!is_private_phoenix_inference_model_id(
            "anthropic/claude-fable-5"
        ));
    }

    #[test]
    fn scope_keys_isolate_credentials() {
        let a = scope_key("key-a", "team-1");
        let b = scope_key("key-b", "team-1");
        let c = scope_key("key-a", "team-2");
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.len(), 64, "hex sha256");
    }

    #[test]
    fn parse_filters_entries_without_tool_support() {
        let mut with_tools = wire_entry("z-ai/glm-5.3", 1.0, 2.0);
        with_tools["supported_parameters"] =
            json!(["max_tokens", "temperature", "tools", "tool_choice"]);
        let mut without_tools = wire_entry("meta-llama/Llama-3.2-1B-Instruct", 1.0, 2.0);
        without_tools["supported_parameters"] = json!(["max_tokens", "temperature", "top_p"]);
        let undeclared = wire_entry("qwen/qwen3.8-max", 1.0, 4.0);
        let value = json!({"data": [with_tools, without_tools, undeclared]});
        let entries = parse_phoenix_inference_model_catalog(&value, false).expect("entries");
        let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(ids, vec!["z-ai/glm-5.3", "qwen/qwen3.8-max"]);
    }

    #[test]
    fn parse_drops_bad_entries_and_rejects_duplicates() {
        let value = json!({"data": [
            wire_entry("good", 1.0, 2.0),
            {"id": "no-pricing"},
            {"id": "good", "pricing": {"input_usd_per_mtok": 1.0, "output_usd_per_mtok": 1.0}},
        ]});
        let err = parse_phoenix_inference_model_catalog(&value, false).expect_err("duplicate");
        assert!(err.contains("Duplicate"), "{err}");
        let value = json!({"data": [
            wire_entry("good", 1.0, 2.0),
            {"id": "no-pricing"},
            {"id": "", "pricing": {"input_usd_per_mtok": 1.0, "output_usd_per_mtok": 1.0}},
        ]});
        let entries = parse_phoenix_inference_model_catalog(&value, false).expect("kept rest");
        assert_eq!(entries.len(), 1);
        assert!(parse_phoenix_inference_model_catalog(&json!({"data": []}), false).is_err());
        assert!(parse_phoenix_inference_model_catalog(&json!({"data": []}), true).is_ok());
        assert!(parse_phoenix_inference_model_catalog(&json!({}), false).is_err());
    }

    #[test]
    fn build_gates_on_coverage() {
        let compiled = transports::phoenix_inference_offline_entries();
        let ids: Vec<&str> = compiled.iter().map(|m| m.id.as_str()).take(60).collect();
        let entries = parse_phoenix_inference_model_catalog(&payload(&ids), false).expect("entries");
        let built = build_phoenix_inference_models(&compiled, &entries, false, None)
            .expect("coverage met (60 >= 55)");
        assert_eq!(built.len(), 60);
        assert!(built.iter().all(|m| m.provider == "phoenix-inference"));

        let thin: Vec<&str> = compiled.iter().map(|m| m.id.as_str()).take(5).collect();
        let entries = parse_phoenix_inference_model_catalog(&payload(&thin), false).expect("entries");
        assert!(
            build_phoenix_inference_models(&compiled, &entries, false, None).is_none(),
            "coverage gate rejects thin fetches"
        );
    }

    #[test]
    fn build_requires_full_specs_without_a_template() {
        let compiled = transports::phoenix_inference_offline_entries();
        let unknown = json!({"data": [{
            "id": "brand/new-model",
            "pricing": {"input_usd_per_mtok": 1.0, "output_usd_per_mtok": 1.0},
        }]});
        let entries = parse_phoenix_inference_model_catalog(&unknown, false).expect("entries");
        let built =
            build_phoenix_inference_models(&compiled, &entries, false, Some(0)).expect("built");
        assert_eq!(built.len(), 0, "entry without template and specs dropped");
    }

    #[test]
    fn anthropic_entries_get_cache_economics() {
        let compiled = transports::phoenix_inference_offline_entries();
        let mut value = payload(
            &compiled
                .iter()
                .map(|m| m.id.as_str())
                .take(60)
                .collect::<Vec<_>>(),
        );
        value
            .get_mut("data")
            .and_then(Value::as_array_mut)
            .unwrap()
            .push(wire_entry("anthropic/live-only-model", 2.0, 4.0));
        let entries = parse_phoenix_inference_model_catalog(&value, false).expect("entries");
        let built = build_phoenix_inference_models(&compiled, &entries, false, None).expect("built");
        let anthropic = built
            .iter()
            .find(|m| m.id == "anthropic/live-only-model")
            .unwrap();
        assert!((anthropic.cost.cache_read.as_f64() - 0.2).abs() < 1e-9);
        assert!((anthropic.cost.cache_write.as_f64() - 2.5).abs() < 1e-9);
        assert!(anthropic
            .compat
            .as_ref()
            .unwrap()
            .raw
            .get("cacheControlFormat")
            .is_some_and(|v| v == "anthropic"));
    }

    #[test]
    fn merge_swaps_the_phoenix_section() {
        let compiled = transports::compiled_models();
        let mut live = transports::phoenix_inference_offline_entries();
        live.truncate(3);
        let merged = merge_phoenix_inference_models(compiled, Some(&live));
        assert_eq!(merged.len(), compiled.len() - 110 + 3);
        let kept = merge_phoenix_inference_models(compiled, None);
        assert_eq!(kept.len(), compiled.len());
    }

    #[test]
    fn parses_and_sanitizes_live_reasoning_declarations() {
        let value = json!({"data": [{
            "id": "z-ai/glm-5.3",
            "display_name": "GLM 5.3",
            "pricing": {"input_usd_per_mtok": 1.4, "output_usd_per_mtok": 4.4},
            "supported_parameters": ["max_tokens", "reasoning", "reasoning_effort", "tools", 42, null],
            "reasoning": {"supported_efforts": ["low", "high", "max", "high", null], "mandatory": true},
        }]});
        let entries = parse_phoenix_inference_model_catalog(&value, false).expect("entries");
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].supported_parameters,
            Some(
                ["max_tokens", "reasoning", "reasoning_effort", "tools"]
                    .iter()
                    .copied()
                    .map(str::to_string)
                    .collect()
            )
        );
        assert_eq!(
            entries[0].reasoning_efforts,
            Some(
                ["low", "high", "max"]
                    .iter()
                    .copied()
                    .map(str::to_string)
                    .collect(),
            )
        );
        assert_eq!(entries[0].reasoning_mandatory, Some(true));
    }

    fn declared_entry(
        supported: Option<&[&str]>,
        efforts: Option<&[&str]>,
        mandatory: Option<bool>,
    ) -> PhoenixInferenceEntry {
        PhoenixInferenceEntry {
            supported_parameters: supported
                .map(|parameters| parameters.iter().copied().map(str::to_string).collect()),
            reasoning_efforts: efforts
                .map(|levels| levels.iter().copied().map(str::to_string).collect()),
            reasoning_mandatory: mandatory,
            ..PhoenixInferenceEntry::default()
        }
    }

    fn level_map(pairs: &[(ModelThinkingLevel, Option<&str>)]) -> ThinkingLevelMap {
        pairs
            .iter()
            .map(|(level, value)| (*level, value.map(str::to_string)))
            .collect()
    }

    #[test]
    fn maps_declared_route_shapes_onto_reasoning_controls() {
        let mandatory_map = level_map(&[
            (ModelThinkingLevel::Off, None),
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, Some("low")),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high")),
            (ModelThinkingLevel::Xhigh, None),
            (ModelThinkingLevel::Max, Some("max")),
        ]);
        let controls = phoenix_inference_reasoning_controls(&declared_entry(
            Some(&["reasoning", "reasoning_effort"]),
            Some(&["low", "high", "max"]),
            Some(true),
        ))
        .expect("effort route declares controls");
        assert!(controls.supports_reasoning_effort);
        assert_eq!(controls.thinking_format, None);
        assert_eq!(controls.thinking_level_map, Some(mandatory_map));

        let optional_map = level_map(&[
            (ModelThinkingLevel::Off, Some("none")),
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, None),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high")),
            (ModelThinkingLevel::Xhigh, Some("xhigh")),
            (ModelThinkingLevel::Max, None),
        ]);
        let controls = phoenix_inference_reasoning_controls(&declared_entry(
            Some(&["reasoning", "reasoning_effort"]),
            Some(&["xhigh", "high"]),
            None,
        ))
        .expect("effort route declares controls");
        assert!(controls.supports_reasoning_effort);
        assert_eq!(controls.thinking_level_map, Some(optional_map));

        let toggle_map = level_map(&[
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, None),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high")),
            (ModelThinkingLevel::Xhigh, None),
            (ModelThinkingLevel::Max, None),
        ]);
        for efforts in [None, Some(&["high"][..])] {
            let controls = phoenix_inference_reasoning_controls(&declared_entry(
                Some(&["reasoning"]),
                efforts,
                None,
            ))
            .expect("toggle route declares controls");
            assert!(!controls.supports_reasoning_effort);
            assert_eq!(controls.thinking_format, Some(ThinkingFormat::Openrouter));
            assert_eq!(controls.thinking_level_map, Some(toggle_map.clone()));
        }

        let controls =
            phoenix_inference_reasoning_controls(&declared_entry(Some(&["max_tokens"]), None, None))
                .expect("reasoning-free route declares controls");
        assert!(!controls.supports_reasoning_effort);
        assert_eq!(controls.thinking_format, None);
        assert_eq!(controls.thinking_level_map, None);

        assert!(phoenix_inference_reasoning_controls(&declared_entry(None, None, None)).is_none());
    }

    fn route_entry(id: &str) -> PhoenixInferenceEntry {
        PhoenixInferenceEntry {
            id: id.into(),
            input: 1.0,
            output: 2.0,
            context_window: Some(200_000),
            max_tokens: Some(20_000),
            vision: Some(true),
            reasoning: Some(false),
            ..PhoenixInferenceEntry::default()
        }
    }

    fn effort_entry(id: &str) -> PhoenixInferenceEntry {
        PhoenixInferenceEntry {
            reasoning: Some(true),
            supported_parameters: Some(vec![
                "max_tokens".into(),
                "reasoning".into(),
                "reasoning_effort".into(),
            ]),
            reasoning_efforts: Some(vec!["low".into(), "high".into(), "max".into()]),
            reasoning_mandatory: Some(true),
            ..route_entry(id)
        }
    }

    fn toggle_entry(id: &str) -> PhoenixInferenceEntry {
        PhoenixInferenceEntry {
            reasoning: Some(true),
            supported_parameters: Some(vec![
                "max_tokens".into(),
                "reasoning".into(),
                "include_reasoning".into(),
            ]),
            ..route_entry(id)
        }
    }

    fn template_model(id: &str) -> Model {
        Model {
            id: id.into(),
            name: format!("Bundled {id}"),
            api: "openai-completions".into(),
            provider: "phoenix-inference".into(),
            base_url: PHOENIX_INFERENCE_BASE_URL.into(),
            reasoning: true,
            thinking_level_map: Some(
                [(ModelThinkingLevel::High, Some("high".to_string()))]
                    .into_iter()
                    .collect(),
            ),
            input: vec![ModelInput::Text],
            cost: ModelCost {
                input: JsNumber::from(9.0),
                output: JsNumber::from(10.0),
                cache_read: JsNumber::from(0.9),
                cache_write: JsNumber::from(11.25),
            },
            context_window: 100_000,
            max_tokens: 10_000,
            max_tokens_explicit: false,
            featured: Some(true),
            headers: None,
            compat: Some(ModelCompat::from_kind(CompatKind::OpenAiCompletions(
                Box::new(OpenAiCompletionsCompat {
                    supports_developer_role: Some(false),
                    max_tokens_field: Some(phoenix_agent_types::ai::MaxTokensField::MaxTokens),
                    ..OpenAiCompletionsCompat::default()
                }),
            ))),
        }
    }

    fn stale_template(id: &str) -> Model {
        let mut stale = template_model(id);
        let mut raw = stale.compat.take().expect("template compat").raw;
        raw.insert("thinkingFormat".into(), serde_json::json!("zai"));
        stale.compat = Some(ModelCompat { raw });
        stale
    }

    fn compat_bool(model: &Model, key: &str) -> Option<bool> {
        model
            .compat
            .as_ref()
            .expect("live model carries compat")
            .raw
            .get(key)
            .and_then(serde_json::Value::as_bool)
    }

    fn compat_raw<'a>(model: &'a Model, key: &str) -> Option<&'a serde_json::Value> {
        model
            .compat
            .as_ref()
            .expect("live model carries compat")
            .raw
            .get(key)
    }

    #[test]
    fn live_declarations_rebuild_reasoning_controls() {
        let built = build_phoenix_inference_models(
            &[stale_template("z-ai/glm-5.3")],
            &[effort_entry("z-ai/glm-5.3")],
            false,
            Some(0),
        )
        .expect("built");
        let live = &built[0];
        assert_eq!(compat_bool(live, "supportsReasoningEffort"), Some(true));
        assert_eq!(compat_raw(live, "thinkingFormat"), None);
        let expected: ThinkingLevelMap = [
            (ModelThinkingLevel::Off, None),
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, Some("low".to_string())),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high".to_string())),
            (ModelThinkingLevel::Xhigh, None),
            (ModelThinkingLevel::Max, Some("max".to_string())),
        ]
        .into_iter()
        .collect();
        assert_eq!(live.thinking_level_map, Some(expected));

        let built = build_phoenix_inference_models(
            &[stale_template("z-ai/glm-4.7")],
            &[toggle_entry("z-ai/glm-4.7")],
            false,
            Some(0),
        )
        .expect("built");
        let live = &built[0];
        assert_eq!(compat_bool(live, "supportsReasoningEffort"), Some(false));
        assert_eq!(
            compat_raw(live, "thinkingFormat"),
            Some(&serde_json::json!("openrouter"))
        );
        let expected: ThinkingLevelMap = [
            (ModelThinkingLevel::Minimal, None),
            (ModelThinkingLevel::Low, None),
            (ModelThinkingLevel::Medium, None),
            (ModelThinkingLevel::High, Some("high".to_string())),
            (ModelThinkingLevel::Xhigh, None),
            (ModelThinkingLevel::Max, None),
        ]
        .into_iter()
        .collect();
        assert_eq!(live.thinking_level_map, Some(expected));

        let built = build_phoenix_inference_models(
            &[stale_template("z-ai/glm-5.3")],
            &[route_entry("z-ai/glm-5.3")],
            false,
            Some(0),
        )
        .expect("built");
        let live = &built[0];
        assert_eq!(compat_bool(live, "supportsReasoningEffort"), None);
        assert_eq!(
            compat_raw(live, "thinkingFormat"),
            Some(&serde_json::json!("zai"))
        );
        let expected: ThinkingLevelMap = [(ModelThinkingLevel::High, Some("high".to_string()))]
            .into_iter()
            .collect();
        assert_eq!(live.thinking_level_map, Some(expected));

        let mut reasoning_free = route_entry("qwen/qwen3-coder");
        reasoning_free.supported_parameters = Some(vec!["max_tokens".into()]);
        let built = build_phoenix_inference_models(
            &[stale_template("qwen/qwen3-coder")],
            &[reasoning_free],
            false,
            Some(0),
        )
        .expect("built");
        let live = &built[0];
        assert_eq!(compat_bool(live, "supportsReasoningEffort"), Some(false));
        assert_eq!(compat_raw(live, "thinkingFormat"), None);
        assert_eq!(live.thinking_level_map, None);
    }

    #[test]
    fn new_live_models_get_the_conservative_default_plus_declared_controls() {
        let built = build_phoenix_inference_models(
            &[],
            &[effort_entry("vendor/new"), route_entry("vendor/plain")],
            false,
            Some(0),
        )
        .expect("built");
        let declared: Vec<Option<bool>> = built
            .iter()
            .map(|model| compat_bool(model, "supportsReasoningEffort"))
            .collect();
        assert_eq!(declared, vec![Some(true), Some(false)]);
    }

    #[test]
    fn sentinel_entries_join_only_the_resolved_endpoint() {
        const RESOLVED: &str = "https://gateway.example/api/v1";
        let mut sentinel = template_model("vendor/sentinel");
        sentinel.base_url = PHOENIX_INFERENCE_BASE_URL_SENTINEL.into();
        let mut resolved = template_model("vendor/resolved");
        resolved.base_url = RESOLVED.into();
        let mut foreign = template_model("vendor/foreign");
        foreign.base_url = "https://other.example/api/v1".into();
        let mut private = template_model("internal/secret");
        private.base_url = PHOENIX_INFERENCE_BASE_URL_SENTINEL.into();

        assert!(is_joinable_bundled_phoenix_inference_model(&sentinel, RESOLVED));
        assert!(is_joinable_bundled_phoenix_inference_model(&resolved, RESOLVED));
        assert!(!is_joinable_bundled_phoenix_inference_model(&foreign, RESOLVED));
        assert!(
            !is_joinable_bundled_phoenix_inference_model(&private, RESOLVED),
            "private ids are never joined from a bundled asset"
        );

        let mut models = vec![sentinel, resolved, foreign];
        resolve_phoenix_inference_sentinels(&mut models, RESOLVED);
        assert_eq!(models[0].base_url, RESOLVED);
        assert_eq!(models[1].base_url, RESOLVED);
        assert_eq!(models[2].base_url, "https://other.example/api/v1");
    }
}
