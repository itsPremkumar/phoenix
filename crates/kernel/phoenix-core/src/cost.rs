use std::sync::OnceLock;

use phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts};
use serde::{Deserialize, Serialize};

use crate::model::Usage;

/// Pricing and free-tier markers from `config/catalogs/model_pricing.json`.
/// Keeping them in the catalog means a new model family never needs a code edit.
#[derive(Debug, Deserialize)]
struct PricingCatalog {
    fallback: ModelCost,
    families: Vec<ModelFamily>,
    free_markers: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ModelFamily {
    contains: String,
    cost: ModelCost,
}

fn parse_catalog(raw: &str) -> Result<PricingCatalog, String> {
    serde_json::from_str(raw).map_err(|error| format!("invalid model pricing catalog: {error}"))
}

/// Legacy compile-time pricing catalog (`include_str!` of
/// `config/catalogs/model_pricing.json`).
///
/// Deprecated as an authority by the runtime-editable architecture (plan §7
/// S3). New callers should use [`price_usage_default`] / [`price_usage_runtime`]
/// with the runtime exact-id pricing; this function and the substring family
/// matcher in [`model_cost`] stay as the fallback for an explicit `off` or an
/// unknown id.
fn catalog() -> &'static PricingCatalog {
    static CATALOG: OnceLock<PricingCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| PricingCatalog {
        fallback: ModelCost::FREE,
        families: Vec::new(),
        free_markers: Vec::new(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModelCost {
    pub input_per_million: f64,
    pub output_per_million: f64,
    pub cache_read_per_million: f64,
}

impl ModelCost {
    pub const FREE: ModelCost = ModelCost {
        input_per_million: 0.0,
        output_per_million: 0.0,
        cache_read_per_million: 0.0,
    };

    pub fn is_free(&self) -> bool {
        self.input_per_million == 0.0
            && self.output_per_million == 0.0
            && self.cache_read_per_million == 0.0
    }
}

pub fn model_cost(model: &str) -> ModelCost {
    let id = model.to_ascii_lowercase();
    if is_free_model(&id) {
        return ModelCost::FREE;
    }
    let catalog = catalog();
    for family in &catalog.families {
        if id.contains(&family.contains) {
            return family.cost;
        }
    }
    catalog.fallback
}

pub fn default_cost() -> ModelCost {
    catalog().fallback
}

pub fn model_cost_for(model: &str, provider: Option<crate::model::ProviderKind>) -> ModelCost {
    if let Some(crate::model::ProviderKind::Ollama) = provider {
        return ModelCost::FREE;
    }
    model_cost(model)
}

pub fn is_free_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    catalog()
        .free_markers
        .iter()
        .any(|marker| id.contains(marker))
}

/// Prices a usage record, returning `None` when the price is unknown.
///
/// A provider-reported value is trusted only when it is finite and
/// non-negative. Invalid reports (NaN, infinities, negative amounts) are
/// discarded rather than silently passed along as a measurement: unknown must
/// stay unknown instead of turning into a fabricated zero or a made-up number.
pub fn price_usage(usage: &Usage, cost: &ModelCost) -> Option<f64> {
    if let Some(reported) = usage.reported_cost_usd {
        return (reported.is_finite() && reported >= 0.0).then_some(reported);
    }
    if cost.is_free() {
        return Some(0.0);
    }
    let cached = usage.cached_input_tokens.unwrap_or(0);
    let fresh = usage.input_tokens.saturating_sub(cached);
    // Thin wrapper: CostMath keeps the legacy fresh/cached/output operation
    // order; the reported-cost, free-model and validity gates stay here.
    let computed = CostMath::core_total(CostInput::new(
        CostRates {
            input: cost.input_per_million,
            output: cost.output_per_million,
            cache_read: cost.cache_read_per_million,
            cache_write: 0.0,
        },
        TokenCounts {
            input: fresh,
            output: usage.output_tokens,
            cache_read: cached,
            cache_write: 0,
        },
    ));
    (computed.is_finite() && computed >= 0.0).then_some(computed)
}

/// Value of the `PHOENIX_MODEL_CONFIG_V2` flag (architecture plan §7:
/// `off | shadow | on`). Since Wave 2 the runtime-editable paths are **on by
/// default**; only an explicit `off` restores the compile-time-catalog
/// behavior for one release. `shadow` is an alias of `on`.
pub fn model_config_v2_enabled() -> bool {
    model_config_v2_enabled_from(std::env::var("PHOENIX_MODEL_CONFIG_V2").ok().as_deref())
}

/// Pure seam for [`model_config_v2_enabled`] so tests can prove both paths
/// without touching process-global environment.
pub fn model_config_v2_enabled_from(value: Option<&str>) -> bool {
    !value.is_some_and(|value| value.trim().eq_ignore_ascii_case("off"))
}

/// Minimal seam a runtime model-config handle must expose for **exact-id**
/// pricing. The planned `ModelConfigHandle` (phoenix-config
/// `model_config::service`, §5.2/§5.4 of the architecture plan) should implement
/// this by reading its `snapshot().catalog` (`ResolvedCatalog`) entry for the
/// canonical id. No duplicate price type is introduced here: the handle
/// converts the planned rate type into the existing [`ModelCost`].
///
/// Never implement this with a `contains`/family rule — that is precisely the
/// legacy bug (`gpt-4o-mini` was billed at the `gpt-4o` rate).
pub trait RuntimePricingHandle {
    /// Returns the price for an *exact* canonical id, or `None` when absent.
    fn exact_cost(&self, canonical_id: &str) -> Option<ModelCost>;
}

impl<T: RuntimePricingHandle + ?Sized> RuntimePricingHandle for &T {
    fn exact_cost(&self, canonical_id: &str) -> Option<ModelCost> {
        (**self).exact_cost(canonical_id)
    }
}

impl<T: RuntimePricingHandle + ?Sized> RuntimePricingHandle for std::sync::Arc<T> {
    fn exact_cost(&self, canonical_id: &str) -> Option<ModelCost> {
        (**self).exact_cost(canonical_id)
    }
}

/// Prices a usage record using the runtime-editable catalog through `handle`.
///
/// The lookup is **exact canonical id only**. When the V2 flag is off, or the
/// handle has no entry for the id, the legacy [`model_cost`] (substring family
/// matcher) stays in force as an additive fallback. The math is unchanged:
/// [`price_usage`] remains the single price calculator.
pub fn price_usage_runtime<H: RuntimePricingHandle>(
    usage: &Usage,
    model_id: &str,
    handle: &H,
) -> Option<f64> {
    price_usage_runtime_with_flag(usage, model_id, handle, model_config_v2_enabled())
}

/// Explicit-flag variant of [`price_usage_runtime`], useful for composition
/// roots that already parsed `PHOENIX_MODEL_CONFIG_V2` and for deterministic
/// tests that must not touch process-global environment.
pub fn price_usage_runtime_with_flag<H: RuntimePricingHandle>(
    usage: &Usage,
    model_id: &str,
    handle: &H,
    v2_enabled: bool,
) -> Option<f64> {
    if v2_enabled {
        if let Some(cost) = handle.exact_cost(model_id) {
            return price_usage(usage, &cost);
        }
    }
    price_usage(usage, &model_cost(model_id))
}

/// Default production price path: prefers the generated exact-id runtime price
/// file and falls back to the legacy substring [`model_cost`] **only** when the
/// runtime file is absent/invalid, the id is unknown to it, or V2 is explicitly
/// off. [`price_usage`] stays the single arithmetic calculator.
#[must_use]
pub fn price_usage_default(usage: &Usage, model_id: &str) -> Option<f64> {
    price_usage_default_with_flag(usage, model_id, model_config_v2_enabled())
}

/// Alias for [`price_usage_default`] that names the runtime preference at the
/// call site.
#[must_use]
pub fn price_usage_with_runtime(usage: &Usage, model_id: &str) -> Option<f64> {
    price_usage_default(usage, model_id)
}

/// Flag-explicit variant of [`price_usage_default`].
#[must_use]
pub fn price_usage_default_with_flag(
    usage: &Usage,
    model_id: &str,
    v2_enabled: bool,
) -> Option<f64> {
    price_usage_default_from_path_with_flag(usage, model_id, None, v2_enabled)
}

/// Path-injectable seam for [`price_usage_default`]. `Some(path)` lets tests
/// prove runtime-vs-fallback behavior without touching process-global env;
/// `None` uses the env override / repo-relative generated file.
#[must_use]
pub fn price_usage_default_from_path_with_flag(
    usage: &Usage,
    model_id: &str,
    path: Option<&std::path::Path>,
    v2_enabled: bool,
) -> Option<f64> {
    if v2_enabled {
        let handle = match path {
            Some(path) => GeneratedPricingHandle::from_file(path),
            None => GeneratedPricingHandle::from_runtime_disk(),
        };
        if let Some(cost) = handle.and_then(|handle| handle.exact_cost(model_id)) {
            return price_usage(usage, &cost);
        }
    }
    price_usage(usage, &model_cost(model_id))
}

/// Generated exact-id price cache (`config/generated/model-pricing.json`,
/// plan §3) as a concrete [`RuntimePricingHandle`].
///
/// This is an adapter over an existing file artifact, not a new price authority
/// and not a duplicate type: the authority is `config/models.toml`, and the
/// planned `ModelConfigHandle` service can implement the same trait directly
/// from its `ResolvedCatalog` snapshot. `cache_read = 0` follows the documented
/// policy (§4.1) of using the input rate.
#[derive(Debug, Clone, Default)]
pub struct GeneratedPricingHandle {
    prices: std::collections::HashMap<String, ModelCost>,
}

/// Default location of the generated exact-id price map — the blessed runtime
/// cache: regenerated byte-identically from `config/models.toml` (I6 gate),
/// hash-verified, and the single place pricing is read at runtime.
pub const GENERATED_PRICING_FILE: &str = "config/generated/model-pricing.json";

/// Authoritative path override for the generated price map.
pub const GENERATED_PRICING_FILE_ENV: &str = "PHOENIX_MODEL_PRICING_FILE";

impl GeneratedPricingHandle {
    /// Parses the `{ "canonical/id": { input, output, cache_read, cache_write } }`
    /// artifact. Keys are used verbatim — no aliases, no substring matching.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let raw: serde_json::Value =
            serde_json::from_str(json).map_err(|error| format!("invalid generated pricing: {error}"))?;
        let object = raw
            .as_object()
            .ok_or("generated pricing must be a JSON object")?;
        let mut prices = std::collections::HashMap::with_capacity(object.len());
        for (id, rate) in object {
            let number = |key: &str| {
                rate.get(key)
                    .and_then(serde_json::Value::as_f64)
                    .ok_or_else(|| format!("missing {key} rate for {id}"))
            };
            let input_per_million = number("input")?;
            let output_per_million = number("output")?;
            let cache_read = number("cache_read")?;
            if [input_per_million, output_per_million, cache_read]
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
            {
                return Err(format!("invalid rate for {id}"));
            }
            prices.insert(
                id.clone(),
                ModelCost {
                    input_per_million,
                    output_per_million,
                    cache_read_per_million: if cache_read == 0.0 {
                        input_per_million
                    } else {
                        cache_read
                    },
                },
            );
        }
        Ok(Self { prices })
    }

    /// Reads the generated map from an explicit path.
    #[must_use]
    pub fn from_file(path: &std::path::Path) -> Option<Self> {
        let json = std::fs::read_to_string(path).ok()?;
        Self::from_json(&json).ok()
    }

    /// Reads the generated map using the env override, then the repo-relative
    /// default. Returns `None` when absent/invalid so callers keep the fallback.
    #[must_use]
    pub fn from_runtime_disk() -> Option<Self> {
        let path = std::env::var_os(GENERATED_PRICING_FILE_ENV)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(GENERATED_PRICING_FILE));
        Self::from_file(&path)
    }

