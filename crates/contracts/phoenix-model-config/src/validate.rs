//! Pure semantic validation. No IO, no environment reads, no clock access.
//!
//! Each public validator returns every issue it finds rather than failing fast,
//! so `phoenix config models doctor` can report a complete fix list in one pass.
//! `validate_all` adds the cross-file invariants (foreign keys, alias
//! collisions, operator caps) that cannot be checked from a single file.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde_json::Value;

use crate::rules_generated::{
    CAPABILITY_STATES, ENV_NAME_PATTERN, OPERATOR_PRICE_TOKENS, PRICING_RULE_TOKENS,
    PROVIDER_ID_PATTERN, SECRET_PREFIXES,
};
use crate::schema::{
    Budget, Cap, Capabilities, CostPerMillion, Defaults, ModelEntry, ModelsConfig, OperatorConfig,
    PriceTier, Profile, ProviderEntry, ProvidersConfig,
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

/// Minimal interpreter for the anchored character-class patterns published by
/// the invariant spec. It understands `[...]` classes (including ranges) with
/// `?`, `*` and `+` quantifiers, which covers both `env_name` and
/// `provider_id`. Keeping the interpreter here means the pattern itself lives
/// only in the generated rule data, never in this validator.
fn expand_class(body: &str) -> Option<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut allowed = String::new();
    let mut index = 0;
    while let Some(&current) = chars.get(index) {
        if let (Some(&'-'), Some(&end_char)) = (chars.get(index + 1), chars.get(index + 2)) {
            let start = u32::from(current);
            let end = u32::from(end_char);
            if start > end {
                return None;
            }
            for code in start..=end {
                allowed.push(char::from_u32(code)?);
            }
            index += 3;
        } else {
            if current == '-' && index != 0 && index + 1 != chars.len() {
                return None;
            }
            allowed.push(current);
            index += 1;
        }
    }
    Some(allowed)
}

#[derive(Debug, Clone)]
struct PatternToken {
    allowed: String,
    min: usize,
    max: Option<usize>,
}

fn parse_pattern(pattern: &str) -> Option<Vec<PatternToken>> {
    let body = pattern.strip_prefix('^')?.strip_suffix('$')?;
    let mut tokens = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        if !rest.starts_with('[') {
            return None;
        }
        let close = rest.find(']')?;
        let allowed = expand_class(&rest[1..close])?;
        rest = &rest[close + 1..];
        let (min, max) = match rest.chars().next() {
            Some('*') => {
                rest = &rest[1..];
                (0, None)
            }
            Some('+') => {
                rest = &rest[1..];
                (1, None)
            }
            Some('?') => {
                rest = &rest[1..];
                (0, Some(1))
            }
            _ => (1, Some(1)),
        };
        tokens.push(PatternToken { allowed, min, max });
    }
    Some(tokens)
}

fn pattern_matches(tokens: &[PatternToken], chars: &[char], at: usize) -> bool {
    let Some((token, rest)) = tokens.split_first() else {
        return at == chars.len();
    };
    let limit = token
        .max
        .map_or(chars.len(), |max| at.saturating_add(max))
        .min(chars.len());
    let mut available = 0;
    while at + available < limit {
        let Some(&ch) = chars.get(at + available) else {
            break;
        };
        if !token.allowed.contains(ch) {
            break;
        }
        available += 1;
    }
    for take in (token.min..=available).rev() {
        if pattern_matches(rest, chars, at + take) {
            return true;
        }
    }
    false
}

fn matches_pattern(pattern: &str, value: &str) -> bool {
    let Some(tokens) = parse_pattern(pattern) else {
        return false;
    };
    let chars: Vec<char> = value.chars().collect();
    pattern_matches(&tokens, &chars, 0)
}

/// Env var NAME gate. The spec explicitly allows a leading digit
/// (`env_first_digit_allowed = true`, e.g. `302AI_API_KEY`).
fn is_valid_env_name(value: &str) -> bool {
    matches_pattern(ENV_NAME_PATTERN, value)
}

/// Provider ids are short, lower-case identifiers from the generated pattern.
fn is_valid_provider_id(value: &str) -> bool {
    matches_pattern(PROVIDER_ID_PATTERN, value)
}

/// Aliases and provider aliases are short, whitespace-free identifiers. Slash
/// and dot are allowed so a canonical-looking id can also be aliased.
fn is_valid_alias_key(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '/')
}

