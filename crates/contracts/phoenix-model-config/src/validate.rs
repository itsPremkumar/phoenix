//! Pure semantic validation. No IO, no environment reads, no clock access.
//!
//! Each public validator returns every issue it finds rather than failing fast,
//! so `phoenix config models doctor` can report a complete fix list in one pass.
//! `validate_all` adds the cross-file invariants (foreign keys, alias
//! collisions, operator caps) that cannot be checked from a single file.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::schema::{
    ModelsConfig, OperatorConfig, ProvidersConfig,
};

const EXPECTED_SCHEMA_VERSION: u32 = 1;

/// A single actionable validation error. `code` is stable and machine-readable
/// (it matches the gate ids in the architecture plan); `path` is a dotted,
/// zero-based path into the parsed config.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {path}: {message}")]
pub struct ConfigIssue {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

fn issue(
    issues: &mut Vec<ConfigIssue>,
    code: &'static str,
    path: impl AsRef<str>,
    message: impl AsRef<str>,
) {
    issues.push(ConfigIssue {
        code,
        path: path.as_ref().to_string(),
        message: message.as_ref().to_string(),
    });
}

/// `^[A-Z][A-Z0-9_]*$` without a regex dependency.
fn is_valid_env_name(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_uppercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Aliases and provider aliases are short, whitespace-free identifiers. Slash
/// and dot are allowed so a canonical-looking id can also be aliased.
fn is_valid_alias_key(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '/'
        })
}

/// Conservative secret heuristic. It is deliberately biased toward known
/// credential prefixes plus high-entropy opaque tokens; URLs, canonical ids,
/// and env var *names* are excluded so ordinary config values do not trip it.
fn looks_like_secret(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const PREFIXES: &[&str] = &[
        "sk-",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "rk_test_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "xoxr-",
        "-----begin ",
        "bearer ",
    ];
    if PREFIXES.iter().any(|prefix| lower.starts_with(prefix)) {
        return true;
    }
    if trimmed.starts_with("AKIA") && trimmed.len() >= 20 {
        return true;
    }
    if trimmed.starts_with("AIza") && trimmed.len() >= 35 {
        return true;
    }
    // Opaque token: long, no URL/canonical-id separators, mixed character
    // classes. Env names (uppercase + digits + underscore only) are excluded.
    trimmed.len() >= 40
        && !trimmed.contains("://")
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '+' || c == '/')
        && trimmed.chars().any(|c| c.is_ascii_digit())
        && trimmed.chars().any(|c| c.is_ascii_uppercase())
        && trimmed.chars().any(|c| c.is_ascii_lowercase())
}

/// Keys that would introduce pattern-based (substring/family) pricing.
fn is_pricing_rule_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    [
        "families",
        "contains",
        "prefix",
        "pattern",
        "glob",
        "wildcard",
        "regex",
        "starts_with",
        "ends_with",
        "match",
    ]
    .contains(&lower.as_str())
}

/// Price fields that are forbidden specifically in operator config. Budget
/// fields such as `max_cost_usd` are policy caps, not prices, so this uses
/// exact matches only.
fn is_operator_price_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "price" | "prices" | "pricing" | "cost" | "costs" | "cost_per_million"
    )
}

/// Walk the serialized config so the secret and substring-pricing gates cover
/// every string and key, including future fields added to the schema.
fn scan_json(value: &Value, path: &str, operator: bool, issues: &mut Vec<ConfigIssue>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if is_pricing_rule_key(key) {
                    issue(
                        issues,
                        "E_SUBSTRING_PRICING",
                        &child_path,
                        format!("pricing rule key '{key}' is not allowed; pricing is exact-id only"),
                    );
                }
                if operator && is_operator_price_key(key) {
                    issue(
                        issues,
                        "E_SUBSTRING_PRICING",
                        &child_path,
                        format!("operator config must not contain price field '{key}'"),
                    );
                }
                scan_json(child, &child_path, operator, issues);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                scan_json(item, &format!("{path}[{index}]"), operator, issues);
            }
        }
        Value::String(text) if looks_like_secret(text) => {
            issue(
                issues,
                "E_ENV_VALUE",
                path,
                format!("value at '{path}' looks like a secret; config may hold env var NAMES only"),
            );
        }
        _ => {}
    }
}

