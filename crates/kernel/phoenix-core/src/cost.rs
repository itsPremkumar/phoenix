use std::sync::OnceLock;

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

fn catalog() -> &'static PricingCatalog {
    static CATALOG: OnceLock<PricingCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        parse_catalog(include_str!("../../../../config/catalogs/model_pricing.json"))
            .expect("the checked-in model pricing catalog must be valid")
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
    let fresh = usage.input_tokens.saturating_sub(cached) as f64;
    let cached = cached as f64;
    let computed = (fresh / 1_000_000.0) * cost.input_per_million
        + (cached / 1_000_000.0) * cost.cache_read_per_million
        + (usage.output_tokens as f64 / 1_000_000.0) * cost.output_per_million;
    (computed.is_finite() && computed >= 0.0).then_some(computed)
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
}