/// Generated secret prefixes paired with the minimum credential length the
/// heuristic applies to opaque, separator-free prefixes. The comparison data
/// is derived once so the per-value check allocates nothing.
fn secret_prefix_rules() -> &'static [(&'static str, usize)] {
    static RULES: OnceLock<Vec<(&'static str, usize)>> = OnceLock::new();
    RULES.get_or_init(|| {
        SECRET_PREFIXES
            .iter()
            .map(|prefix| {
                // Opaque, separator-free vendor prefixes only count when the
                // token is long enough to actually be a credential; patterned
                // prefixes (sk-, ghp_, Bearer , ...) are decisive on their own.
                let min_len = if prefix.chars().all(|c| c.is_ascii_alphanumeric()) {
                    if prefix.chars().any(|c| c.is_ascii_lowercase()) {
                        35
                    } else {
                        20
                    }
                } else {
                    0
                };
                (*prefix, min_len)
            })
            .collect()
    })
}

/// ASCII case-insensitive `starts_with` that never allocates a lowercased copy.
fn starts_with_ignore_ascii_case(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn has_known_secret_prefix(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    secret_prefix_rules().iter().any(|&(prefix, min_len)| {
        if min_len == 0 {
            starts_with_ignore_ascii_case(trimmed, prefix)
        } else {
            trimmed.starts_with(prefix) && trimmed.len() >= min_len
        }
    })
}

/// Conservative secret heuristic. It is deliberately biased toward known
/// credential prefixes plus high-entropy opaque tokens; URLs, canonical ids,
/// and env var *names* are excluded so ordinary config values do not trip it.
fn looks_like_secret(value: &str) -> bool {
    let trimmed = value.trim();
    if has_known_secret_prefix(trimmed) {
        return true;
    }
    // Canonical catalog ids are structured path identifiers, not opaque
    // credentials. Known credential prefixes above still win, so this does
    // not exempt values such as `sk-.../suffix`.
    if trimmed.contains('/')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':' | '/'))
    {
        return false;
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

fn collect_keys(value: &Value, keys: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                keys.insert(key.to_ascii_lowercase());
                collect_keys(child, keys);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_keys(item, keys);
            }
        }
        _ => {}
    }
}

/// Field names produced by the typed schema itself. Some generated pricing
/// tokens (`cost_per_million`) are also legitimate schema fields; those must
/// never be reported as pattern rules on a well-typed config.
fn schema_field_keys() -> &'static BTreeSet<String> {
    static KEYS: OnceLock<BTreeSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let model = ModelEntry {
            canonical_id: String::new(),
            provider: String::new(),
            upstream_name: String::new(),
            display_name: String::new(),
            context_window: 0,
            max_output_tokens: 0,
            cost_per_million: CostPerMillion::default(),
            capabilities: Capabilities::default(),
            tags: Vec::new(),
            tiers: Vec::new(),
            enabled: true,
        };
        let samples: Vec<Value> = [
            serde_json::to_value(ModelsConfig::default()),
            serde_json::to_value(ProvidersConfig::default()),
            serde_json::to_value(OperatorConfig::default()),
            serde_json::to_value(model),
            serde_json::to_value(ProviderEntry {
                id: String::new(),
                base_url: String::new(),
                ..Default::default()
            }),
            serde_json::to_value(CostPerMillion::default()),
            serde_json::to_value(PriceTier {
                above_input_tokens: 0,
                input: 0.0,
                output: 0.0,
                cache_read: None,
                cache_write: None,
            }),
            serde_json::to_value(Capabilities::default()),
            serde_json::to_value(Defaults::default()),
            serde_json::to_value(Budget::default()),
            serde_json::to_value(Profile::default()),
            serde_json::to_value(Cap::default()),
        ]
        .into_iter()
        .filter_map(Result::ok)
        .collect();
        let mut keys = BTreeSet::new();
        for sample in &samples {
            collect_keys(sample, &mut keys);
        }
        keys
    })
}

/// Generated capability field names, used to check declared states against the
/// spec's `capability_state` list.
fn capability_field_keys() -> &'static BTreeSet<String> {
    static KEYS: OnceLock<BTreeSet<String>> = OnceLock::new();
    KEYS.get_or_init(|| {
        let mut keys = BTreeSet::new();
        if let Ok(value) = serde_json::to_value(Capabilities::default()) {
            collect_keys(&value, &mut keys);
        }
        keys
    })
}

/// Keys that would introduce pattern-based (substring/family) pricing.
/// Legitimate schema fields are exempt so real `cost_per_million` blocks do
/// not produce false positives.
fn is_pricing_rule_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    PRICING_RULE_TOKENS
        .iter()
        .any(|token| token.eq_ignore_ascii_case(&lower))
        && !schema_field_keys().contains(&lower)
}

