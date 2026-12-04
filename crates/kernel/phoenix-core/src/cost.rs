use std::sync::OnceLock;

use phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts};
use serde::{Deserialize, Serialize};

use crate::model::Usage;

/// Shape of the legacy pricing catalog. The file that used to feed it is gone,
/// so the runtime catalog now carries only free-tier markers and no prices.
#[derive(Debug, Deserialize)]
struct PricingCatalog {
    /// `None` means the legacy catalog has no price authority for an id. It is
    /// deliberately not a free or average rate: a fabricated number would be
    /// reported as a measured cost and would hide an indeterminate price.
    fallback: Option<ModelCost>,
    families: Vec<ModelFamily>,
    free_markers: Vec<String>,
}

/// Free-tier markers carry genuine zero-price semantics (`:free`, `/free`,
/// local runtimes), not a guess at a paid model's rate. They stay in code so
/// the empty legacy catalog can still recognise a truly free model while an
/// unlisted paid model has no price at all.
const FREE_MODEL_MARKERS: &[&str] = &[
    "ollama",
    "llama.cpp",
    "lmstudio",
    "lm-studio",
    ":free",
    "/free",
    "-local",
    "local-",
];

#[derive(Debug, Deserialize)]
struct ModelFamily {
    contains: String,
    cost: ModelCost,
}

#[cfg(test)]
fn parse_catalog(raw: &str) -> Result<PricingCatalog, String> {
    serde_json::from_str(raw).map_err(|error| format!("invalid model pricing catalog: {error}"))
}

