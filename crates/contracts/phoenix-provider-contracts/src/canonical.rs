pub mod catalog;
mod model;
pub mod models_dev;
mod name_builder;
mod registry;

pub use model::{CanonicalModel, Limit, Modalities, Modality, Pricing, PricingTier, ThinkingMode};
pub use name_builder::{
    canonical_name, map_provider_name, map_to_canonical_model, strip_openrouter_variant,
    strip_version_suffix,
};
pub use registry::{
    activate_default, activate_from_generated_file, activate_from_runtime, fetch_remote_catalog,
    load_cached_catalog, runtime_catalog_path, CanonicalModelRegistry, RemoteCatalog,
    GENERATED_CATALOG_FILE, GENERATED_CATALOG_FILE_ENV,
};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ModelMapping {
    pub provider_model: String,
    pub canonical_model: String,
}

impl ModelMapping {
    pub fn new(provider_model: impl Into<String>, canonical_model: impl Into<String>) -> Self {
        Self {
            provider_model: provider_model.into(),
            canonical_model: canonical_model.into(),
        }
    }
}

#[must_use]
pub fn recommended_models_from_registry(provider: &str) -> Vec<String> {
    let Ok(registry) = CanonicalModelRegistry::bundled() else {
        return vec![];
    };

    let registry_provider = map_provider_name(provider);
    let all = registry.get_all_models_for_provider(registry_provider);

    let mut models_with_dates: Vec<(String, Option<String>)> = all
        .iter()
        .filter(|m| m.modalities.input.contains(&Modality::Text) && m.tool_call)
        .filter(|m| match registry_provider {
            "openai" => !m.id.contains("realtime"),
            "google" => !m.id.contains("deep-research") && !m.id.contains("live"),
            _ => true,
        })
        .filter_map(|m| {
            let (_, name) = m.id.split_once('/')?;
            Some((
                provider_wire_name(provider, &m.id, name),
                m.release_date.clone(),
            ))
        })
        .collect();

    if matches!(provider, "google" | "xai") {
        models_with_dates.extend(
            mapping_report()
                .get("all_mappings")
                .and_then(|mappings| mappings.get(provider))
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|mapping| {
                    mapping
                        .get("provider_model")
                        .and_then(serde_json::Value::as_str)
                })
                .filter(|name| provider != "google" || google_generate_content_model(name))
                .map(|name| (name.to_string(), None)),
        );
    }

    models_with_dates.sort_by(|a, b| {
        let date_order = match (&a.1, &b.1) {
            (Some(date_a), Some(date_b)) => date_b.cmp(date_a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        date_order.then_with(|| a.0.cmp(&b.0))
    });

    let mut seen = std::collections::HashSet::new();
    models_with_dates.retain(|(name, _)| seen.insert(name.clone()));
    models_with_dates
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

fn google_generate_content_model(name: &str) -> bool {
    !name.contains("deep-research")
        && !name.contains("live")
        && !name.contains("image")
        && !name.contains("tts")
        && !name.contains("embedding")
}

/// Runtime mapping report. The checked-in report is optional; when it is
/// absent the mapping view is derived from the generated catalog so wire-name
/// lookups keep working without a compile-time embed.
pub const MAPPING_REPORT_FILE_ENV: &str = "PHOENIX_MAPPING_REPORT_FILE";
/// Retired default location. `config/catalogs/canonical/canonical_mapping_report.json`
/// was deleted when the report became runtime-generated; the name is kept for
/// API compatibility and is intentionally empty so path discovery finds no
/// stale file. Use `MAPPING_REPORT_FILE_ENV` to point at an operator-supplied
/// report.
pub const MAPPING_REPORT_RELATIVE: &str = "";

fn mapping_report_path() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os(MAPPING_REPORT_FILE_ENV)
        .filter(|value| !value.is_empty())
    {
        return Some(std::path::PathBuf::from(path));
    }
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.extend(cwd.ancestors().map(std::path::Path::to_path_buf));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            roots.extend(parent.ancestors().map(std::path::Path::to_path_buf));
        }
    }
    roots
        .into_iter()
        .map(|root| root.join(MAPPING_REPORT_RELATIVE))
        .find(|candidate| candidate.is_file())
}

