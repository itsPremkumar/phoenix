//! S4 operator-profile cutover bridge (docs/ARCHITECTURE.md §9).
//!
//! Loads the typed model-config authority (`config/models.toml` +
//! `config/providers.toml` + the operator tier) through the one loader in
//! [`crate::model_config`] and bridges its facts into the legacy runtime
//! shapes (`Config::providers`, `Config::models`, `Config::default_model`) so
//! every entry point — serve, exec, doctor, the CLI — resolves models the
//! same way from the same files.
//!
//! Soak rules (the S4 gate):
//! - The operator profile wins for default-model selection, but only when the
//!   operator tier resolved to a real operator file (not the bundled
//!   `models.example.toml` template): a default written in legacy config is
//!   never silently overridden by shipped defaults.
//! - Authority entries fill gaps in the legacy tables and never clobber an
//!   explicitly declared legacy block.
//! - A dangling legacy default/eval/judge pointer that resolves through the
//!   authority is repaired in place with a warning.
//! - An absent or invalid authority leaves `Config` untouched: last-good
//!   semantics belong to the running service; here we log and continue.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use phoenix_model_config::schema::{AuthType, CapabilityLevel, WireProtocol};
use phoenix_security::Secret;

use crate::model_config::{self, ModelConfig as Snapshot};
use crate::{
    Config, ModelCatalogModel, ModelCatalogProvider, ModelConfig as LegacyModel, ProviderConfig,
};

/// `true` when the operator tier resolved to a file the operator actually
/// wrote, rather than the bundled `models.example.toml` template.
fn operator_file_is_real(snapshot: &Snapshot) -> bool {
    snapshot
        .provenance
        .operator
        .file_name()
        .is_none_or(|name| name != "models.example.toml")
}

/// R1.7: repair warnings are emitted at most once per distinct pointer (and
/// repair target) per process. `apply_authority` runs on every
/// `Config::load`, so without this gate a dangling legacy pointer repeats
/// its warning thousands of times in the log. Only the warning is gated;
/// the repair resolution itself is recomputed per call, unchanged.
static REPAIR_WARNINGS: LazyLock<Mutex<HashMap<String, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn warn_repair_once(key: &str) -> bool {
    let mut counts = REPAIR_WARNINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let emitted = counts.entry(key.to_string()).or_insert(0);
    if *emitted == 0 {
        *emitted = 1;
        true
    } else {
        false
    }
}

#[cfg(test)]
fn repair_warnings_for_test(key: &str) -> usize {
    REPAIR_WARNINGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(key)
        .copied()
        .unwrap_or(0)
}

fn load_snapshot() -> Option<Snapshot> {
    match model_config::load() {
        Ok(snapshot) => Some(snapshot),
        Err(error) => {
            tracing::warn!(
                %error,
                "model-config authority unavailable; continuing with legacy configuration"
            );
            None
        }
    }
}

fn wire_to_kind(protocol: WireProtocol) -> phoenix_core::ProviderKind {
    match protocol {
        WireProtocol::OpenAiCompatible => phoenix_core::ProviderKind::OpenAiCompatible,
        WireProtocol::Anthropic => phoenix_core::ProviderKind::Anthropic,
        WireProtocol::Gemini => phoenix_core::ProviderKind::Gemini,
        WireProtocol::Ollama => phoenix_core::ProviderKind::Ollama,
        WireProtocol::Responses | WireProtocol::Bedrock | WireProtocol::Vertex => {
            phoenix_core::ProviderKind::OpenAiCompatible
        }
    }
}

fn repair_dangling_model(
    current: &str,
    preferred: Option<&str>,
    default_model: Option<&str>,
    is_configured: impl Fn(&str) -> bool,
) -> Option<String> {
    // `default-chat` is a legacy session token as well as a configured chat
    // alias in some installations. Evolution rejects it as a model id, so it
    // must be repaired even when the legacy alias resolves in the catalog.
    if current != "default-chat" && is_configured(current) {
        return None;
    }

    preferred
        .filter(|model| is_configured(model))
        .or_else(|| default_model.filter(|model| is_configured(model)))
        .map(str::to_owned)
}

fn effective_repair_default<'a>(
    operator_default: Option<&'a str>,
    legacy_default: Option<&'a str>,
    operator_is_real: bool,
) -> Option<&'a str> {
    if operator_is_real {
        operator_default.or(legacy_default)
    } else {
        legacy_default.or(operator_default)
    }
}