/// Price fields that are forbidden specifically in operator config. Budget
/// fields such as `max_cost_usd` are policy caps, not prices, so this uses
/// exact matches only.
fn is_operator_price_key(key: &str) -> bool {
    OPERATOR_PRICE_TOKENS
        .iter()
        .any(|token| token.eq_ignore_ascii_case(key))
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
                        format!(
                            "pricing rule key '{key}' is not allowed; pricing is exact-id only"
                        ),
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
                if (path == "capabilities" || path.ends_with(".capabilities"))
                    && capability_field_keys().contains(&key.to_ascii_lowercase())
                {
                    if let Some(state) = child.as_str() {
                        if !CAPABILITY_STATES.contains(&state) {
                            issue(
                                issues,
                                "E_CAP_INVALID",
                                &child_path,
                                format!("capability '{key}' has invalid state '{state}'"),
                            );
                        }
                    }
                }
                scan_json(child, &child_path, operator, issues);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                scan_json(item, &format!("{path}[{index}]"), operator, issues);
            }
        }
        Value::String(text)
            if has_known_secret_prefix(text)
                || (!is_model_identity_path(path) && looks_like_secret(text)) =>
        {
            issue(
                issues,
                "E_ENV_VALUE",
                path,
                format!(
                    "value at '{path}' looks like a secret; config may hold env var NAMES only"
                ),
            );
        }
        _ => {}
    }
}

fn is_model_identity_path(path: &str) -> bool {
    path.starts_with("models[")
        && ["canonical_id", "upstream_name", "display_name"]
            .iter()
            .any(|field| path.ends_with(&format!(".{field}")))
}

fn check_schema_version(version: u32, path: &str, issues: &mut Vec<ConfigIssue>) {
    if version != EXPECTED_SCHEMA_VERSION {
        issue(
            issues,
            "E_SCHEMA_VERSION",
            path,
            format!("unsupported schema_version {version}; expected {EXPECTED_SCHEMA_VERSION}"),
        );
    }
}