fn mapping_report_from_generated_catalog() -> serde_json::Value {
    let Some(path) = runtime_catalog_path() else {
        return serde_json::json!({"all_mappings": {}, "unmapped_models": []});
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return serde_json::json!({"all_mappings": {}, "unmapped_models": []});
    };
    let Ok(catalog) = serde_json::from_str::<serde_json::Value>(&text) else {
        return serde_json::json!({"all_mappings": {}, "unmapped_models": []});
    };
    let Some(models) = catalog.get("models").and_then(serde_json::Value::as_array) else {
        return serde_json::json!({"all_mappings": {}, "unmapped_models": []});
    };
    let mut all_mappings = serde_json::Map::new();
    for model in models {
        let Some(id) = model.get("canonical_id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some((provider, name)) = id.split_once('/') else {
            continue;
        };
        let wire = model
            .get("upstream_name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(name);
        let entry = serde_json::json!({
            "provider_model": wire,
            "canonical_model": id,
        });
        if let Some(mappings) = all_mappings
            .entry(provider.to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()))
            .as_array_mut()
        {
            mappings.push(entry);
        }
    }
    serde_json::json!({
        "all_mappings": all_mappings,
        "unmapped_models": [],
    })
}

fn mapping_report() -> &'static serde_json::Value {
    static REPORT: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| {
        mapping_report_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .unwrap_or_else(mapping_report_from_generated_catalog)
    });
    &REPORT
}

#[must_use]
pub fn provider_wire_name(provider: &str, canonical_id: &str, canonical_name: &str) -> String {
    if map_provider_name(provider) == "anthropic" {
        return dotted_version_to_dash(canonical_name);
    }

    let mapped = mapping_report()
        .get("all_mappings")
        .and_then(|mappings| mappings.get(provider))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|mapping| {
            mapping
                .get("canonical_model")
                .and_then(serde_json::Value::as_str)
                == Some(canonical_id)
        })
        .filter_map(|mapping| {
            mapping
                .get("provider_model")
                .and_then(serde_json::Value::as_str)
        })
        .min_by_key(|name| (!name.ends_with("-latest"), name.len(), *name));
    mapped
        .or_else(|| {
            mapping_report()
                .get("unmapped_models")?
                .as_array()?
                .iter()
                .filter(|model| {
                    model.get("provider").and_then(serde_json::Value::as_str) == Some(provider)
                })
                .filter_map(|model| model.get("model").and_then(serde_json::Value::as_str))
                .find(|name| name.strip_suffix("-latest") == Some(canonical_name))
        })
        .unwrap_or(canonical_name)
        .to_string()
}

fn dotted_version_to_dash(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = String::with_capacity(name.len());
    for (i, &b) in bytes.iter().enumerate() {
        let surrounded_by_digits = i
            .checked_sub(1)
            .and_then(|previous| bytes.get(previous))
            .zip(bytes.get(i + 1))
            .is_some_and(|(previous, next)| {
                previous.is_ascii_digit() && next.is_ascii_digit()
            });
        if b == b'.' && surrounded_by_digits {
            out.push('-');
        } else {
            out.push(char::from(b));
        }
    }
    out
}

fn should_clear_catalog_pricing(provider: &str) -> bool {
    matches!(provider, "ollama" | "local")
}

#[must_use]
pub fn maybe_get_canonical_model(provider: &str, model: &str) -> Option<CanonicalModel> {
    maybe_get_canonical_model_with_variant_fallback(provider, model).map(|(canonical, _)| canonical)
}