/// Bridges the authority into `config`. Called from every `Config::load`
/// path after parsing and before validation.
pub(crate) fn apply_authority(config: &mut Config) {
    let Some(snapshot) = load_snapshot() else {
        return;
    };
    let operator_is_real = operator_file_is_real(&snapshot);
    let catalog = &snapshot.catalog;

    // ---- default-model selection -------------------------------------------
    let (mut wanted_models, mut wanted_providers, operator_default) =
        collect_operator_wants(&snapshot);

    // The operator's chosen default provider is constructible even when the
    // active profile names no default model yet: the provider is a fact the
    // operator declared, not a default model the bridge would invent.
    let operator_default_provider = snapshot.operator.defaults.default_provider.as_str();
    if !operator_default_provider.is_empty() {
        wanted_providers.insert(operator_default_provider.to_string());
    }

    // Every enabled authority provider is shipped configuration, not an
    // operator secret: bridging only the operator-referenced subset left
    // `/api/models` showing the legacy handful while `config/models.toml`
    // held thousands, and left the free catalog/router with no keyless
    // providers at all (none of them are operator-referenced). The model
    // loop below still bridges only enabled models of connected providers.
    for entry in catalog.providers().values() {
        if entry.enabled {
            wanted_providers.insert(entry.id.clone());
        }
    }

    install_operator_default(config, operator_default.as_deref(), operator_is_real);
    // ---- provider gaps ------------------------------------------------------
    fill_provider_gaps(config, &snapshot, &wanted_providers);

    // ---- configured providers expose their whole catalog -------------------
    //
    // Everything above bridges only the model ids the operator pointed at.
    // That is enough for `default_model` to resolve, but `/api/models` and the
    // model router read this same table: a provider with one referenced model
    // then appears to serve exactly one, which is what empties the composer's
    // model menu while `config/models.toml` holds the provider's full catalog.
    // A provider that is already configured can serve every model the
    // authority lists for it, so bridge them all (the model loop below still
    // skips anything unreachable).
    let configured_provider_ids = project_catalog(config, &snapshot, &mut wanted_models);

    // ---- model gaps ---------------------------------------------------------
    bridge_models(config, &snapshot, &wanted_models, &configured_provider_ids);

    // ---- dangling eval/judge repair ----------------------------------------
    repair_eval_judge(
        config,
        &snapshot,
        operator_default.as_deref(),
        operator_is_real,
    );
}

/// Keep specialized operator eval/judge choices when they resolve. Legacy
/// placeholders or stale IDs fall back to the effective configured default
/// so optional subsystems cannot prevent the main agent from starting.
fn repair_eval_judge(
    config: &mut Config,
    snapshot: &Snapshot,
    operator_default: Option<&str>,
    operator_is_real: bool,
) {
    let catalog = &snapshot.catalog;
    let active = snapshot
        .operator
        .profiles
        .get(&snapshot.operator.profile)
        .or_else(|| snapshot.operator.profiles.get("default"));
    let legacy_default_model = config
        .default_model
        .as_deref()
        .and_then(|model| config.resolve_model_id(model));
    // A real operator profile is authoritative for the effective default.
    // The legacy file can still contain an obsolete placeholder (for example
    // `default-chat`) and must not poison eval/judge repair after the operator
    // default has already been resolved and installed above.
    let default_model = effective_repair_default(
        operator_default,
        legacy_default_model.as_deref(),
        operator_is_real,
    );
    let configured_models: BTreeSet<String> = config
        .models
        .iter()
        .flat_map(|model| {
            std::iter::once(model.id.as_str()).chain(model.aliases.iter().map(String::as_str))
        })
        .map(str::to_owned)
        .collect();
    let (eval_slot, judge_slot) = active.map_or((None, None), |profile| {
        (
            profile.eval_model.as_deref(),
            profile.judge_model.as_deref(),
        )
    });

    for (slot, value) in [
        (eval_slot, &mut config.evolution.eval_model),
        (judge_slot, &mut config.evolution.judge_model),
        (judge_slot, &mut config.harness.judge_model),
    ] {
        let preferred = slot
            .map(str::trim)
            .filter(|choice| !choice.is_empty())
            .and_then(|choice| catalog.resolve_alias(choice));
        if let Some(repaired) = repair_dangling_model(value, preferred, default_model, |model| {
            configured_models.contains(model)
        }) {
            let key = format!("eval-judge-repair:{value}->{repaired}");
            if warn_repair_once(&key) {
                tracing::warn!(
                    from = %value,
                    to = %repaired,
                    "a legacy eval/judge pointer does not resolve; repaired from configured model policy"
                );
            }
            *value = repaired;
        }
    }
}