fn check_schema_version(version: u32, path: &str, issues: &mut Vec<ConfigIssue>) {
    if version != EXPECTED_SCHEMA_VERSION {
        issue(
            issues,
            "E_SCHEMA_VERSION",
            path,
            format!(
                "unsupported schema_version {version}; expected {EXPECTED_SCHEMA_VERSION}"
            ),
        );
    }
}

fn check_reference(
    value: &str,
    profile_local: &BTreeSet<&str>,
    canonical_ids: &BTreeSet<&str>,
    alias_keys: &BTreeSet<&str>,
    path: &str,
    code: &'static str,
    label: &str,
    issues: &mut Vec<ConfigIssue>,
) {
    if value.trim().is_empty()
        || !(profile_local.contains(value)
            || canonical_ids.contains(value)
            || alias_keys.contains(value))
    {
        issue(
            issues,
            code,
            path,
            format!("{label} reference '{value}' does not resolve in this profile"),
        );
    }
}

/// Validate `config/models.toml` in isolation. Cross-file checks live in
/// `validate_all`.
pub fn validate_models(config: &ModelsConfig) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    check_schema_version(config.schema_version, "schema_version", &mut issues);

    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    for (index, model) in config.models.iter().enumerate() {
        let path = format!("models[{index}]");
        if model.canonical_id.trim().is_empty() {
            issue(
                &mut issues,
                "E_MODEL_ID_EMPTY",
                format!("{path}.canonical_id"),
                "canonical_id must not be empty",
            );
        }
        if !seen_ids.insert(model.canonical_id.as_str()) {
            issue(
                &mut issues,
                "E_MODEL_DUP_ID",
                format!("{path}.canonical_id"),
                format!("duplicate canonical_id '{}'", model.canonical_id),
            );
        }
        if model.provider.trim().is_empty() {
            issue(
                &mut issues,
                "E_FK_PROVIDER_MISSING",
                format!("{path}.provider"),
                "model provider must be a provider id",
            );
        }
        if model.upstream_name.trim().is_empty() {
            issue(
                &mut issues,
                "E_UPSTREAM_NAME_EMPTY",
                format!("{path}.upstream_name"),
                "upstream wire name must not be empty",
            );
        }
        if model.context_window == 0 || model.max_output_tokens == 0 {
            issue(
                &mut issues,
                "E_LIMIT_INVALID",
                &path,
                "context_window and max_output_tokens must be greater than zero",
            );
        }

        let cost = &model.cost_per_million;
        for (field, value) in [
            ("input", cost.input),
            ("output", cost.output),
            ("cache_read", cost.cache_read),
            ("cache_write", cost.cache_write),
        ] {
            if !value.is_finite() || value < 0.0 {
                issue(
                    &mut issues,
                    "E_PRICE_INVALID",
                    format!("{path}.cost_per_million.{field}"),
                    format!("price '{field}' must be a finite, non-negative number"),
                );
            }
        }
        for (tier_index, tier) in cost.tiers.iter().enumerate() {
            let tier_path = format!("{path}.cost_per_million.tiers[{tier_index}]");
            if tier.input < 0.0 || tier.output < 0.0 {
                issue(
                    &mut issues,
                    "E_PRICE_INVALID",
                    &tier_path,
                    "tier prices must be non-negative",
                );
            }
        }
    }

    let canonical_ids: BTreeSet<&str> = config
        .models
        .iter()
        .map(|model| model.canonical_id.as_str())
        .collect();
    for (alias, target) in &config.aliases {
        let path = format!("aliases.{alias}");
        if !is_valid_alias_key(alias) {
            issue(
                &mut issues,
                "E_ALIAS_INVALID",
                &path,
                format!("alias '{alias}' is not a valid identifier"),
            );
        }
        if !canonical_ids.contains(target.as_str()) {
            issue(
                &mut issues,
                "E_ALIAS_UNRESOLVED",
                &path,
                format!("alias '{alias}' targets unknown canonical id '{target}'"),
            );
        }
    }

    if let Ok(value) = serde_json::to_value(config) {
        scan_json(&value, "", false, &mut issues);
    }
    issues
}