#[must_use]
pub fn maybe_get_canonical_model_with_variant_fallback(
    provider: &str,
    model: &str,
) -> Option<(CanonicalModel, bool)> {
    let registry = CanonicalModelRegistry::bundled().ok()?;

    let (canonical_id, is_variant_fallback) =
        match map_to_canonical_model(provider, model, &registry) {
            Some(id) => (id, false),
            None if provider == "openrouter" => (
                map_to_canonical_model(provider, strip_openrouter_variant(model)?, &registry)?,
                true,
            ),
            None => return None,
        };
    let mut canonical = if let Some((canon_provider, canon_model)) = canonical_id.split_once('/') {
        registry.get(canon_provider, canon_model).cloned()?
    } else {
        return None;
    };

    if is_variant_fallback {
        canonical.limit.output = None;
        if model.ends_with(":thinking") {
            canonical.reasoning = Some(true);
        }
        canonical.cost = if model.ends_with(":free") {
            Pricing {
                input: Some(0.0),
                output: Some(0.0),
                ..Pricing::default()
            }
        } else {
            Pricing::default()
        };
    } else if should_clear_catalog_pricing(provider) {
        canonical.cost = Pricing::default();
    } else if name_builder::is_meta_provider(provider) && canonical.cost.has_no_usable_rate() {
        canonical.cost = host_catalog_pricing(provider, model, &registry).unwrap_or_default();
    } else {
        // First-party pricing is kept as catalogued.
    }

    Some((canonical, is_variant_fallback))
}