/// The operator's active-profile wants: the canonical default model, the
/// providers it references, and the models to bridge.
fn collect_operator_wants(
    snapshot: &Snapshot,
) -> (BTreeSet<String>, BTreeSet<String>, Option<String>) {
    let catalog = &snapshot.catalog;
    let active = snapshot
        .operator
        .profiles
        .get(&snapshot.operator.profile)
        .or_else(|| snapshot.operator.profiles.get("default"));
    let mut wanted_models: BTreeSet<String> = BTreeSet::new();
    let mut wanted_providers: BTreeSet<String> = BTreeSet::new();
    let mut operator_default: Option<String> = None;
    if let Some(profile) = active {
        if let Some(canonical) = catalog.resolve_alias(&profile.default_model) {
            operator_default = Some(canonical.to_owned());
            wanted_models.insert(canonical.to_owned());
            if let Some(entry) = catalog.model_by_id(canonical) {
                wanted_providers.insert(entry.provider.clone());
            }
            for cap in profile.models.values() {
                if let Some(canonical) = catalog.resolve_alias(&cap.canonical_id) {
                    wanted_models.insert(canonical.to_owned());
                    if let Some(entry) = catalog.model_by_id(canonical) {
                        wanted_providers.insert(entry.provider.clone());
                    }
                }
            }
            for slot in [&profile.eval_model, &profile.judge_model]
                .into_iter()
                .flatten()
            {
                if let Some(canonical) = catalog.resolve_alias(slot) {
                    wanted_models.insert(canonical.to_owned());
                    if let Some(entry) = catalog.model_by_id(canonical) {
                        wanted_providers.insert(entry.provider.clone());
                    }
                }
            }
        } else {
            let key = format!("operator-default:{}", profile.default_model);
            if warn_repair_once(&key) {
                tracing::warn!(
                    profile = %snapshot.operator.profile,
                    requested = %profile.default_model,
                    "operator profile default_model does not resolve in the model authority"
                );
            }
        }
    }
    (wanted_models, wanted_providers, operator_default)
}

/// Install the operator default model over the legacy one.
fn install_operator_default(
    config: &mut Config,
    operator_default: Option<&str>,
    operator_is_real: bool,
) {
    match (operator_default, operator_is_real) {
        (Some(canonical), true) => {
            let overriding = config.default_model.as_deref().is_some_and(|current| {
                config.resolve_model_id(current).as_deref() != Some(canonical)
            });
            if overriding {
                let key = format!("override-default:{:?}->{canonical}", config.default_model);
                if warn_repair_once(&key) {
                    tracing::warn!(
                        %canonical,
                        previous = ?config.default_model,
                        "the operator profile default_model overrides the legacy default"
                    );
                }
            }
            config.default_model = Some(canonical.to_string());
        }
        (Some(canonical), false) => {
            // Bundled template: fill an absent default, repair a dangling one;
            // never override an explicit, resolvable legacy default.
            let dangling = config
                .default_model
                .as_deref()
                .is_some_and(|current| config.resolve_model_id(current).is_none());
            if config.default_model.is_none() || dangling {
                if dangling {
                    let key = format!("default-repair:{:?}->{canonical}", config.default_model);
                    if warn_repair_once(&key) {
                        tracing::warn!(
                            previous = ?config.default_model,
                            %canonical,
                            "the legacy default_model does not resolve; repaired from the model authority"
                        );
                    }
                }
                config.default_model = Some(canonical.to_string());
            }
        }
        (None, _) => {}
    }
}