/// Validate `config/providers.toml` in isolation.
pub fn validate_providers(config: &ProvidersConfig) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    check_schema_version(config.schema_version, "schema_version", &mut issues);

    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    let mut seen_aliases: BTreeMap<&str, &str> = BTreeMap::new();
    for (index, provider) in config.providers.iter().enumerate() {
        let path = format!("providers[{index}]");
        if provider.id.trim().is_empty() {
            issue(
                &mut issues,
                "E_PROVIDER_ID_EMPTY",
                format!("{path}.id"),
                "provider id must not be empty",
            );
        }
        if !seen_ids.insert(provider.id.as_str()) {
            issue(
                &mut issues,
                "E_PROVIDER_MULTI_URL",
                format!("{path}.id"),
                format!(
                    "duplicate provider id '{}'; one base URL per provider — use a distinct id per protocol variant",
                    provider.id
                ),
            );
        }

        let base_url = provider.base_url.trim();
        if base_url.is_empty() {
            issue(
                &mut issues,
                "E_PROVIDER_URL_MISSING",
                format!("{path}.base_url"),
                "provider must declare exactly one base URL",
            );
        }
        if base_url
            .trim_end_matches('/')
            .to_ascii_lowercase()
            .ends_with("/chat/completions")
        {
            issue(
                &mut issues,
                "E_PROVIDER_URL_SUFFIX",
                format!("{path}.base_url"),
                "base_url must not include a /chat/completions suffix",
            );
        }

        if let Some(env_name) = provider.api_key_env.as_deref() {
            if !is_valid_env_name(env_name) {
                issue(
                    &mut issues,
                    "E_ENV_KEY_SHAPE",
                    format!("{path}.api_key_env"),
                    format!("env var name '{env_name}' must match ^[A-Z][A-Z0-9_]*$"),
                );
            }
        }

        for alias in &provider.aliases {
            if !is_valid_alias_key(alias) {
                issue(
                    &mut issues,
                    "E_ALIAS_INVALID",
                    format!("{path}.aliases"),
                    format!("provider alias '{alias}' is not a valid identifier"),
                );
            }
            if let Some(previous) = seen_aliases.insert(alias.as_str(), provider.id.as_str()) {
                if previous != provider.id.as_str() {
                    issue(
                        &mut issues,
                        "E_ALIAS_COLLISION",
                        format!("{path}.aliases"),
                        format!("provider alias '{alias}' is claimed by both '{previous}' and '{}'", provider.id),
                    );
                }
            }
        }
    }

    if let Ok(value) = serde_json::to_value(config) {
        scan_json(&value, "", false, &mut issues);
    }
    issues
}