/// Legacy compile-time pricing catalog.
///
/// Deprecated as a price authority by the runtime-editable architecture (plan
/// §7 S3): the cited `config/catalogs/model_pricing.json` no longer exists, so
/// there are no family rates and **no fallback rate**. New callers should use
/// [`price_usage_default`] / [`price_usage_runtime`] with the exact-id runtime
/// pricing. The only legacy signal kept here is which names are *genuinely*
/// free; an unlisted paid model is indeterminate, never a measured $0.
fn catalog() -> &'static PricingCatalog {
    static CATALOG: OnceLock<PricingCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| PricingCatalog {
        fallback: None,
        families: Vec::new(),
        free_markers: FREE_MODEL_MARKERS
            .iter()
            .map(|marker| (*marker).to_string())
            .collect(),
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

/// Legacy price lookup. `Some(ModelCost::FREE)` is a *genuine* free model;
/// `None` means the price is unknown and must stay indeterminate. Returning
/// `Option` is the root-cause fix: a missing entry can no longer be mistaken
/// for a measured zero by [`price_usage`].
pub fn model_cost(model: &str) -> Option<ModelCost> {
    let id = model.to_ascii_lowercase();
    if is_free_model(&id) {
        return Some(ModelCost::FREE);
    }
    let catalog = catalog();
    for family in &catalog.families {
        if id.contains(&family.contains) {
            return Some(family.cost);
        }
    }
    catalog.fallback
}

/// The legacy catalog has no default rate: with no family match, no price is
/// known. Callers must treat `None` as indeterminate, not as free.
pub fn default_cost() -> Option<ModelCost> {
    catalog().fallback
}

pub fn model_cost_for(
    model: &str,
    provider: Option<crate::model::ProviderKind>,
) -> Option<ModelCost> {
    if let Some(crate::model::ProviderKind::Ollama) = provider {
        return Some(ModelCost::FREE);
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

/// Prices a usage record whose model price may be unknown.
///
/// `None` means there is no known price, so the result is indeterminate
/// (`None`) rather than a fabricated `Some(0.0)`. `Some(&ModelCost::FREE)` is a
/// genuinely free model and still prices as `Some(0.0)` via [`price_usage`].
pub fn price_usage_known(usage: &Usage, cost: Option<&ModelCost>) -> Option<f64> {
    price_usage(usage, cost?)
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
/// handle has no entry for the id, the legacy [`model_cost`] is consulted only
/// for genuinely free names; an unlisted paid id stays indeterminate (`None`)
/// instead of being billed at a fabricated rate. The math is unchanged:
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
    price_usage_known(usage, model_cost(model_id).as_ref())
}

/// Default production price path: prefers the generated exact-id runtime price
/// file and consults the legacy [`model_cost`] only for genuinely free names
/// when the runtime file is absent/invalid, the id is unknown to it, or V2 is
/// explicitly off. An unlisted paid id is indeterminate, never a measured $0.
/// [`price_usage`] stays the single arithmetic calculator.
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
    price_usage_known(usage, model_cost(model_id).as_ref())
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
        let raw: serde_json::Value = serde_json::from_str(json)
            .map_err(|error| format!("invalid generated pricing: {error}"))?;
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
        assert_eq!(
            parsed
                .fallback
                .expect("a catalog that carries a fallback")
                .output_per_million,
            8.0
        );
        assert!(parsed
            .free_markers
            .iter()
            .any(|marker| "a-freebie-model".contains(marker)));
        assert!(parse_catalog("{").is_err());
    }

    #[test]
    fn an_unlisted_paid_model_has_no_fabricated_legacy_price() {
        // Stale premise updated: the cited `config/catalogs/model_pricing.json`
        // no longer exists, so the legacy catalog has no `claude-sonnet` family
        // rate. Paid prices come only from the generated exact-id file; the
        // legacy lookup must report `None`, never a guessed or free rate.
        assert!(model_cost("claude-sonnet-4-5-20250514").is_none());
        assert!(price_usage_known(
            &Usage {
                input_tokens: 1_000,
                ..Default::default()
            },
            model_cost("claude-sonnet-4-5-20250514").as_ref()
        )
        .is_none());
    }

    #[test]
    fn an_unknown_paid_model_has_no_default_price() {
        // Stale premise updated: `default_cost()` used to be a fabricated
        // fallback rate (and later FREE). Both the lookup and the default are
        // now `None`, so an unknown price cannot become a measured $0.
        assert_eq!(model_cost("some-model-nobody-has-heard-of"), None);
        assert_eq!(default_cost(), None);
    }

    #[test]
    fn a_local_model_is_free_when_the_provider_says_it_is_local() {
        // Ollama runs on the operator's hardware: a genuine free model, so it
        // stays `Some(FREE)` and prices as a measured $0.
        assert!(model_cost_for(
            "llama3.2:3b-instruct-q4_K_M",
            Some(crate::model::ProviderKind::Ollama)
        )
        .expect("Ollama is genuinely free")
        .is_free());
        // Stale premise updated: the same name behind a paid provider used to
        // inherit a fabricated family rate. With no legacy rate it is now
        // unknown (`None`), which is not the same as free.
        assert!(
            model_cost_for(
                "llama3.2:3b-instruct-q4_K_M",
                Some(crate::model::ProviderKind::OpenAiCompatible)
            )
            .is_none(),
            "the same name behind a paid provider is unknown, not free"
        );
    }

    #[test]
    fn only_unambiguous_markers_make_a_name_free() {
        // Genuine free markers keep their measured-zero price.
        assert!(model_cost("gpt-4o:free")
            .expect("a :free marker is genuinely free")
            .is_free());
        assert!(model_cost("my-local-assistant")
            .expect("a local- marker is genuinely free")
            .is_free());
        // Stale premise updated: "not free" used to mean a fabricated family
        // rate existed. Unmarked paid names are now indeterminate instead.
        assert!(model_cost("llama3.2:3b-instruct-q4_K_M").is_none());
        assert!(model_cost("gpt-4o").is_none());
    }

    #[test]
    fn an_unknown_paid_model_is_indeterminate_not_measured_zero() {
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        assert_eq!(
            price_usage_known(&usage, model_cost("a-new-paid-model").as_ref()),
            None,
            "no price means indeterminate, never a fabricated measured $0"
        );
        let free = model_cost("gpt-4o:free").expect("genuinely free");
        assert_eq!(price_usage(&usage, &free), Some(0.0));
    }

    #[test]
    fn an_anthropic_cached_read_costs_a_tenth_of_a_fresh_input() {
        // Stale premise updated: the rate now comes from the exact-id runtime
        // authority, not the removed legacy family catalog.
        let cost = exact_handle()
            .exact_cost("anthropic/claude-sonnet-4-5")
            .expect("an exact runtime price");
        assert!((cost.cache_read_per_million * 10.0 - cost.input_per_million).abs() < 1e-9);
    }

    #[test]
    fn an_openai_cached_read_costs_half_of_a_fresh_input() {
        // Stale premise updated: use the exact-id price instead of a legacy
        // substring family rate.
        let cost = exact_handle()
            .exact_cost("openai/gpt-4o")
            .expect("an exact runtime price");
        assert!((cost.cache_read_per_million * 2.0 - cost.input_per_million).abs() < 1e-9);
    }

    #[test]
    fn a_usage_record_is_priced_with_its_cached_tokens_separated() {
        let cost = exact_handle()
            .exact_cost("anthropic/claude-sonnet-4-5")
            .expect("an exact runtime price");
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
        let cost = exact_handle()
            .exact_cost("openai/gpt-4o")
            .expect("an exact runtime price");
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
        let cost = model_cost_for("llama3.2:3b", Some(crate::model::ProviderKind::Ollama))
            .expect("Ollama is genuinely free");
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
        let cost = exact_handle()
            .exact_cost("openai/gpt-4o")
            .expect("an exact runtime price");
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
                    "anthropic/claude-sonnet-4-5",
                    ModelCost {
                        input_per_million: 3.0,
                        output_per_million: 15.0,
                        cache_read_per_million: 0.3,
                    },
                ),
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
    fn legacy_catalog_has_no_substring_rate_for_gpt_4o_mini() {
        // Stale premise updated: the legacy substring family matcher was
        // removed together with the missing catalog file. Its old bug (billing
        // gpt-4o-mini at the gpt-4o rate) is gone because there is no guessed
        // rate at all — the exact-id runtime price is the only paid authority.
        let legacy = model_cost("gpt-4o-mini");
        assert!(
            legacy.is_none(),
            "an unlisted paid id has no legacy price, not a substring rate"
        );
    }

    #[test]
    fn runtime_pricing_uses_the_exact_canonical_id() {
        let handle = exact_handle();
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let priced = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini", &handle, true)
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
            handle
                .exact_cost("openai/gpt-4o-mini")
                .expect("exact")
                .input_per_million,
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
    fn runtime_pricing_never_fabricates_a_legacy_rate_when_off_or_id_absent() {
        // Stale premise updated: the legacy fallback used to fabricate a 2.5 +
        // 10 rate for every unknown id. It now only recognises genuinely free
        // names; an unlisted paid id stays indeterminate.
        let handle = exact_handle();
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        let off = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini", &handle, false);
        assert!(
            off.is_none(),
            "V2 off has no fabricated legacy rate: {off:?}"
        );
        let absent = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-nano", &handle, true);
        assert!(
            absent.is_none(),
            "an unlisted canonical id is indeterminate: {absent:?}"
        );
        let free = price_usage_runtime_with_flag(&usage, "openai/gpt-4o-mini:free", &handle, false);
        assert_eq!(free, Some(0.0), "a genuine free marker still prices as $0");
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
    fn default_price_path_prefers_runtime_file_and_keeps_unknown_indeterminate() {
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

        // Stale premise updated: unknown id, explicit off, absent file and
        // damaged file used to inherit a fabricated 12.5 legacy rate. With no
        // legacy price authority they must all stay indeterminate (`None`).
        let unknown = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-nano",
            Some(&path),
            true,
        );
        assert!(unknown.is_none(), "unknown id: {unknown:?}");

        let off = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&path),
            false,
        );
        assert!(off.is_none(), "explicit off: {off:?}");

        let absent_path = path.with_extension("absent.json");
        let absent = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&absent_path),
            true,
        );
        assert!(absent.is_none(), "absent file: {absent:?}");

        std::fs::write(&path, "{broken").expect("damage generated pricing");
        let damaged = price_usage_default_from_path_with_flag(
            &usage,
            "openai/gpt-4o-mini",
            Some(&path),
            true,
        );
        assert!(damaged.is_none(), "invalid file: {damaged:?}");

        let _ = std::fs::remove_file(&path);
    }
}