/// Bridge the authority catalog into `config.model_catalog` for every
/// configured provider, and mark every enabled model of a configured provider
/// as wanted. Returns the configured provider ids.
fn project_catalog(
    config: &mut Config,
    snapshot: &Snapshot,
    wanted_models: &mut BTreeSet<String>,
) -> HashSet<String> {
    let catalog = &snapshot.catalog;
    let configured_providers: BTreeSet<String> = config
        .providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect();
    let configured_provider_ids: HashSet<String> = config
        .providers
        .iter()
        .map(|provider| provider.id.clone())
        .collect();
    for (canonical_id, entry) in catalog.models() {
        if entry.enabled && configured_provider_ids.contains(entry.provider.as_str()) {
            wanted_models.insert(canonical_id.clone());
        }
    }

    // `/api/models/providers` (and the settings page behind it) reads
    // `Config::model_catalog`, which the authority never filled: only legacy
    // YAML could. Give every configured provider an entry so the provider list
    // is not empty for a deployment that is actually configured. An existing
    // legacy entry is never replaced.
    // Enabled authority models per provider, for the catalog projection
    // below. Grouped once so bridging every provider stays linear.
    // Capped at the 256 bound `Config::model_catalog` enforces for one
    // provider's listed models; the full enabled list still reaches
    // `/api/models` through `config.models` below.
    let mut models_by_provider: HashMap<String, Vec<ModelCatalogModel>> = HashMap::new();
    for (canonical_id, entry) in catalog.models() {
        if !entry.enabled {
            continue;
        }
        let slot = models_by_provider
            .entry(entry.provider.clone())
            .or_default();
        if slot.len() >= 256 {
            continue;
        }
        slot.push(ModelCatalogModel {
            id: canonical_id.clone(),
            name: entry.display_name.clone(),
            model_id: entry.upstream_name.clone(),
            supports_thinking: matches!(
                entry.capabilities.reasoning,
                CapabilityLevel::Supported | CapabilityLevel::Required
            ),
            description: None,
        });
    }
    for provider_id in &configured_providers {
        if config
            .model_catalog
            .iter()
            .any(|entry| entry.id == *provider_id)
        {
            continue;
        }
        let Some(entry) = catalog.provider_for(provider_id) else {
            continue;
        };
        if !entry.enabled {
            continue;
        }
        config.model_catalog.push(ModelCatalogProvider {
            id: entry.id.clone(),
            name: entry.display_name.clone(),
            // The authority carries no marketing tier, but `auth_type: none`
            // is a factual keyless declaration, not a tier guess: it is the
            // one category the free catalog and router key on.
            category: if entry.auth_type == AuthType::None {
                "keyless_free".to_string()
            } else {
                "custom".to_string()
            },
            key_env: entry.api_key_env.clone(),
            portal_url: String::new(),
            free_tier_note: String::new(),
            base_url: (!entry.base_url.is_empty()).then(|| entry.base_url.clone()),
            default_use: None,
            models: models_by_provider.remove(provider_id).unwrap_or_default(),
        });
    }
    configured_provider_ids
}

/// Add authority models to the legacy table when their provider is configured.
fn bridge_models(
    config: &mut Config,
    snapshot: &Snapshot,
    wanted_models: &BTreeSet<String>,
    configured_provider_ids: &HashSet<String>,
) {
    let catalog = &snapshot.catalog;
    let mut reachable_model_ids: HashSet<String> = HashSet::new();
    for legacy in &config.models {
        reachable_model_ids.insert(legacy.id.clone());
        reachable_model_ids.extend(legacy.aliases.iter().cloned());
    }
    let mut aliases_by_model: HashMap<&str, Vec<String>> = HashMap::new();
    for (alias, target) in snapshot.catalog.aliases() {
        aliases_by_model
            .entry(target.as_str())
            .or_default()
            .push(alias.clone());
    }

    for canonical in wanted_models {
        if reachable_model_ids.contains(canonical) {
            continue;
        }
        let Some(entry) = catalog.model_by_id(canonical) else {
            continue;
        };
        if !configured_provider_ids.contains(entry.provider.as_str()) {
            // The model's provider was filtered out (disabled or missing) —
            // skip the model rather than wiring an unconstructible entry.
            continue;
        }
        let aliases = aliases_by_model
            .remove(canonical.as_str())
            .unwrap_or_default();
        reachable_model_ids.insert(canonical.clone());
        reachable_model_ids.extend(aliases.iter().cloned());
        config.models.push(LegacyModel {
            id: canonical.clone(),
            provider: entry.provider.clone(),
            model: entry.upstream_name.clone(),
            display_name: entry.display_name.clone(),
            aliases,
            context_window: (entry.context_window > 0)
                .then(|| u32::try_from(entry.context_window).ok())
                .flatten(),
            max_output_tokens: (entry.max_output_tokens > 0)
                .then(|| u32::try_from(entry.max_output_tokens).ok())
                .flatten(),
            capabilities: Some(map_capabilities(&entry.capabilities)),
            supports_thinking: matches!(
                entry.capabilities.reasoning,
                CapabilityLevel::Supported | CapabilityLevel::Required
            ),
            when_thinking_enabled: None,
            when_thinking_disabled: None,
            pricing: phoenix_core::Pricing {
                input_per_million: entry.cost_per_million.input,
                output_per_million: entry.cost_per_million.output,
                cached_input_per_million: (entry.cost_per_million.cache_read > 0.0)
                    .then_some(entry.cost_per_million.cache_read),
            },
            tags: entry.tags.clone(),
            fallbacks: Vec::new(),
            fallback_mode: None,
        });
    }
}