/// Validate the operator profile in isolation. Model references cannot be
/// resolved here because the catalog is not in scope; `validate_all` does that.
pub fn validate_operator(config: &OperatorConfig) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    check_schema_version(config.schema_version, "schema_version", &mut issues);

    if config.profile.trim().is_empty() || !config.profiles.contains_key(&config.profile) {
        issue(
            &mut issues,
            "E_PROFILE_UNDEFINED",
            "profile",
            format!("active profile '{}' is not declared in profiles", config.profile),
        );
    }
    if config.defaults.default_provider.trim().is_empty() {
        issue(
            &mut issues,
            "E_FK_PROVIDER_MISSING",
            "defaults.default_provider",
            "default_provider must name a provider",
        );
    }
    if let (Some(base), Some(max)) = (
        config.defaults.retry_base_delay_ms,
        config.defaults.retry_max_delay_ms,
    ) {
        if base > max {
            issue(
                &mut issues,
                "E_RETRY_ORDER",
                "defaults.retry_max_delay_ms",
                "retry_base_delay_ms must not exceed retry_max_delay_ms",
            );
        }
    }

    for (name, profile) in &config.profiles {
        let path = format!("profiles.{name}");
        if profile.default_model.trim().is_empty() {
            issue(
                &mut issues,
                "E_DEFAULT_UNRESOLVED",
                format!("{path}.default_model"),
                "each profile must declare one default_model",
            );
        }
        for (cap_name, cap) in &profile.models {
            if cap.canonical_id.trim().is_empty() {
                issue(
                    &mut issues,
                    "E_CAP_INVALID",
                    format!("{path}.models.{cap_name}.canonical_id"),
                    "cap canonical_id must not be empty",
                );
            }
            if cap.max_output_tokens_cap == Some(0) || cap.context_window_cap == Some(0) {
                issue(
                    &mut issues,
                    "E_CAP_INVALID",
                    format!("{path}.models.{cap_name}"),
                    "cap values must be greater than zero when present",
                );
            }
        }
    }

    if let Ok(value) = serde_json::to_value(config) {
        scan_json(&value, "", true, &mut issues);
    }
    issues
}