    pub fn len(&self) -> usize {
        self.prices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.prices.is_empty()
    }
}

impl RuntimePricingHandle for GeneratedPricingHandle {
    fn exact_cost(&self, canonical_id: &str) -> Option<ModelCost> {
        self.prices.get(canonical_id).copied()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunCost {
    micros: u64,
}

impl RunCost {
    pub fn zero() -> Self {
        Self { micros: 0 }
    }

    /// Converts a *known* USD amount into micros.
    ///
    /// Returns `None` for NaN, infinities, negative amounts and amounts too
    /// large to represent. Unknown/invalid input is never silently converted
    /// into [`RunCost::zero()`], which means "measured zero", not "unknown".
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub fn from_usd(usd: f64) -> Option<Self> {
        if !usd.is_finite() || usd < 0.0 {
            return None;
        }
        let micros = (usd * 1_000_000.0).round();
        if !micros.is_finite() || micros < 0.0 || micros > u64::MAX as f64 {
            return None;
        }
        Some(Self {
            micros: micros as u64,
        })
    }

    /// Prices a usage record while keeping an unknown price unknown.
    pub fn from_usage(usage: &Usage, cost: &ModelCost) -> Option<Self> {
        price_usage(usage, cost).and_then(Self::from_usd)
    }

    pub fn micros(&self) -> u64 {
        self.micros
    }

    pub fn usd(&self) -> f64 {
        self.micros as f64 / 1_000_000.0
    }

    pub fn add(&mut self, other: RunCost) {
        self.micros = self.micros.saturating_add(other.micros);
    }

    pub fn format_usd(&self) -> String {
        let usd = self.usd();
        if usd == 0.0 {
            return "$0.00".to_string();
        }
        if usd < 0.01 {
            return format!("${:.6}", usd);
        }
        format!("${:.2}", usd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_rules_come_from_the_catalog_not_the_code() {
        let raw = r#"{
            "fallback": {"input_per_million": 9.0, "output_per_million": 8.0, "cache_read_per_million": 7.0},
            "families": [
                {"contains": "my-family", "cost": {"input_per_million": 1.0, "output_per_million": 2.0, "cache_read_per_million": 0.5}}
            ],
            "free_markers": ["freebie"]
        }"#;
        let parsed = parse_catalog(raw).expect("valid catalog");
        assert_eq!(parsed.families[0].cost.input_per_million, 1.0);
        assert_eq!(parsed.fallback.output_per_million, 8.0);
        assert!(parsed
            .free_markers
            .iter()
            .any(|marker| "a-freebie-model".contains(marker)));
        assert!(parse_catalog("{").is_err());
    }

    #[test]
    fn a_known_model_has_its_own_price() {
        let cost = model_cost("claude-sonnet-4-5-20250514");
        assert_eq!(cost.input_per_million, 3.0);
        assert_eq!(cost.output_per_million, 15.0);
    }

    #[test]
    fn an_unknown_model_falls_back_to_the_default() {
        assert_eq!(model_cost("some-model-nobody-has-heard-of"), default_cost());
    }

    #[test]
    fn a_local_model_is_free_when_the_provider_says_it_is_local() {
        assert!(model_cost_for(
            "llama3.2:3b-instruct-q4_K_M",
            Some(crate::model::ProviderKind::Ollama)
        )
        .is_free());
        assert!(
            !model_cost_for(
                "llama3.2:3b-instruct-q4_K_M",
                Some(crate::model::ProviderKind::OpenAiCompatible)
            )
            .is_free(),
            "the same name behind a paid provider is not free"
        );
    }

    #[test]
    fn only_unambiguous_markers_make_a_name_free() {
        assert!(model_cost("gpt-4o:free").is_free());
        assert!(model_cost("my-local-assistant").is_free());
        assert!(!model_cost("llama3.2:3b-instruct-q4_K_M").is_free());
        assert!(!model_cost("gpt-4o").is_free());
    }

    #[test]
    fn an_anthropic_cached_read_costs_a_tenth_of_a_fresh_input() {
        let cost = model_cost("claude-sonnet-4-5");
        assert!((cost.cache_read_per_million * 10.0 - cost.input_per_million).abs() < 1e-9);
    }

    #[test]
    fn an_openai_cached_read_costs_half_of_a_fresh_input() {
        let cost = model_cost("gpt-4o");
        assert!((cost.cache_read_per_million * 2.0 - cost.input_per_million).abs() < 1e-9);
    }

    #[test]
    fn a_usage_record_is_priced_with_its_cached_tokens_separated() {
        let cost = model_cost("claude-sonnet-4-5");
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 0,
            cached_input_tokens: Some(500_000),
            ..Default::default()
        };
        let priced = price_usage(&usage, &cost).expect("a known price");
        assert!((priced - 1.65).abs() < 1e-9);
    }

    #[test]
    fn a_provider_reported_cost_wins_over_the_table() {
        let cost = model_cost("gpt-4o");
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            reported_cost_usd: Some(1.23),
            ..Default::default()
        };
        let priced = price_usage(&usage, &cost).expect("a known price");
        assert!((priced - 1.23).abs() < 1e-9);
    }

    #[test]
    fn a_free_model_costs_nothing_even_with_tokens() {
        let cost = model_cost_for("llama3.2:3b", Some(crate::model::ProviderKind::Ollama));
        let usage = Usage {
            input_tokens: 10_000_000,
            output_tokens: 10_000_000,
            ..Default::default()
        };
        assert_eq!(price_usage(&usage, &cost), Some(0.0));
    }

    #[test]
    fn a_cost_is_formatted_without_scientific_notation() {
        assert_eq!(RunCost::from_usd(1.5).expect("known").format_usd(), "$1.50");
        assert_eq!(RunCost::from_usd(0.0).expect("known").format_usd(), "$0.00");
        let tiny = RunCost::from_usd(0.000002).expect("known").format_usd();
        assert!(
            !tiny.contains('e'),
            "a cost must not be in scientific notation: {tiny}"
        );
        assert!(tiny.starts_with('$'));
    }

    #[test]
    fn costs_add_without_drifting() {
        let mut total = RunCost::zero();
        for _ in 0..1_000 {
            total.add(RunCost::from_usd(0.000_001).expect("known"));
        }
        assert_eq!(total.micros(), 1_000);
    }

    #[test]
    fn an_invalid_usd_amount_is_unknown_not_zero() {
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            assert_eq!(RunCost::from_usd(invalid), None, "{invalid}");
        }
        assert_eq!(RunCost::from_usd(0.0), Some(RunCost::zero()));
        assert_eq!(RunCost::from_usd(f64::MAX), None, "overflow is unknown");
    }