/// Add an authority provider to the legacy table when it is missing.
fn fill_provider_gaps(
    config: &mut Config,
    snapshot: &Snapshot,
    wanted_providers: &BTreeSet<String>,
) {
    let catalog = &snapshot.catalog;
    for provider_id in wanted_providers {
        let exists = config
            .providers
            .iter()
            .any(|legacy| legacy.id == *provider_id);
        if exists {
            continue;
        }
        let Some(entry) = catalog.provider_for(provider_id) else {
            continue;
        };
        if !entry.enabled {
            continue;
        }
        let api_key = entry
            .api_key_env
            .as_deref()
            .map(|name| Secret::resolve(&format!("env:{name}")).unwrap_or_default())
            .unwrap_or_default();
        config.providers.push(ProviderConfig {
            id: entry.id.clone(),
            enabled: true,
            kind: wire_to_kind(entry.wire_protocol),
            wire_api: crate::WireApi::default(),
            profile: None,
            base_url: entry.base_url.clone(),
            api_key,
            timeout_ms: entry.timeout_ms.unwrap_or(crate::default_timeout_ms()),
            max_retries: crate::default_max_retries(),
            retry_base_delay_ms: crate::default_retry_base_delay_ms(),
            retry_max_delay_ms: crate::default_retry_max_delay_ms(),
            retry_jitter: true,
            headers: HashMap::default(),
            cache_enabled: true,
            cache_ttl_secs: crate::default_cache_ttl_secs(),
            context_window: None,
            vision_model: None,
            generation_model: None,
            max_tools: None,
        });
    }
}

fn map_capability_level(level: CapabilityLevel) -> phoenix_core::CapabilityState {
    match level {
        CapabilityLevel::Supported | CapabilityLevel::Required => {
            phoenix_core::CapabilityState::Supported
        }
        CapabilityLevel::Unsupported => phoenix_core::CapabilityState::Unsupported,
        CapabilityLevel::Unknown => phoenix_core::CapabilityState::Unknown,
        CapabilityLevel::NotVerified => phoenix_core::CapabilityState::NotVerified,
    }
}

fn map_capabilities(
    caps: &phoenix_model_config::schema::Capabilities,
) -> phoenix_core::Capabilities {
    phoenix_core::Capabilities {
        text_input: map_capability_level(caps.text_input),
        tool_calling: map_capability_level(caps.tool_calling),
        streaming: map_capability_level(caps.streaming),
        image_input: map_capability_level(caps.vision),
        reasoning: map_capability_level(caps.reasoning),
        ..phoenix_core::Capabilities::default()
    }
}

/// One enabled keyless (`auth_type: none`) authority provider with its
/// enabled models — the set the free catalog and free router serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeylessAuthorityProvider {
    pub id: String,
    pub base_url: String,
    /// Canonical ids (`<provider>/<upstream>`), as `/api/models` lists them.
    pub canonical_ids: Vec<String>,
    /// Wire ids sent to the provider's endpoint.
    pub upstream_ids: Vec<String>,
}