fn host_catalog_pricing(
    provider: &str,
    model: &str,
    registry: &CanonicalModelRegistry,
) -> Option<Pricing> {
    let host = map_provider_name(provider);
    let stripped = strip_version_suffix(model);
    let cost = registry
        .get(host, &stripped)
        .or_else(|| registry.get(host, model))
        .or_else(|| registry.get(host, &stripped.to_ascii_lowercase()))?
        .cost
        .clone();
    (!cost.has_no_usable_rate()).then_some(cost)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test_case::test_case("deepseek/deepseek-v4-flash:free"; "free")]
    #[test_case::test_case("deepseek/deepseek-v4-flash-0731:free"; "dated free")]
    #[test_case::test_case("deepseek/deepseek-v4-flash-0731:nitro"; "dated nitro")]
    #[test_case::test_case("deepseek/deepseek-v4-flash:floor"; "floor")]
    #[test_case::test_case("deepseek/deepseek-v4-flash:online"; "online")]
    #[test_case::test_case("deepseek/deepseek-v4-flash:batch"; "batch")]
    fn openrouter_variants_resolve_to_base_model(model: &str) {
        let canonical = maybe_get_canonical_model("openrouter", model).unwrap();
        let base = maybe_get_canonical_model("openrouter", "deepseek/deepseek-v4-flash").unwrap();
        assert_eq!(canonical.id, base.id);
        assert_eq!(canonical.limit.context, base.limit.context);
        assert_eq!(canonical.reasoning, base.reasoning);
        assert_eq!(canonical.modalities.input, base.modalities.input);
    }

    #[test]
    fn openrouter_exact_free_model_keeps_its_catalog_entry() {
        let model = "google/gemma-4-31b-it:free";
        let row = CanonicalModelRegistry::bundled()
            .unwrap()
            .get("openrouter", model)
            .cloned()
            .unwrap();
        let (canonical, is_variant_fallback) =
            maybe_get_canonical_model_with_variant_fallback("openrouter", model).unwrap();
        assert!(!is_variant_fallback);
        assert_eq!(canonical.id, row.id);
        assert!(row.limit.output.is_some());
        assert_eq!(canonical.limit.output, row.limit.output);
    }

    #[test]
    fn openrouter_thinking_variant_is_reasoning() {
        let base = maybe_get_canonical_model("openrouter", "qwen/qwen-plus-2025-07-28").unwrap();
        assert_eq!(base.reasoning, Some(false));

        let (thinking, is_variant_fallback) = maybe_get_canonical_model_with_variant_fallback(
            "openrouter",
            "qwen/qwen-plus-2025-07-28:thinking",
        )
        .unwrap();
        assert!(is_variant_fallback);
        assert_eq!(thinking.id, base.id);
        assert_eq!(thinking.reasoning, Some(true));
    }

    #[test]
    fn non_openrouter_colon_model_does_not_resolve_to_base_model() {
        assert!(maybe_get_canonical_model("deepseek", "deepseek-v4-flash").is_some());
        assert!(maybe_get_canonical_model("deepseek", "deepseek-v4-flash:free").is_none());
    }

    #[test_case::test_case("deepseek/deepseek-v4-flash:free"; "free")]
    #[test_case::test_case("deepseek/deepseek-v4-flash-0731:free"; "dated free")]
    fn openrouter_free_fallback_has_zero_cost(model: &str) {
        let paid = maybe_get_canonical_model("openrouter", "deepseek/deepseek-v4-flash").unwrap();
        assert!(paid.cost.input.is_some_and(|price| price > 0.0));
        assert!(paid.cost.output.is_some_and(|price| price > 0.0));

        let free = maybe_get_canonical_model("openrouter", model).unwrap();
        assert_eq!(free.id, paid.id);
        assert_eq!(free.limit.context, paid.limit.context);
        assert_eq!(free.cost.input, Some(0.0));
        assert_eq!(free.cost.output, Some(0.0));
        assert_eq!(free.cost.cache_read, None);
        assert_eq!(free.cost.cache_write, None);
        assert!(free.cost.tiers.is_empty());
        let usage = crate::conversation::token_usage::Usage {
            input_tokens: Some(1_000_000),
            output_tokens: Some(1_000_000),
            total_tokens: None,
            cache_read_input_tokens: Some(100_000),
            cache_write_input_tokens: Some(100_000),
        };
        assert_eq!(free.cost.estimate_cost(&usage), Some(0.0));
    }

    #[test_case::test_case("deepseek/deepseek-v4-flash:batch"; "batch")]
    #[test_case::test_case("deepseek/deepseek-v4-flash:nitro"; "nitro")]
    fn openrouter_variant_fallback_has_no_catalog_price(model: &str) {
        let canonical = maybe_get_canonical_model("openrouter", model).unwrap();
        assert_eq!(canonical.cost.input, None);
        assert_eq!(canonical.cost.output, None);
        assert_eq!(canonical.cost.cache_read, None);
        assert_eq!(canonical.cost.cache_write, None);
        assert!(canonical.cost.tiers.is_empty());
        assert_eq!(
            canonical
                .cost
                .estimate_cost(&crate::conversation::token_usage::Usage::default()),
            None
        );
    }

    #[test]
    fn ollama_models_have_zero_cost() {
        let canonical = maybe_get_canonical_model("ollama", "mistral-nemo")
            .expect("mistral-nemo should resolve via ollama");
        assert_eq!(canonical.cost.input, None);
        assert_eq!(canonical.cost.output, None);
        assert!(
            canonical.limit.context > 0,
            "context limit should be preserved"
        );
    }

    #[test]
    fn azure_foundry_models_use_inferred_provider_pricing() {
        let canonical = maybe_get_canonical_model("azure_foundry", "gpt-5")
            .expect("gpt-5 should resolve through the Azure catalog");
        assert_eq!(canonical.limit.context, 400_000);
        let openai = maybe_get_canonical_model("openai", "gpt-5")
            .expect("gpt-5 should resolve for its first-party provider");
        assert_eq!(canonical.cost.input, openai.cost.input);
        assert_eq!(canonical.cost.output, openai.cost.output);
        assert!(canonical.cost.input.is_some_and(|price| price > 0.0));
        assert!(canonical.cost.output.is_some_and(|price| price > 0.0));
    }

    #[test]
    fn meta_provider_zero_priced_inference_prefers_the_host_catalog_rate() {
        let canonical = maybe_get_canonical_model("azure_foundry", "llama-3.3-70b-instruct")
            .expect("llama-3.3-70b-instruct should resolve");
        assert_eq!(canonical.cost.input, Some(0.71));
        assert_eq!(canonical.cost.output, Some(0.71));
        assert!(canonical.limit.context > 0);
    }

    #[test]
    fn meta_provider_zero_priced_inference_reports_no_cost_without_a_host_rate() {
        let canonical = maybe_get_canonical_model("databricks", "llama-3.3-70b-instruct")
            .expect("llama-3.3-70b-instruct should resolve");
        assert_eq!(canonical.cost.input, None);
        assert_eq!(canonical.cost.output, None);
        assert!(canonical.limit.context > 0);
    }

    #[test]
    fn cloud_provider_retains_cost() {
        let canonical = maybe_get_canonical_model("anthropic", "claude-sonnet-4-5-20250929")
            .expect("claude-sonnet-4.5 should resolve");
        assert!(canonical.cost.input.is_some());
        assert!(canonical.cost.output.is_some());
    }

    #[test]
    fn anthropic_opus_5_resolves() {
        let canonical = maybe_get_canonical_model("anthropic", "claude-opus-5")
            .expect("claude-opus-5 should resolve");
        assert_eq!(canonical.limit.context, 1_000_000);
        assert_eq!(canonical.limit.output, Some(128_000));
        assert!(canonical.cost.input.is_some());
        assert!(canonical.cost.output.is_some());
    }

    #[test]
    fn anthropic_opus_5_5_resolves_with_always_on_adaptive_thinking() {
        let canonical = maybe_get_canonical_model("anthropic", "claude-opus-5-5")
            .expect("claude-opus-5-5 should resolve");
        assert_eq!(canonical.id, "anthropic/claude-opus-5.5");
        assert_eq!(canonical.limit.context, 1_000_000);
        assert_eq!(canonical.limit.output, Some(128_000));
        assert_eq!(
            canonical.thinking_mode,
            Some(ThinkingMode::AlwaysOnAdaptive)
        );
        assert_eq!(canonical.cost.input, Some(4.0));
        assert_eq!(canonical.cost.output, Some(20.0));
    }

    #[test]
    fn openai_gpt_6_sol_and_luna_resolve() {
        for (model, input_cost) in [("gpt-6-sol", 2.0), ("gpt-6-luna", 0.1)] {
            let canonical = maybe_get_canonical_model("openai", model)
                .unwrap_or_else(|| panic!("{model} should resolve"));
            assert_eq!(canonical.limit.context, 1_050_000);
            assert_eq!(canonical.limit.output, Some(128_000));
            assert_eq!(canonical.cost.input, Some(input_cost));
            assert!(canonical.tool_call);
        }
    }

    #[test]
    fn kimi_code_k3_resolves_with_reasoning_and_context_limit() {
        let canonical = maybe_get_canonical_model("kimi_code", "k3")
            .expect("kimi_code/k3 should resolve via kimi-code-plan-cn provider mapping");
        assert_eq!(canonical.limit.context, 1_048_576);
        assert_eq!(canonical.reasoning, Some(true));
        assert_eq!(canonical.temperature, Some(false));
    }

    #[test]
    fn recommended_google_models_use_generate_content() {
        let models = recommended_models_from_registry("google");
        assert!(!models.iter().any(|model| model.contains("deep-research")));
        assert!(!models.iter().any(|model| model.contains("live")));
        assert!(models.iter().any(|model| model == "gemini-2.5-pro"));
        assert!(models.iter().any(|model| model == "gemini-2.0-flash"));
        assert!(models.iter().any(|model| model == "gemini-2.0-flash-lite"));
        assert!(models.iter().any(|model| model == "gemini-3-pro-preview"));
    }

    #[test]
    fn anthropic_wire_name_uses_dashed_versions() {
        assert_eq!(
            provider_wire_name(
                "anthropic",
                "anthropic/claude-sonnet-4.5",
                "claude-sonnet-4.5"
            ),
            "claude-sonnet-4-5"
        );
        assert_eq!(
            provider_wire_name("anthropic", "anthropic/claude-opus-5", "claude-opus-5"),
            "claude-opus-5"
        );
        assert_eq!(
            provider_wire_name("openai", "openai/gpt-5.2", "gpt-5.2"),
            "gpt-5.2"
        );
        assert_eq!(
            provider_wire_name("openai", "openai/gpt-5.2-chat", "gpt-5.2-chat"),
            "gpt-5.2-chat-latest"
        );
        assert_eq!(
            provider_wire_name("openai", "openai/gpt-5.3-chat", "gpt-5.3-chat"),
            "gpt-5.3-chat-latest"
        );
    }

    #[test]
    fn xai_models_include_provider_inventory_aliases() {
        let models = recommended_models_from_registry("xai");
        assert!(models.iter().any(|model| model == "grok-3"));
        assert!(models.iter().any(|model| model == "grok-3-mini"));
        assert!(models.iter().any(|model| model == "grok-4-0709"));
        assert!(models.iter().any(|model| model == "grok-code-fast-1"));
    }
}
