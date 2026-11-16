use serde::{Deserialize, Serialize};

use crate::model::Usage;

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
    if id.contains("claude-opus") {
        return ModelCost {
            input_per_million: 15.0,
            output_per_million: 75.0,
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

pub fn default_cost() -> ModelCost {
    ModelCost {
        input_per_million: 3.0,
        output_per_million: 15.0,
        cache_read_per_million: 3.0,
    }
}

pub fn model_cost_for(model: &str, provider: Option<crate::model::ProviderKind>) -> ModelCost {
    if let Some(crate::model::ProviderKind::Ollama) = provider {
        return ModelCost::FREE;
    }
    model_cost(model)
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RunCost {
    micros: u64,
}

impl RunCost {
    pub fn zero() -> Self {
        Self { micros: 0 }
    }

    pub fn from_usd(usd: f64) -> Self {
        if !usd.is_finite() || usd <= 0.0 {
            return Self::zero();
        }
        Self {
            micros: (usd * 1_000_000.0).round() as u64,
        }
    }

    pub fn from_usage(usage: &Usage, cost: &ModelCost) -> Self {
        Self::from_usd(price_usage(usage, cost))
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