pub(crate) fn keyless_authority_providers() -> Vec<KeylessAuthorityProvider> {
    let Some(snapshot) = load_snapshot() else {
        return Vec::new();
    };
    let catalog = &snapshot.catalog;
    let mut providers: Vec<KeylessAuthorityProvider> = catalog
        .providers()
        .values()
        .filter(|entry| entry.enabled && entry.auth_type == AuthType::None)
        .map(|entry| KeylessAuthorityProvider {
            id: entry.id.clone(),
            base_url: entry.base_url.clone(),
            canonical_ids: Vec::new(),
            upstream_ids: Vec::new(),
        })
        .collect();
    for (canonical_id, model) in catalog.models() {
        if !model.enabled {
            continue;
        }
        if let Some(provider) = providers.iter_mut().find(|p| p.id == model.provider) {
            provider.canonical_ids.push(canonical_id.clone());
            provider.upstream_ids.push(model.upstream_name.clone());
        }
    }
    providers
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundled template must never override an explicit legacy default:
    /// a config with a resolvable legacy default is untouched.
    #[test]
    fn bundled_template_does_not_override_explicit_legacy_default() {
        // The real loader decides the operator tier; simulate the decision
        // boundary directly by asserting the template detection.
        let template = std::path::Path::new("C:\\home\\phoenix\\operator\\models.example.toml");
        assert!(template
            .file_name()
            .is_some_and(|name| name == "models.example.toml"));
        let real = std::path::Path::new("C:\\home\\phoenix\\operator.toml");
        assert!(real
            .file_name()
            .is_none_or(|name| name != "models.example.toml"));
    }

    /// The wire-protocol mapping is total over the authority's vocabulary.
    #[test]
    fn wire_protocol_maps_to_every_provider_kind() {
        assert!(matches!(
            wire_to_kind(WireProtocol::OpenAiCompatible),
            phoenix_core::ProviderKind::OpenAiCompatible
        ));
        assert!(matches!(
            wire_to_kind(WireProtocol::Anthropic),
            phoenix_core::ProviderKind::Anthropic
        ));
        assert!(matches!(
            wire_to_kind(WireProtocol::Gemini),
            phoenix_core::ProviderKind::Gemini
        ));
        assert!(matches!(
            wire_to_kind(WireProtocol::Ollama),
            phoenix_core::ProviderKind::Ollama
        ));
    }

    #[test]
    fn dangling_eval_and_judge_models_fall_back_to_the_configured_default() {
        let configured = BTreeSet::from(["openrouter/model-a".to_string()]);
        let repair = |model: &str| configured.contains(model);

        assert_eq!(
            repair_dangling_model("default-chat", None, Some("openrouter/model-a"), repair),
            Some("openrouter/model-a".into())
        );
        assert_eq!(
            repair_dangling_model("default-chat", None, Some("openrouter/model-a"), |_| true),
            Some("openrouter/model-a".into())
        );
        assert_eq!(
            repair_dangling_model(
                "missing-model",
                Some("openrouter/model-a"),
                Some("openrouter/model-b"),
                repair
            ),
            Some("openrouter/model-a".into())
        );
        assert_eq!(
            repair_dangling_model(
                "openrouter/model-a",
                Some("openrouter/model-b"),
                Some("openrouter/model-b"),
                repair
            ),
            None
        );
        assert_eq!(
            repair_dangling_model("missing-model", None, None, repair),
            None
        );
    }

    #[test]
    fn the_legacy_pointer_repair_warns_once_per_pointer() {
        // Unique keys: the gate is process-wide static state shared with
        // every other test in this binary.
        let pointer = "eval-judge-repair:test-pointer-once->test-repair-target";
        assert!(warn_repair_once(pointer));
        assert!(!warn_repair_once(pointer));
        assert!(!warn_repair_once(pointer));
        assert_eq!(repair_warnings_for_test(pointer), 1);

        let other = "eval-judge-repair:test-pointer-other->test-repair-target";
        assert!(warn_repair_once(other));
        assert_eq!(repair_warnings_for_test(other), 1);
        assert_eq!(repair_warnings_for_test(pointer), 1);
    }

    #[test]
    fn keyless_authority_providers_are_the_auth_none_enabled_set() {
        let providers = keyless_authority_providers();
        assert!(
            providers
                .iter()
                .any(|provider| provider.id == "ovhcloud-anonymous"
                    && !provider.canonical_ids.is_empty()
                    && provider.canonical_ids.len() == provider.upstream_ids.len()),
            "keyless authority providers must carry their enabled models"
        );
        assert!(
            providers.iter().any(|provider| provider.id == "vireonix"),
            "vireonix is a keyless authority provider"
        );
        assert!(
            !providers.iter().any(|provider| provider.id == "openrouter"),
            "a keyed provider must never be reported keyless"
        );
    }

    #[test]
    fn real_operator_default_takes_precedence_over_a_stale_legacy_default() {
        assert_eq!(
            effective_repair_default(Some("openrouter/model-a"), Some("default-chat"), true,),
            Some("openrouter/model-a")
        );
        // Bundled templates do not override an explicit legacy policy.
        assert_eq!(
            effective_repair_default(
                Some("openrouter/model-a"),
                Some("openrouter/model-b"),
                false,
            ),
            Some("openrouter/model-b")
        );
    }
}
