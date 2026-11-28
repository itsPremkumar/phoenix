use phoenix_agent_types::JsNumber;
use phoenix_provider_contracts::cost::{CostInput, CostMath, CostRates, TokenCounts};

/// Canonical cost engine re-export so legacy provider call sites can share the
/// same implementation without adding a new price authority.
pub use phoenix_provider_contracts::cost as canonical_cost;

pub use phoenix_agent_types::ai::thinking_levels::{
    clamp_thinking_level, get_supported_thinking_levels, models_are_equal, supports_thinking,
    thinking_level_from_str, thinking_level_map, EXTENDED_THINKING_LEVELS,
    SUPPORTED_THINKING_LEVELS,
};

use crate::types::{Model, Usage, UsageCost};

#[derive(Debug, Clone, Default)]
pub struct CostOverrides {
    pub cache_write: Option<f64>,
}

pub fn calculate_cost(model: &Model, usage: &mut Usage, overrides: Option<&CostOverrides>) {
    usage.cost = calculate_cost_values(model, usage, overrides);
}

#[must_use]
pub fn calculate_cost_values(
    model: &Model,
    usage: &Usage,
    overrides: Option<&CostOverrides>,
) -> UsageCost {
    // Thin wrapper: the arithmetic lives in CostMath, which preserves the
    // legacy per-component division order and the cache-write override.
    let canonical_overrides = overrides.map(|overrides| canonical_cost::CostOverrides {
        cache_write: overrides.cache_write,
    });
    let breakdown = CostMath::breakdown(
        CostInput::new(
            CostRates {
                input: model.cost.input.as_f64(),
                output: model.cost.output.as_f64(),
                cache_read: model.cost.cache_read.as_f64(),
                cache_write: model.cost.cache_write.as_f64(),
            },
            TokenCounts {
                input: usage.input,
                output: usage.output,
                cache_read: usage.cache_read,
                cache_write: usage.cache_write,
            },
        ),
        canonical_overrides.as_ref(),
    );
    UsageCost {
        input: JsNumber::from(breakdown.input.as_f64()),
        output: JsNumber::from(breakdown.output.as_f64()),
        cache_read: JsNumber::from(breakdown.cache_read.as_f64()),
        cache_write: JsNumber::from(breakdown.cache_write.as_f64()),
        total: JsNumber::from(breakdown.total.as_f64()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ModelCost, ModelInput, ModelThinkingLevel};
    use phoenix_agent_types::JsNumber;

    fn model(
        reasoning: bool,
        map: Option<std::collections::BTreeMap<ModelThinkingLevel, Option<String>>>,
    ) -> Model {
        Model {
            id: "m".into(),
            name: "m".into(),
            api: "openai-completions".into(),
            provider: "test".into(),
            base_url: "http://localhost".into(),
            reasoning,
            thinking_level_map: map,
            input: vec![ModelInput::Text],
            cost: ModelCost {
                input: JsNumber::from(0.0),
                output: JsNumber::from(0.0),
                cache_read: JsNumber::from(0.0),
                cache_write: JsNumber::from(0.0),
            },
            context_window: 128_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        }
    }

    #[test]
    fn computes_cost() {
        let model = Model {
            cost: ModelCost {
                input: JsNumber::from(10.0),
                output: JsNumber::from(50.0),
                cache_read: JsNumber::from(1.0),
                cache_write: JsNumber::from(12.5),
            },
            ..model(false, None)
        };
        let mut usage = Usage {
            input: 1_000_000,
            output: 100_000,
            cache_read: 10_000,
            cache_write: 20_000,
            ..Usage::default()
        };
        calculate_cost(&model, &mut usage, None);
        assert!((usage.cost.input.as_f64() - 10.0).abs() < 1e-9);
        assert!((usage.cost.output.as_f64() - 5.0).abs() < 1e-9);
        assert!((usage.cost.cache_read.as_f64() - 0.01).abs() < 1e-9);
        assert!((usage.cost.cache_write.as_f64() - 0.25).abs() < 1e-9);
        assert!((usage.cost.total.as_f64() - (10.0 + 5.0 + 0.01 + 0.25)).abs() < 1e-9);
    }

    #[test]
    fn thinking_helpers_stay_re_exported() {
        let m = model(false, None);
        assert_eq!(
            get_supported_thinking_levels(&m),
            vec![phoenix_agent_types::ai::ModelThinkingLevel::Off]
        );
        assert!(models_are_equal(Some(&m), Some(&m)));
    }
}
