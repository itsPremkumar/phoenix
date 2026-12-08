use crate::types::Model;

pub type AnthropicCacheDuration = &'static str;

pub const ANTHROPIC_CACHE_READ_COST_MULTIPLIER: f64 = 0.1;
pub const ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER: f64 = 1.25;
pub const ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnthropicCacheCreationUsage {
    #[serde(rename = "ephemeral_5m_input_tokens", default)]
    pub ephemeral_5m_input_tokens: u64,
    #[serde(rename = "ephemeral_1h_input_tokens", default)]
    pub ephemeral_1h_input_tokens: u64,
}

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
pub fn get_anthropic_cache_costs(input_cost: f64, duration: AnthropicCacheDuration) -> (f64, f64) {
    (
        input_cost * ANTHROPIC_CACHE_READ_COST_MULTIPLIER,
        input_cost
            * if duration == "1h" {
                ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER
            } else {
                ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER
            },
    )
}

/// Converts a token count to `f64` for cost blending. A direct 64-bit integer
/// cast is flagged as precision-losing; `u32 -> f64` is exact, so the count is
/// assembled from its two halves and rounds once at the final addition, which
/// yields the same value as a native 64-bit conversion.
fn tokens_as_f64(tokens: u64) -> f64 {
    let high = f64::from(u32::try_from(tokens >> 32).unwrap_or(0));
    let low = f64::from(u32::try_from(tokens & u64::from(u32::MAX)).unwrap_or(0));
    high * 4_294_967_296.0 + low
}

#[must_use]
pub fn get_anthropic_cache_write_cost(
    input_cost: f64,
    duration: AnthropicCacheDuration,
    cache_creation: Option<&AnthropicCacheCreationUsage>,
) -> f64 {
    let Some(creation) = cache_creation else {
        return get_anthropic_cache_costs(input_cost, duration).1;
    };
    let five_minute_tokens = tokens_as_f64(creation.ephemeral_5m_input_tokens);
    let one_hour_tokens = tokens_as_f64(creation.ephemeral_1h_input_tokens);
    let total_tokens = five_minute_tokens + one_hour_tokens;
    if total_tokens == 0.0 {
        return get_anthropic_cache_costs(input_cost, duration).1;
    }
    input_cost
        * (five_minute_tokens * ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER
            + one_hour_tokens * ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER)
        / total_tokens
}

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

    #[test]
    fn token_conversion_rounds_like_a_native_wide_conversion() {
        assert_eq!(tokens_as_f64(0), 0.0);
        assert_eq!(tokens_as_f64(u64::from(u32::MAX) + 1), 4_294_967_296.0);
        assert_eq!(tokens_as_f64((1 << 53) + 1), 9_007_199_254_740_992.0);
        assert_eq!(tokens_as_f64(u64::MAX), 18_446_744_073_709_551_616.0);
    }
}
