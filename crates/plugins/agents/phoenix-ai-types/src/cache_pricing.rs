// Byte-identical copies of the canonical anthropic cache-cost helpers in
// phoenix-provider-contracts::cost; re-exported so call sites and the
// public surface stay unchanged.
pub use phoenix_provider_contracts::cost::{
    get_anthropic_cache_costs, get_anthropic_cache_write_cost,
};

use crate::types::Model;

pub type AnthropicCacheDuration = &'static str;

pub const ANTHROPIC_CACHE_READ_COST_MULTIPLIER: f64 = 0.1;
pub const ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER: f64 = 1.25;
pub const ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER: f64 = 2.0;

pub type AnthropicCacheCreationUsage = phoenix_provider_contracts::cost::AnthropicCacheCreationUsage;

#[must_use]
pub fn has_standard_anthropic_cache_pricing(model: &Model) -> bool {
    let model_id = model.id.to_lowercase();
    let is_anthropic_model = model.provider == "anthropic"
        || model_id.starts_with("anthropic/")
        || model_id.starts_with("claude-");
    if !is_anthropic_model {
        return false;
    }
    let expected_cache_write_cost =
        model.cost.input.as_f64() * ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER;
    let tolerance = f64::EPSILON
        * (1.0f64)
            .max(model.cost.cache_write.as_f64())
            .max(expected_cache_write_cost);
    (model.cost.cache_write.as_f64() - expected_cache_write_cost).abs() <= tolerance
}

#[must_use]

#[must_use]

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blended_cache_write_cost() {
        let usage = AnthropicCacheCreationUsage {
            ephemeral_5m_input_tokens: 1000,
            ephemeral_1h_input_tokens: 3000,
        };
        let cost = get_anthropic_cache_write_cost(10.0, "5m", Some(&usage));
        assert!((cost - 18.125).abs() < 1e-9);
    }
}