/// Full validation across all three editable files, including the cross-file
/// invariants (I1, I2, I4, I5, I8, I9 from the architecture plan).
pub fn validate_all(
    models: &ModelsConfig,
    providers: &ProvidersConfig,
    operator: &OperatorConfig,
) -> Vec<ConfigIssue> {
    let mut issues = validate_models(models);
    issues.extend(validate_providers(providers));
    issues.extend(validate_operator(operator));

    let provider_ids: BTreeSet<&str> = providers
        .providers
        .iter()
        .map(|provider| provider.id.as_str())
        .collect();
    let canonical_ids: BTreeSet<&str> = models
        .models
        .iter()
        .map(|model| model.canonical_id.as_str())
        .collect();
    let alias_keys: BTreeSet<&str> = models.aliases.keys().map(String::as_str).collect();
    let models_by_id: BTreeMap<&str, &crate::schema::ModelEntry> = models
        .models
        .iter()
        .map(|model| (model.canonical_id.as_str(), model))
        .collect();

    // I8: every model points at a declared provider.
    for (index, model) in models.models.iter().enumerate() {
        if !provider_ids.contains(model.provider.as_str()) {
            issue(
                &mut issues,
                "E_FK_PROVIDER_MISSING",
                format!("models[{index}].provider"),
                format!("unknown provider '{}'", model.provider),
            );
        }
    }

    // I1/I8: aliases must not shadow canonical ids or provider ids.
    for alias in models.aliases.keys() {
        if canonical_ids.contains(alias.as_str()) || provider_ids.contains(alias.as_str()) {
            issue(
                &mut issues,
                "E_ALIAS_COLLISION",
                format!("aliases.{alias}"),
                format!("alias '{alias}' collides with a canonical id or provider id"),
            );
        }
    }
    for provider in &providers.providers {
        for alias in &provider.aliases {
            if canonical_ids.contains(alias.as_str()) || alias_keys.contains(alias.as_str()) {
                issue(
                    &mut issues,
                    "E_ALIAS_COLLISION",
                    format!("providers.{}.aliases", provider.id),
                    format!("provider alias '{alias}' collides with a canonical id or model alias"),
                );
            }
        }
    }

    // I4/I8: operator selections must resolve, and caps must not exceed the
    // authoritative canonical limits.
    for (name, profile) in &operator.profiles {
        let path = format!("profiles.{name}");
        let local: BTreeSet<&str> = profile.models.keys().map(String::as_str).collect();

        check_reference(
            &profile.default_model,
            &local,
            &canonical_ids,
            &alias_keys,
            &format!("{path}.default_model"),
            "E_DEFAULT_UNRESOLVED",
            "default_model",
            &mut issues,
        );
        let eval_model = profile.eval_model.as_deref().unwrap_or(&profile.default_model);
        check_reference(
            eval_model,
            &local,
            &canonical_ids,
            &alias_keys,
            &format!("{path}.eval_model"),
            "E_EVAL_UNDEFINED",
            "eval_model",
            &mut issues,
        );
        if let Some(judge_model) = profile.judge_model.as_deref() {
            check_reference(
                judge_model,
                &local,
                &canonical_ids,
                &alias_keys,
                &format!("{path}.judge_model"),
                "E_JUDGE_UNDEFINED",
                "judge_model",
                &mut issues,
            );
        }

        for (cap_name, cap) in &profile.models {
            let cap_path = format!("{path}.models.{cap_name}");
            match models_by_id.get(cap.canonical_id.as_str()) {
                Some(model) => {
                    if let Some(limit) = cap.max_output_tokens_cap {
                        if limit > model.max_output_tokens {
                            issue(
                                &mut issues,
                                "E_CAP_OVER_CAP",
                                format!("{cap_path}.max_output_tokens_cap"),
                                format!(
                                    "cap {limit} exceeds canonical max_output_tokens {}",
                                    model.max_output_tokens
                                ),
                            );
                        }
                    }
                    if let Some(limit) = cap.context_window_cap {
                        if limit > model.context_window {
                            issue(
                                &mut issues,
                                "E_CAP_OVER_CAP",
                                format!("{cap_path}.context_window_cap"),
                                format!(
                                    "cap {limit} exceeds canonical context_window {}",
                                    model.context_window
                                ),
                            );
                        }
                    }
                }
                None => issue(
                    &mut issues,
                    "E_FK_MODEL_MISSING",
                    format!("{cap_path}.canonical_id"),
                    format!("unknown canonical id '{}'", cap.canonical_id),
                ),
            }
            if let Some(provider) = cap.provider.as_deref() {
                if !provider_ids.contains(provider) {
                    issue(
                        &mut issues,
                        "E_FK_PROVIDER_MISSING",
                        format!("{cap_path}.provider"),
                        format!("unknown provider '{provider}'"),
                    );
                }
            }
        }
    }

    if !provider_ids.contains(operator.defaults.default_provider.as_str())
        && !operator.defaults.default_provider.trim().is_empty()
    {
        issue(
            &mut issues,
            "E_FK_PROVIDER_MISSING",
            "defaults.default_provider",
            format!("unknown provider '{}'", operator.defaults.default_provider),
        );
    }

    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{ModelEntry, ModelsConfig, OperatorConfig, ProviderEntry, ProvidersConfig};
    use serde_json::{json, Value};

    fn minimal_models() -> ModelsConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "models": [{
                "canonical_id": "openai/gpt-4o-mini",
                "provider": "openrouter",
                "upstream_name": "openai/gpt-4o-mini",
                "display_name": "GPT-4o mini",
                "context_window": 128000,
                "max_output_tokens": 16384,
                "cost_per_million": {
                    "input": 0.15,
                    "output": 0.60,
                    "cache_read": 0.075,
                    "cache_write": 0.0
                },
                "capabilities": { "text_input": "supported", "tool_calling": "supported" },
                "tags": ["chat"],
                "enabled": true
            }],
            "aliases": { "chat": "openai/gpt-4o-mini" }
        }))
        .unwrap()
    }

    fn minimal_providers() -> ProvidersConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "providers": [{
                "id": "openrouter",
                "display_name": "OpenRouter",
                "api": "openai-compatible",
                "wire_protocol": "openai_compatible",
                "base_url": "https://openrouter.ai/api/v1",
                "api_key_env": "OPENROUTER_API_KEY",
                "auth_type": "api_key",
                "aliases": ["or"],
                "timeout_ms": 120000,
                "enabled": true
            }]
        }))
        .unwrap()
    }

    fn minimal_operator() -> OperatorConfig {
        serde_json::from_value(json!({
            "schema_version": 1,
            "profile": "default",
            "defaults": { "default_provider": "openrouter" },
            "profiles": {
                "default": {
                    "default_model": "chat",
                    "eval_model": "chat",
                    "judge_model": "chat"
                }
            }
        }))
        .unwrap()
    }

    fn codes(issues: &[ConfigIssue]) -> Vec<&'static str> {
        issues.iter().map(|issue| issue.code).collect()
    }

    fn with_json<T: serde::Serialize + serde::de::DeserializeOwned>(base: &T, patch: Value) -> T {
        let value = serde_json::to_value(base).unwrap();
        let mut merged = value.as_object().unwrap().clone();
        for (key, child) in patch.as_object().unwrap() {
            merged.insert(key.clone(), child.clone());
        }
        serde_json::from_value(Value::Object(merged)).unwrap()
    }

    #[test]
    fn valid_configuration_has_no_issues() {
        let issues = validate_all(
            &minimal_models(),
            &minimal_providers(),
            &minimal_operator(),
        );
        assert!(issues.is_empty(), "unexpected issues: {issues:?}");
    }

    #[test]
    fn rejects_wrong_schema_version_in_all_three_files() {
        let m = with_json(&minimal_models(), json!({ "schema_version": 2 }));
        let p = with_json(&minimal_providers(), json!({ "schema_version": 99 }));
        let o = with_json(&minimal_operator(), json!({ "schema_version": 0 }));
        assert_eq!(validate_models(&m)[0].code, "E_SCHEMA_VERSION");
        assert_eq!(validate_providers(&p)[0].code, "E_SCHEMA_VERSION");
        assert_eq!(validate_operator(&o)[0].code, "E_SCHEMA_VERSION");
    }

    #[test]
    fn rejects_duplicate_canonical_ids() {
        let mut models = minimal_models();
        let duplicate: ModelEntry = models.models[0].clone();
        models.models.push(duplicate);
        assert!(codes(&validate_models(&models)).contains(&"E_MODEL_DUP_ID"));
    }

    #[test]
    fn rejects_unresolved_and_invalid_aliases() {
        let mut models = minimal_models();
        models.aliases.insert("broken".into(), "missing/id".into());
        models.aliases.insert("bad alias".into(), "openai/gpt-4o-mini".into());
        let found = codes(&validate_models(&models));
        assert!(found.contains(&"E_ALIAS_UNRESOLVED"));
        assert!(found.contains(&"E_ALIAS_INVALID"));
    }

    #[test]
    fn rejects_missing_provider_fk() {
        let mut models = minimal_models();
        models.models[0].provider = "nowhere".into();
        let issues = validate_all(&models, &minimal_providers(), &minimal_operator());
        assert!(codes(&issues).contains(&"E_FK_PROVIDER_MISSING"));
    }

    #[test]
    fn rejects_alias_colliding_with_provider_id() {
        let mut models = minimal_models();
        models.aliases.insert("openrouter".into(), "openai/gpt-4o-mini".into());
        let issues = validate_all(&models, &minimal_providers(), &minimal_operator());
        assert!(codes(&issues).contains(&"E_ALIAS_COLLISION"));
    }

    #[test]
    fn rejects_bad_env_names_and_accepts_good_ones() {
        assert!(is_valid_env_name("OPENROUTER_API_KEY"));
        assert!(is_valid_env_name("A1"));
        assert!(!is_valid_env_name("ollama"));
        assert!(!is_valid_env_name("1KEY"));
        assert!(!is_valid_env_name("_KEY"));
        assert!(!is_valid_env_name("OPEN-KEY"));
        assert!(!is_valid_env_name(""));

        let mut providers = minimal_providers();
        providers.providers[0].api_key_env = Some("lowercase_key".into());
        assert!(codes(&validate_providers(&providers)).contains(&"E_ENV_KEY_SHAPE"));

        providers.providers[0].api_key_env = None;
        assert!(!codes(&validate_providers(&providers)).contains(&"E_ENV_KEY_SHAPE"));
    }

    #[test]
    fn rejects_completions_suffix_and_duplicate_provider_ids() {
        let mut providers = minimal_providers();
        providers.providers[0].base_url = "https://x/v1/chat/completions".into();
        assert!(codes(&validate_providers(&providers)).contains(&"E_PROVIDER_URL_SUFFIX"));

        let mut providers = minimal_providers();
        let mut duplicate: ProviderEntry = providers.providers[0].clone();
        duplicate.base_url = "https://other.example/v1".into();
        providers.providers.push(duplicate);
        assert!(codes(&validate_providers(&providers)).contains(&"E_PROVIDER_MULTI_URL"));
    }

    #[test]
    fn rejects_secret_looking_values() {
        assert!(looks_like_secret("sk-proj-AbC123defGHI456jklMNO789pqrSTU"));
        assert!(looks_like_secret("ghp_abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(!looks_like_secret("OPENROUTER_API_KEY"));
        assert!(!looks_like_secret("https://openrouter.ai/api/v1"));
        assert!(!looks_like_secret("openai/gpt-4o-mini"));

        let mut providers = minimal_providers();
        providers.providers[0].display_name = "sk-abcdef1234567890ABCDEF".into();
        assert!(codes(&validate_providers(&providers)).contains(&"E_ENV_VALUE"));
    }

    #[test]
    fn rejects_substring_pricing_rules_and_operator_prices() {
        let mut models = minimal_models();
        models.aliases.insert("contains".into(), "openai/gpt-4o-mini".into());
        assert!(codes(&validate_models(&models)).contains(&"E_SUBSTRING_PRICING"));

        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "price".into(),
            serde_json::from_value(json!({ "canonical_id": "openai/gpt-4o-mini" })).unwrap(),
        );
        assert!(codes(&validate_operator(&operator)).contains(&"E_SUBSTRING_PRICING"));
    }

    #[test]
    fn rejects_unresolved_default_eval_and_judge() {
        let mut operator = minimal_operator();
        let profile = operator.profiles.get_mut("default").unwrap();
        profile.default_model = "nope".into();
        profile.eval_model = Some("missing-eval".into());
        profile.judge_model = Some("missing-judge".into());
        let found = codes(&validate_all(
            &minimal_models(),
            &minimal_providers(),
            &operator,
        ));
        assert!(found.contains(&"E_DEFAULT_UNRESOLVED"));
        assert!(found.contains(&"E_EVAL_UNDEFINED"));
        assert!(found.contains(&"E_JUDGE_UNDEFINED"));
    }

    #[test]
    fn accepts_profile_local_model_names_as_defaults() {
        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "fast".into(),
            serde_json::from_value(json!({ "canonical_id": "openai/gpt-4o-mini" })).unwrap(),
        );
        operator.profiles.get_mut("default").unwrap().default_model = "fast".into();
        operator.profiles.get_mut("default").unwrap().eval_model = Some("fast".into());
        let issues = validate_all(&minimal_models(), &minimal_providers(), &operator);
        assert!(issues.is_empty(), "unexpected issues: {issues:?}");
    }

    #[test]
    fn rejects_caps_above_canonical_limits() {
        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "fast".into(),
            serde_json::from_value(json!({
                "canonical_id": "openai/gpt-4o-mini",
                "max_output_tokens_cap": 20000,
                "context_window_cap": 200000
            }))
            .unwrap(),
        );
        let found = codes(&validate_all(
            &minimal_models(),
            &minimal_providers(),
            &operator,
        ));
        assert_eq!(
            found.iter().filter(|&&code| code == "E_CAP_OVER_CAP").count(),
            2
        );
    }

    #[test]
    fn rejects_unknown_active_profile() {
        let operator = with_json(&minimal_operator(), json!({ "profile": "absent" }));
        assert!(codes(&validate_operator(&operator)).contains(&"E_PROFILE_UNDEFINED"));
    }

    #[test]
    fn env_name_regex_helper_matches_documented_pattern() {
        // Exercised directly because config holds names, never values.
        for good in ["A", "Z9", "OPENAI_API_KEY", "KEY_1_2"] {
            assert!(is_valid_env_name(good), "{good} should be valid");
        }
        for bad in ["", "a", "9KEY", "_KEY", "KEY-VALUE", "KEY VALUE", "clé"] {
            assert!(!is_valid_env_name(bad), "{bad} should be invalid");
        }
    }
}
