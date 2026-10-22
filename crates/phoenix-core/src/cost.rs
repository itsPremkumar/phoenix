//! The shared cost table.
//!
//! Cost is only useful if every surface that reports a number reports the *same*
//! number. The CLI, the API, the budget enforcement and the usage ledger all have to
//! agree, or the operator is comparing two different figures and trusting the wrong
//! one.
//!
//! This module is that single source. It holds a default price table for the models
//! Phoenix knows, a family fallback for the ones it does not, and the two rules that
//! are easy to get wrong:
//!
//! * **A cached read is cheaper than a fresh input.** The discount differs by family,
//!   and using the wrong one overstates or understates a run by an order of magnitude.
//! * **A local model is free.** Not "approximately free": free, and a run on a local
//!   model must not be reported as though it cost money.

use serde::{Deserialize, Serialize};

use crate::model::Usage;

/// The price of a model, in US dollars per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ModelCost {
    /// The price of a million fresh input tokens.
    pub input_per_million: f64,
    /// The price of a million output tokens.
    pub output_per_million: f64,
    /// The price of a million tokens read from the prompt cache.
    pub cache_read_per_million: f64,
}

impl ModelCost {
    /// A price where every token is free.
    pub const FREE: ModelCost = ModelCost {
        input_per_million: 0.0,
        output_per_million: 0.0,
        cache_read_per_million: 0.0,
    };

    /// Whether this model is free.
    pub fn is_free(&self) -> bool {
        self.input_per_million == 0.0
            && self.output_per_million == 0.0
            && self.cache_read_per_million == 0.0
    }
}

/// The default price table.
///
/// The values are per million tokens. A model that is not listed falls back to its
/// family, and a family that is not listed falls back to [`default_cost`], which is
/// deliberately the price of a mid-range model rather than of the cheapest one: an
/// unknown model is more likely to be expensive than free.
pub fn model_cost(model: &str) -> ModelCost {
    let id = model.to_ascii_lowercase();
    if is_free_model(&id) {
        return ModelCost::FREE;
    }
    if id.contains("claude-opus") {
        return ModelCost {
            input_per_million: 15.0,
            output_per_million: 75.0,
            // Anthropic reads a cached prompt at a tenth of the fresh input price.
            cache_read_per_million: 1.5,
        };
    }
    if id.contains("claude-sonnet") {
        return ModelCost {
            input_per_million: 3.0,
            output_per_million: 15.0,
            cache_read_per_million: 0.3,
        };
    }
    if id.contains("claude-haiku") {
        return ModelCost {
            input_per_million: 0.8,
            output_per_million: 4.0,
            cache_read_per_million: 0.08,
        };
    }
    if id.contains("gpt-5") {
        return ModelCost {
            input_per_million: 1.25,
            output_per_million: 10.0,
            // OpenAI reads a cached prompt at half the fresh input price.
            cache_read_per_million: 0.125,
        };
    }
    if id.contains("gpt-4o") {
        return ModelCost {
            input_per_million: 2.5,
            output_per_million: 10.0,
            cache_read_per_million: 1.25,
        };
    }
    if id.contains("o1") || id.contains("o3") || id.contains("o4") {
        // A reasoning model reads a cached prompt at the same discount as a fresh one.
        return ModelCost {
            input_per_million: 15.0,
            output_per_million: 60.0,
            cache_read_per_million: 7.5,
        };
    }
    if id.contains("gpt-3.5") {
        return ModelCost {
            input_per_million: 0.5,
            output_per_million: 1.5,
            cache_read_per_million: 0.5,
        };
    }
    if id.contains("gemini") {
        return ModelCost {
            input_per_million: 1.25,
            output_per_million: 5.0,
            cache_read_per_million: 0.3125,
        };
    }
    default_cost()
}

/// The price used for a model the table does not know.
///
/// It is the price of a mid-range model, not of the cheapest one. Under-reporting an
/// unknown model is the worse mistake: it lets a run overspend a budget that was
/// supposed to stop it.
pub fn default_cost() -> ModelCost {
    ModelCost {
        input_per_million: 3.0,
        output_per_million: 15.0,
        cache_read_per_million: 3.0,
    }
}

/// The price of a model, taking the provider route into account.
///
/// A local provider is always free, whatever the model is called. The model name alone
/// cannot tell you that: `llama3.2:3b` served by Ollama is free and the same name
/// served by an API is not.
pub fn model_cost_for(model: &str, provider: Option<crate::model::ProviderKind>) -> ModelCost {
    if let Some(crate::model::ProviderKind::Ollama) = provider {
        return ModelCost::FREE;
    }
    model_cost(model)
}