/// Provider references in operator config may name a provider either by its
/// exact id or by one of the aliases that provider declares in providers.toml.
/// The JS bridge already resolves declared aliases; the Rust FK check must use
/// the same lookup so a valid alias does not produce `E_FK_PROVIDER_MISSING`.
/// Alias validity itself is checked separately by `validate_providers`, so this
/// set only widens resolution to values the authority actually declares.
fn provider_reference_keys(providers: &ProvidersConfig) -> BTreeSet<&str> {
    let mut refs = BTreeSet::new();
    for provider in &providers.providers {
        refs.insert(provider.id.as_str());
        for alias in &provider.aliases {
            refs.insert(alias.as_str());
        }
    }
    refs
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
#[must_use]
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
            for (field, value) in [
                ("input", Some(tier.input)),
                ("output", Some(tier.output)),
                ("cache_read", tier.cache_read),
                ("cache_write", tier.cache_write),
            ] {
                if let Some(value) = value {
                    if !value.is_finite() || value < 0.0 {
                        issue(
                            &mut issues,
                            "E_PRICE_INVALID",
                            format!("{tier_path}.{field}"),
                            format!("price '{field}' must be a finite, non-negative number"),
                        );
                    }
                }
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
#[must_use]
pub fn validate_providers(config: &ProvidersConfig) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    check_schema_version(config.schema_version, "schema_version", &mut issues);

    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    let mut seen_aliases: BTreeMap<&str, &str> = BTreeMap::new();
    for (index, provider) in config.providers.iter().enumerate() {
        let path = format!("providers[{index}]");
        match provider.id.trim() {
            "" => issue(
                &mut issues,
                "E_PROVIDER_ID_EMPTY",
                format!("{path}.id"),
                "provider id must not be empty",
            ),
            provider_id if !is_valid_provider_id(provider_id) => issue(
                &mut issues,
                "E_PROVIDER_ID_EMPTY",
                format!("{path}.id"),
                format!(
                    "provider id '{}' must match {PROVIDER_ID_PATTERN}",
                    provider.id
                ),
            ),
            _ => {}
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
        // A disabled provider may intentionally carry no endpoint yet (the
        // NEEDS_ENDPOINT records added for uncovered canonical prefixes).
        // Keep the invariant strict for every enabled provider.
        if base_url.is_empty() && provider.enabled {
            issue(
                &mut issues,
                "E_PROVIDER_URL_MISSING",
                format!("{path}.base_url"),
                "enabled provider must declare exactly one base URL",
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
                    format!("env var name '{env_name}' must match {ENV_NAME_PATTERN}"),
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
                        format!(
                            "provider alias '{alias}' is claimed by both '{previous}' and '{}'",
                            provider.id
                        ),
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
#[must_use]
pub fn validate_operator(config: &OperatorConfig) -> Vec<ConfigIssue> {
    let mut issues = Vec::new();
    check_schema_version(config.schema_version, "schema_version", &mut issues);

    if config.profile.trim().is_empty() || !config.profiles.contains_key(&config.profile) {
        issue(
            &mut issues,
            "E_PROFILE_UNDEFINED",
            "profile",
            format!(
                "active profile '{}' is not declared in profiles",
                config.profile
            ),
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
            if cap.max_output_tokens == Some(0) || cap.context_window == Some(0) {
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
    // Operator-side provider FKs accept a declared provider alias as well as
    // an exact id. Keep `provider_ids` exact for the model FK and alias
    // collision checks, which must not be widened by this change.
    let provider_refs = provider_reference_keys(providers);
    let canonical_ids: BTreeSet<&str> = models
        .models
        .iter()
        .map(|model| model.canonical_id.as_str())
        .collect();
    let alias_keys: BTreeSet<&str> = models.aliases.keys().map(String::as_str).collect();
    let models_by_id: BTreeMap<&str, &ModelEntry> = models
        .models
        .iter()
        .map(|model| (model.canonical_id.as_str(), model))
        .collect();
    // `alias_bridged_caps = true`: operator caps may address a canonical model
    // through any alias declared in models.toml.
    let alias_to_canonical: BTreeMap<&str, &str> = models
        .aliases
        .iter()
        .filter(|(_, target)| canonical_ids.contains(target.as_str()))
        .map(|(alias, target)| (alias.as_str(), target.as_str()))
        .collect();

    check_model_provider_links(models, &provider_ids, &mut issues);
    check_alias_collisions(
        models,
        providers,
        &provider_ids,
        &canonical_ids,
        &alias_keys,
        &mut issues,
    );
    check_operator_selections(
        operator,
        &provider_refs,
        &canonical_ids,
        &alias_keys,
        &models_by_id,
        &alias_to_canonical,
        &mut issues,
    );

    issues
}

/// I8: every model points at a declared provider. The spec's
/// `model_provider_canonical_prefix_policy = true` accepts a canonical id
/// prefix when it has no providers.toml record; genuinely malformed ids are
/// still reported.
fn check_model_provider_links(
    models: &ModelsConfig,
    provider_ids: &BTreeSet<&str>,
    issues: &mut Vec<ConfigIssue>,
) {
    for (index, model) in models.models.iter().enumerate() {
        if provider_ids.contains(model.provider.as_str()) {
            continue;
        }
        let (prefix, tail) = model
            .canonical_id
            .split_once('/')
            .unwrap_or((model.canonical_id.as_str(), ""));
        let canonical_prefix_ok =
            !tail.is_empty() && prefix == model.provider.trim() && is_valid_provider_id(prefix);
        if !canonical_prefix_ok {
            issue(
                issues,
                "E_FK_PROVIDER_MISSING",
                format!("models[{index}].provider"),
                format!("unknown provider '{}'", model.provider),
            );
        }
    }
}

/// I1/I8: aliases must not shadow canonical ids or provider ids.
fn check_alias_collisions(
    models: &ModelsConfig,
    providers: &ProvidersConfig,
    provider_ids: &BTreeSet<&str>,
    canonical_ids: &BTreeSet<&str>,
    alias_keys: &BTreeSet<&str>,
    issues: &mut Vec<ConfigIssue>,
) {
    for alias in models.aliases.keys() {
        if canonical_ids.contains(alias.as_str()) || provider_ids.contains(alias.as_str()) {
            issue(
                issues,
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
                    issues,
                    "E_ALIAS_COLLISION",
                    format!("providers.{}.aliases", provider.id),
                    format!("provider alias '{alias}' collides with a canonical id or model alias"),
                );
            }
        }
    }
}

/// I4/I8: operator selections must resolve, and caps must not exceed the
/// authoritative canonical limits.
fn check_operator_selections(
    operator: &OperatorConfig,
    provider_refs: &BTreeSet<&str>,
    canonical_ids: &BTreeSet<&str>,
    alias_keys: &BTreeSet<&str>,
    models_by_id: &BTreeMap<&str, &ModelEntry>,
    alias_to_canonical: &BTreeMap<&str, &str>,
    issues: &mut Vec<ConfigIssue>,
) {
    for (name, profile) in &operator.profiles {
        let path = format!("profiles.{name}");
        let local: BTreeSet<&str> = profile.models.keys().map(String::as_str).collect();

        check_reference(
            &profile.default_model,
            &local,
            canonical_ids,
            alias_keys,
            &format!("{path}.default_model"),
            "E_DEFAULT_UNRESOLVED",
            "default_model",
            issues,
        );
        let eval_model = profile
            .eval_model
            .as_deref()
            .unwrap_or(&profile.default_model);
        check_reference(
            eval_model,
            &local,
            canonical_ids,
            alias_keys,
            &format!("{path}.eval_model"),
            "E_EVAL_UNDEFINED",
            "eval_model",
            issues,
        );
        if let Some(judge_model) = profile.judge_model.as_deref() {
            check_reference(
                judge_model,
                &local,
                canonical_ids,
                alias_keys,
                &format!("{path}.judge_model"),
                "E_JUDGE_UNDEFINED",
                "judge_model",
                issues,
            );
        }

        for (cap_name, cap) in &profile.models {
            let cap_path = format!("{path}.models.{cap_name}");
            let cap_target = alias_to_canonical
                .get(cap.canonical_id.as_str())
                .copied()
                .unwrap_or(cap.canonical_id.as_str());
            match models_by_id.get(cap_target) {
                Some(model) => {
                    if let Some(limit) = cap.max_output_tokens {
                        if limit > model.max_output_tokens {
                            issue(
                                issues,
                                "E_CAP_OVER_CAP",
                                format!("{cap_path}.max_output_tokens_cap"),
                                format!(
                                    "cap {limit} exceeds canonical max_output_tokens {}",
                                    model.max_output_tokens
                                ),
                            );
                        }
                    }
                    if let Some(limit) = cap.context_window {
                        if limit > model.context_window {
                            issue(
                                issues,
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
                    issues,
                    "E_FK_MODEL_MISSING",
                    format!("{cap_path}.canonical_id"),
                    format!("unknown canonical id '{}'", cap.canonical_id),
                ),
            }
            if let Some(provider) = cap.provider.as_deref() {
                if !provider_refs.contains(provider) {
                    issue(
                        issues,
                        "E_FK_PROVIDER_MISSING",
                        format!("{cap_path}.provider"),
                        format!("unknown provider '{provider}'"),
                    );
                }
            }
        }
    }

    if !provider_refs.contains(operator.defaults.default_provider.as_str())
        && !operator.defaults.default_provider.trim().is_empty()
    {
        issue(
            issues,
            "E_FK_PROVIDER_MISSING",
            "defaults.default_provider",
            format!("unknown provider '{}'", operator.defaults.default_provider),
        );
    }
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
                "context_window": 128_000,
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
                "timeout_ms": 120_000,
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
        if let Value::Object(patch) = patch {
            merged.extend(patch);
        }
        serde_json::from_value(Value::Object(merged)).unwrap()
    }

    #[test]
    fn valid_configuration_has_no_issues() {
        let issues = validate_all(&minimal_models(), &minimal_providers(), &minimal_operator());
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
        models
            .aliases
            .insert("bad alias".into(), "openai/gpt-4o-mini".into());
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
        models
            .aliases
            .insert("openrouter".into(), "openai/gpt-4o-mini".into());
        let issues = validate_all(&models, &minimal_providers(), &minimal_operator());
        assert!(codes(&issues).contains(&"E_ALIAS_COLLISION"));
    }

    #[test]
    fn rejects_bad_env_names_and_accepts_good_ones() {
        assert!(is_valid_env_name("OPENROUTER_API_KEY"));
        assert!(is_valid_env_name("A1"));
        assert!(is_valid_env_name("302AI_API_KEY")); // env_first_digit_allowed
        assert!(!is_valid_env_name("ollama"));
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
        assert!(looks_like_secret(
            "ghp_abcdefghijklmnopqrstuvwxyz0123456789"
        ));
        assert!(!looks_like_secret("OPENROUTER_API_KEY"));
        assert!(!looks_like_secret("https://openrouter.ai/api/v1"));
        assert!(!looks_like_secret("openai/gpt-4o-mini"));
        assert!(!looks_like_secret(
            "provider-name/LongModelVersion2026-Build42"
        ));

        let mut providers = minimal_providers();
        providers.providers[0].display_name = "sk-abcdef1234567890ABCDEF".into();
        assert!(codes(&validate_providers(&providers)).contains(&"E_ENV_VALUE"));

        let mut models = minimal_models();
        models.models[0].display_name = "Devstral-2-123B-Instruct-2512-int4-AutoRound".into();
        assert!(
            !codes(&validate_models(&models)).contains(&"E_ENV_VALUE"),
            "long model names are identifiers, not credential-bearing config fields"
        );
        models.models[0].display_name = "sk-project-credential-value".into();
        assert!(codes(&validate_models(&models)).contains(&"E_ENV_VALUE"));
    }

    /// The generated prefix list mixes cases (`Bearer `, `AIza`, `AKIA`).
    /// Patterned prefixes match case-insensitively; opaque alphanumeric ones
    /// stay case-sensitive and length-gated.
    #[test]
    fn secret_prefix_matching_keeps_its_case_and_length_rules() {
        assert!(has_known_secret_prefix("Bearer token"));
        assert!(has_known_secret_prefix("bearer token"));
        assert!(has_known_secret_prefix("sk-proj-value"));
        assert!(has_known_secret_prefix("SK-proj-value"));

        assert!(has_known_secret_prefix("AKIAIOSFODNN7EXAMPLE"));
        assert!(!has_known_secret_prefix("akiaIOSFODNN7EXAMPLE"));
        assert!(!has_known_secret_prefix("AKIA"));

        assert!(has_known_secret_prefix(
            "AIzaSyExampleKeyMaterial0123456789abcdef"
        ));
        assert!(!has_known_secret_prefix("AIza"));
        assert!(!has_known_secret_prefix(""));
    }

    #[test]
    fn allows_zero_as_unknown_canonical_model_limits() {
        let mut models = minimal_models();
        models.models[0].context_window = 0;
        models.models[0].max_output_tokens = 0;
        assert!(
            !codes(&validate_models(&models)).contains(&"E_LIMIT_INVALID"),
            "zero is the schema's representation for an unavailable canonical limit"
        );
    }

    #[test]
    fn checks_capability_states_only_inside_capability_mappings() {
        let mut models = minimal_models();
        models
            .aliases
            .insert("reasoning".into(), "openai/gpt-4o-mini".into());
        models
            .aliases
            .insert("vision".into(), "openai/gpt-4o-mini".into());
        assert!(
            !codes(&validate_models(&models)).contains(&"E_CAP_INVALID"),
            "ordinary aliases named after capability fields are not capabilities"
        );
    }

    #[test]
    fn rejects_substring_pricing_rules_and_operator_prices() {
        let mut models = minimal_models();
        models
            .aliases
            .insert("contains".into(), "openai/gpt-4o-mini".into());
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
                "context_window_cap": 200_000
            }))
            .unwrap(),
        );
        let found = codes(&validate_all(
            &minimal_models(),
            &minimal_providers(),
            &operator,
        ));
        assert_eq!(
            found
                .iter()
                .filter(|&&code| code == "E_CAP_OVER_CAP")
                .count(),
            2
        );
    }

    #[test]
    fn rejects_unknown_active_profile() {
        let operator = with_json(&minimal_operator(), json!({ "profile": "absent" }));
        assert!(codes(&validate_operator(&operator)).contains(&"E_PROFILE_UNDEFINED"));
    }

    /// The typed authority env fields must survive validation without being
    /// misread as substring-pricing rules or secret values.
    #[test]
    fn authority_extra_env_and_shared_env_validate_without_false_positives() {
        let mut providers = minimal_providers();
        providers.providers[0].extra_env = vec!["CLOUDFLARE_ACCOUNT_ID".into()];
        providers.shared_env.insert(
            "CLOUDFLARE_API_KEY".into(),
            vec!["cloudflare-ai-gateway".into(), "openrouter".into()],
        );

        let issues = validate_providers(&providers);
        assert!(
            issues.is_empty(),
            "typed authority env fields must not create issues: {issues:?}"
        );
        assert!(!is_pricing_rule_key("extra_env"));
        assert!(!is_pricing_rule_key("shared_env"));
    }

    #[test]
    fn env_name_regex_helper_matches_generated_pattern() {
        // Exercised directly because config holds names, never values. The
        // leading digit is explicitly allowed by the spec.
        for good in ["A", "Z9", "302AI_API_KEY", "OPENAI_API_KEY", "KEY_1_2"] {
            assert!(is_valid_env_name(good), "{good} should be valid");
        }
        for bad in ["", "a", "_KEY", "KEY-VALUE", "KEY VALUE", "clé"] {
            assert!(!is_valid_env_name(bad), "{bad} should be invalid");
        }
    }

    #[test]
    fn accepts_302ai_api_key_in_provider_config() {
        assert!(is_valid_env_name("302AI_API_KEY"));
        assert!(!looks_like_secret("302AI_API_KEY"));

        let mut providers = minimal_providers();
        providers.providers[0].id = "302ai".into();
        providers.providers[0].api_key_env = Some("302AI_API_KEY".into());
        let found = codes(&validate_providers(&providers));
        assert!(
            !found.contains(&"E_ENV_KEY_SHAPE"),
            "302AI_API_KEY must be a legal env NAME: {found:?}"
        );
    }

    #[test]
    fn accepts_canonical_prefix_provider_but_still_rejects_malformed_ids() {
        let mut models = minimal_models();
        // No providers.toml record for `openai`; the canonical id prefix
        // supplies the provider identity (model_provider_canonical_prefix_policy).
        models.models[0].provider = "openai".into();
        let issues = validate_all(&models, &minimal_providers(), &minimal_operator());
        assert!(
            !codes(&issues).contains(&"E_FK_PROVIDER_MISSING"),
            "canonical prefix must be accepted: {issues:?}"
        );

        // A provider string that is not the canonical prefix is still a bad FK.
        models.models[0].provider = "nowhere".into();
        assert!(codes(&validate_all(
            &models,
            &minimal_providers(),
            &minimal_operator()
        ))
        .contains(&"E_FK_PROVIDER_MISSING"));

        // A prefix-shaped value without a canonical `/<model>` tail is malformed.
        models.models[0].provider = "openai".into();
        models.models[0].canonical_id = "openai".into();
        models.aliases.clear();
        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().default_model = "openai".into();
        assert!(
            codes(&validate_all(&models, &minimal_providers(), &operator))
                .contains(&"E_FK_PROVIDER_MISSING")
        );
    }

    #[test]
    fn generated_pricing_tokens_exempt_typed_schema_fields() {
        assert!(!is_pricing_rule_key("cost_per_million"));
        assert!(!is_pricing_rule_key("input"));
        for token in ["families", "contains", "prefix", "fallback", "free_markers"] {
            assert!(is_pricing_rule_key(token), "{token} must be forbidden");
        }
        assert!(is_operator_price_key("cost_per_million"));
        assert!(!is_operator_price_key("max_cost_usd"));

        let models = minimal_models();
        assert!(!codes(&validate_models(&models)).contains(&"E_SUBSTRING_PRICING"));
    }

    /// Regression: tier rates must use the same finite/non-negative rule as
    /// base rates. NaN and infinity slip through plain `< 0.0` comparisons,
    /// and the optional cache rates were not checked at all.
    #[test]
    fn rejects_non_finite_and_negative_tier_prices() {
        let mut models = minimal_models();
        let mut tier: PriceTier = serde_json::from_value(json!({
            "above_input_tokens": 200_000,
            "input": 0.30,
            "output": 1.20,
        }))
        .expect("tier parses");
        tier.input = f64::NAN;
        tier.output = f64::INFINITY;
        tier.cache_read = Some(-0.1);
        tier.cache_write = Some(f64::NEG_INFINITY);
        models.models[0].cost_per_million.tiers.push(tier);

        let issues = validate_models(&models);
        let paths: Vec<&str> = issues
            .iter()
            .filter(|issue| issue.code == "E_PRICE_INVALID")
            .map(|issue| issue.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "models[0].cost_per_million.tiers[0].input",
                "models[0].cost_per_million.tiers[0].output",
                "models[0].cost_per_million.tiers[0].cache_read",
                "models[0].cost_per_million.tiers[0].cache_write",
            ],
            "all four tier rates must be checked: {issues:?}"
        );

        // A tier that omits both optional cache rates stays valid.
        let mut models = minimal_models();
        models.models[0].cost_per_million.tiers.push(
            serde_json::from_value(json!({
                "above_input_tokens": 200_000,
                "input": 0.30,
                "output": 1.20,
            }))
            .expect("tier parses"),
        );
        assert!(
            validate_models(&models).is_empty(),
            "a finite tier without cache overrides must be accepted"
        );
    }

    #[test]
    fn alias_backed_operator_caps_resolve() {
        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "alias-cap".into(),
            serde_json::from_value(json!({
                "canonical_id": "chat",
                "max_output_tokens_cap": 16384
            }))
            .unwrap(),
        );
        let issues = validate_all(&minimal_models(), &minimal_providers(), &operator);
        assert!(
            !codes(&issues).contains(&"E_FK_MODEL_MISSING"),
            "alias-backed cap must resolve: {issues:?}"
        );
    }

    /// Audit 01 regression: an operator cap may address a provider through a
    /// declared provider alias (the JS bridge already accepts these). The Rust
    /// FK check must consult provider aliases, not only exact provider ids, or
    /// it emits `E_FK_PROVIDER_MISSING` for a valid config such as the tracked
    /// `provider = "ollama"` cap (alias of provider `ollama-cloud`).
    #[test]
    fn accepts_provider_alias_in_operator_cap() {
        let mut providers = minimal_providers();
        // `openrouter` declares `ollama` as an alias, mirroring the tracked
        // `ollama-cloud` / `ollama` relationship in config/providers.toml.
        providers.providers[0].aliases.push("ollama".into());

        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "local".into(),
            serde_json::from_value(json!({
                "canonical_id": "openai/gpt-4o-mini",
                "provider": "ollama"
            }))
            .unwrap(),
        );

        let issues = validate_all(&minimal_models(), &providers, &operator);
        assert!(
            !codes(&issues).contains(&"E_FK_PROVIDER_MISSING"),
            "declared provider alias must resolve in operator caps: {issues:?}"
        );
    }

    /// Guard: alias-awareness must only widen resolution to aliases actually
    /// declared by a provider, never to arbitrary provider strings.
    #[test]
    fn rejects_undeclared_provider_in_operator_cap() {
        let mut operator = minimal_operator();
        operator.profiles.get_mut("default").unwrap().models.insert(
            "local".into(),
            serde_json::from_value(json!({
                "canonical_id": "openai/gpt-4o-mini",
                "provider": "nowhere"
            }))
            .unwrap(),
        );
        let issues = validate_all(&minimal_models(), &minimal_providers(), &operator);
        assert!(codes(&issues).contains(&"E_FK_PROVIDER_MISSING"));
    }

    /// A declared provider alias also resolves for the operator's
    /// `default_provider`, which uses the same operator-side provider FK path.
    #[test]
    fn accepts_provider_alias_as_default_provider() {
        let mut providers = minimal_providers();
        providers.providers[0].aliases.push("ollama".into());
        let mut operator = minimal_operator();
        operator.defaults.default_provider = "ollama".into();
        let issues = validate_all(&minimal_models(), &providers, &operator);
        assert!(
            !codes(&issues).contains(&"E_FK_PROVIDER_MISSING"),
            "declared provider alias must resolve as default_provider: {issues:?}"
        );
    }

    /// The registry is generated from the invariant spec; every code it marks
    /// for the Rust engine must be emitted by at least one existing check.
    #[test]
    fn every_rust_engine_registry_code_is_emitted() {
        let mut models = minimal_models();
        let healthy = models.models[0].clone();
        models.models[0].canonical_id = String::new();
        models.models[0].provider = "nowhere".into();
        models.models[0].upstream_name = String::new();
        models.models[0].context_window = 0;
        models.models[0].cost_per_million.input = -1.0;
        models.models.push(models.models[0].clone()); // E_MODEL_DUP_ID
        models.models.push(healthy); // a real model for the over-cap check
        models
            .aliases
            .insert("bad alias".into(), "missing/id".into());
        models
            .aliases
            .insert("contains".into(), "missing/id".into());
        models
            .aliases
            .insert("openai/gpt-4o-mini".into(), "missing/id".into());

        let mut providers = minimal_providers();
        providers.schema_version = 2;
        providers.providers[0].id = String::new();
        providers.providers[0].base_url = String::new();
        providers.providers[0].api_key_env = Some("lowercase".into());
        providers.providers[0].display_name = "sk-abcdef1234567890ABCDEF".into();
        providers.providers.push(ProviderEntry {
            id: String::new(),
            base_url: "https://x/v1/chat/completions".into(),
            ..Default::default()
        });

        let mut operator = minimal_operator();
        operator.schema_version = 2;
        operator.profile = "absent".into();
        operator.defaults.default_provider = "nope".into();
        operator.defaults.retry_base_delay_ms = Some(100);
        operator.defaults.retry_max_delay_ms = Some(10);
        let profile = operator.profiles.get_mut("default").unwrap();
        profile.default_model = "missing-default".into();
        profile.eval_model = Some("missing-eval".into());
        profile.judge_model = Some("missing-judge".into());
        profile.models.insert(
            "bad-cap".into(),
            serde_json::from_value(json!({
                "canonical_id": "missing/id",
                "context_window_cap": 0
            }))
            .unwrap(),
        );
        profile.models.insert(
            "over-cap".into(),
            serde_json::from_value(json!({
                "canonical_id": "openai/gpt-4o-mini",
                "max_output_tokens_cap": 999_999
            }))
            .unwrap(),
        );
        profile.models.insert(
            "price".into(),
            serde_json::from_value(json!({ "canonical_id": "" })).unwrap(),
        );

        let emitted = codes(&validate_all(&models, &providers, &operator));
        for rule in crate::rules_generated::CODES {
            if rule.engines.iter().any(|engine| engine == &"rust") {
                assert!(
                    emitted.contains(&rule.code),
                    "registry code {} is not emitted by any check; emitted: {emitted:?}",
                    rule.code
                );
            }
        }
        // Round-trip category: both URL codes stay distinct and Rust-specific
        // where the spec says so.
        assert!(emitted.contains(&"E_PROVIDER_MULTI_URL"));
        assert!(emitted.contains(&"E_PROVIDER_URL_SUFFIX"));
    }
}