    #[test]
    fn an_invalid_reported_cost_is_unknown_not_measured() {
        let cost = model_cost("gpt-4o");
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            let usage = Usage {
                input_tokens: 1_000_000,
                output_tokens: 1_000_000,
                reported_cost_usd: Some(invalid),
                ..Default::default()
            };
            assert_eq!(price_usage(&usage, &cost), None, "{invalid}");
            assert_eq!(RunCost::from_usage(&usage, &cost), None, "{invalid}");
        }
    }

    struct ExactHandle {
        prices: std::collections::HashMap<&'static str, ModelCost>,
    }

    impl RuntimePricingHandle for ExactHandle {
        fn exact_cost(&self, canonical_id: &str) -> Option<ModelCost> {
            self.prices.get(canonical_id).copied()
        }
    }

    fn exact_handle() -> ExactHandle {
        ExactHandle {
            prices: std::collections::HashMap::from([
                (
                    "openai/gpt-4o-mini",
                    ModelCost {
                        input_per_million: 0.15,
                        output_per_million: 0.60,
                        cache_read_per_million: 0.075,
                    },
                ),
                (
                    "openai/gpt-4o",
                    ModelCost {
                        input_per_million: 2.5,
                        output_per_million: 10.0,
                        cache_read_per_million: 1.25,
                    },
                ),
            ]),
        }
    }

    #[test]
    fn legacy_substring_matcher_overcharges_gpt_4o_mini() {
        // Documents the bug the V2 path fixes: "gpt-4o-mini" contains
        // "gpt-4o", so the legacy family rule bills 2.5/10 instead of 0.15/0.60.
        let legacy = model_cost("gpt-4o-mini");
        assert_eq!(legacy.input_per_million, 2.5);
        assert_eq!(legacy.output_per_million, 10.0);
    }

    #[test]
    fn runtime_pricing_uses_the_exact_canonical_id() {
        let handle = exact_handle();
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let priced =
            price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini", &handle, true)
                .expect("exact price");
        assert!(
            (priced - 0.75).abs() < 1e-9,
            "0.15 input + 0.60 output, never the 2.5/10 gpt-4o family rate: {priced}"
        );
    }

    #[test]
    fn generated_pricing_handle_is_exact_id_only() {
        let json = r#"{
            "openai/gpt-4o-mini": {"input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0},
            "openai/gpt-4o": {"input": 2.5, "output": 10.0, "cache_read": 1.25, "cache_write": 0}
        }"#;
        let handle = GeneratedPricingHandle::from_json(json).expect("valid generated pricing");
        assert_eq!(handle.len(), 2);
        assert_eq!(
            handle.exact_cost("openai/gpt-4o-mini").expect("exact").input_per_million,
            0.15
        );
        assert!(
            handle.exact_cost("gpt-4o-mini").is_none(),
            "a bare/wire name is not a canonical id"
        );
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let priced = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini", &handle, true)
            .expect("exact price");
        assert!((priced - 0.75).abs() < 1e-9);
        assert!(GeneratedPricingHandle::from_json("{broken").is_err());
    }

    #[test]
    fn runtime_pricing_falls_back_to_legacy_when_off_or_id_absent() {
        let handle = exact_handle();
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let off = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini", &handle, false)
            .expect("legacy fallback");
        assert!(
            (off - 12.5).abs() < 1e-9,
            "V2 off preserves the legacy 2.5 + 10 rate: {off}"
        );
        let absent = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-nano", &handle, true)
            .expect("legacy fallback for unknown id");
        assert!(
            (absent - 12.5).abs() < 1e-9,
            "an unlisted canonical id keeps the legacy rate: {absent}"
        );
    }

    #[test]
    fn runtime_flag_is_on_by_default_and_off_only_when_explicit() {
        assert!(model_config_v2_enabled_from(None));
        assert!(model_config_v2_enabled_from(Some("")));
        assert!(model_config_v2_enabled_from(Some("on")));
        assert!(model_config_v2_enabled_from(Some("shadow")));
        assert!(!model_config_v2_enabled_from(Some("off")));
        assert!(!model_config_v2_enabled_from(Some(" OFF ")));
    }

    #[test]
    fn default_price_path_prefers_runtime_file_and_falls_back_when_absent_or_unknown() {
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "phoenix-pricing-{}-{nonce}.json",
            std::process::id()
        ));
        std::fs::write(
            &path,
            r#"{
                "openai/gpt-4o-mini": {"input": 0.15, "output": 0.6, "cache_read": 0.075, "cache_write": 0}
            }"#,
        )
        .expect("write generated pricing");

        // Default-on path prefers the exact runtime price.
        let runtime = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&path),
            true,
        )
        .expect("runtime price");
        assert!((runtime - 0.75).abs() < 1e-9, "exact price: {runtime}");

        // Unknown id, explicit off, absent file and damaged file all keep the
        // legacy fallback without panicking.
        let unknown = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-nano",
            Some(&path),
            true,
        )
        .expect("legacy fallback for unknown id");
        assert!((unknown - 12.5).abs() < 1e-9);

        let off = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&path),
            false,
        )
        .expect("legacy fallback when disabled");
        assert!((off - 12.5).abs() < 1e-9);

        let absent_path = path.with_extension("absent.json");
        let absent = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&absent_path),
            true,
        )
        .expect("legacy fallback when file is absent");
        assert!((absent - 12.5).abs() < 1e-9);

        std::fs::write(&path, "{broken").expect("damage generated pricing");
        let damaged = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&path),
            true,
        )
        .expect("legacy fallback when file is invalid");
        assert!((damaged - 12.5).abs() < 1e-9);

        let _ = std::fs::remove_file(&path);
    }
}