/// Whether a model runs on the operator's own hardware and therefore costs nothing.
///
/// This is the name-based heuristic, used when the provider is not known. It only
/// matches unambiguous markers: a name that merely *sounds* local is not evidence that
/// the call is free.
pub fn is_free_model(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    id.contains("ollama")
        || id.contains("llama.cpp")
        || id.contains("lmstudio")
        || id.contains("lm-studio")
        || id.contains(":free")
        || id.contains("/free")
        || id.contains("-local")
        || id.contains("local-")
}

/// The cost of a usage record against a price.
///
/// The reported cost wins when the provider reports one. A provider that knows its own
/// price is more accurate than a table, and a table that disagrees with the bill is
/// the wrong table.
pub fn price_usage(usage: &Usage, cost: &ModelCost) -> f64 {
    if let Some(reported) = usage.reported_cost_usd {
        return reported;
    }
    if cost.is_free() {
        return 0.0;
    }
    let cached = usage.cached_input_tokens.unwrap_or(0);
    let fresh = usage.input_tokens.saturating_sub(cached) as f64;
    let cached = cached as f64;
    (fresh / 1_000_000.0) * cost.input_per_million
        + (cached / 1_000_000.0) * cost.cache_read_per_million
        + (usage.output_tokens as f64 / 1_000_000.0) * cost.output_per_million
}

/// A cost in US dollars, held as integer micro-dollars.
///
/// Integer micro-dollars rather than a float, because money that is added up must not
/// drift. A float sum of a thousand tiny costs is not the same number twice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunCost {
    micros: u64,
}

impl RunCost {
    /// A cost of zero.
    pub fn zero() -> Self {
        Self { micros: 0 }
    }

    /// A cost from a dollar amount.
    pub fn from_usd(usd: f64) -> Self {
        if !usd.is_finite() || usd <= 0.0 {
            return Self::zero();
        }
        Self {
            micros: (usd * 1_000_000.0).round() as u64,
        }
    }

    /// A cost from a usage record.
    pub fn from_usage(usage: &Usage, cost: &ModelCost) -> Self {
        Self::from_usd(price_usage(usage, cost))
    }

    /// The cost in micro-dollars.
    pub fn micros(&self) -> u64 {
        self.micros
    }

    /// The cost in dollars.
    pub fn usd(&self) -> f64 {
        self.micros as f64 / 1_000_000.0
    }

    /// Add another cost.
    pub fn add(&mut self, other: RunCost) {
        self.micros = self.micros.saturating_add(other.micros);
    }

    /// The cost as a dollar string.
    ///
    /// Never in scientific notation: `$1.5e-6` is not a number an operator can read
    /// at a glance, and the whole point of reporting a cost is that a person reads it.
    pub fn format_usd(&self) -> String {
        let usd = self.usd();
        if usd == 0.0 {
            return "$0.00".to_string();
        }
        if usd < 0.01 {
            // Below a cent, report the micro-dollars rather than rounding to zero.
            return format!("${:.6}", usd);
        }
        format!("${:.2}", usd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // The provider is the reliable signal: Ollama runs on the operator's hardware.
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
        // A name that merely *sounds* local is not evidence that the call is free.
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
        // Half fresh input at 3.00, half cached at 0.30.
        assert!((price_usage(&usage, &cost) - 1.65).abs() < 1e-9);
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
        assert!((price_usage(&usage, &cost) - 1.23).abs() < 1e-9);
    }

    #[test]
    fn a_free_model_costs_nothing_even_with_tokens() {
        let cost = model_cost_for("llama3.2:3b", Some(crate::model::ProviderKind::Ollama));
        let usage = Usage {
            input_tokens: 10_000_000,
            output_tokens: 10_000_000,
            ..Default::default()
        };
        assert_eq!(price_usage(&usage, &cost), 0.0);
    }

    #[test]
    fn a_cost_is_formatted_without_scientific_notation() {
        assert_eq!(RunCost::from_usd(1.5).format_usd(), "$1.50");
        assert_eq!(RunCost::from_usd(0.0).format_usd(), "$0.00");
        let tiny = RunCost::from_usd(0.000002).format_usd();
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
            total.add(RunCost::from_usd(0.000_001));
        }
        assert_eq!(total.micros(), 1_000);
    }

    #[test]
    fn a_negative_or_nan_cost_is_zero() {
        assert_eq!(RunCost::from_usd(-1.0).micros(), 0);
        assert_eq!(RunCost::from_usd(f64::NAN).micros(), 0);
        assert_eq!(RunCost::from_usd(f64::INFINITY).micros(), 0);
    }
}
