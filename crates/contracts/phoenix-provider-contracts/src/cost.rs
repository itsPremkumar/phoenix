//! Cost math primitives extracted from the A provider stack (master plan §8.3).
//!
//! Ports `phoenix-ai-types::models::calculate_cost_values`, the Anthropic
//! 5m/1h cache-write blend from `cache_pricing.rs`, and the BYOK/ OpenRouter
//! reported-cost scaling from `openai_completions::convert.rs`.  Plain f64 plus
//! a local `JsNumber` newtype keeps this dependency-free beyond `serde`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ANTHROPIC_CACHE_READ_COST_MULTIPLIER: f64 = 0.1;
pub const ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER: f64 = 1.25;
pub const ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER: f64 = 2.0;

/// Local equivalent of `phoenix_agent_types::JsNumber`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JsNumber(pub f64);

impl JsNumber {
    #[must_use]
    pub const fn as_f64(self) -> f64 {
        self.0
    }
}

impl From<f64> for JsNumber {
    fn from(value: f64) -> Self {
        Self(value)
    }
}

impl From<JsNumber> for f64 {
    fn from(value: JsNumber) -> Self {
        value.0
    }
}

/// Rates are expressed **per one million tokens**, as in model catalogs.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CostRates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

/// Token counters used by the cost math.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenCounts {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenCounts {
    #[must_use]
    pub fn total(self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }
}

/// The cost of each component and the total, as JS-compatible numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostBreakdown {
    pub input: JsNumber,
    pub output: JsNumber,
    #[serde(rename = "cacheRead")]
    pub cache_read: JsNumber,
    #[serde(rename = "cacheWrite")]
    pub cache_write: JsNumber,
    pub total: JsNumber,
}

/// One per-million rate applied to a token count.
#[must_use]
pub fn per_million(rate: f64, tokens: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let tokens = tokens as f64;
    rate / 1_000_000.0 * tokens
}

/// Optional per-model cache-write override (the A provider's `CostOverrides`).
#[derive(Debug, Clone, Copy, Default)]
pub struct CostOverrides {
    pub cache_write: Option<f64>,
}

/// Calculates the full breakdown from catalog rates and token counters.
#[must_use]
pub fn calculate_cost_values(
    rates: CostRates,
    tokens: TokenCounts,
    overrides: Option<&CostOverrides>,
) -> CostBreakdown {
    let cache_write_rate = overrides
        .and_then(|overrides| overrides.cache_write)
        .unwrap_or(rates.cache_write);
    let input = per_million(rates.input, tokens.input);
    let output = per_million(rates.output, tokens.output);
    let cache_read = per_million(rates.cache_read, tokens.cache_read);
    let cache_write = per_million(cache_write_rate, tokens.cache_write);
    CostBreakdown {
        input: input.into(),
        output: output.into(),
        cache_read: cache_read.into(),
        cache_write: cache_write.into(),
        total: (input + output + cache_read + cache_write).into(),
    }
}

/// Alias preserving the source module's mutating helper name.
pub fn calculate_cost(
    rates: CostRates,
    tokens: TokenCounts,
    overrides: Option<&CostOverrides>,
) -> CostBreakdown {
    calculate_cost_values(rates, tokens, overrides)
}

pub type AnthropicCacheDuration = &'static str;

/// Anthropic's `cache_creation` breakdown from a provider usage payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct AnthropicCacheCreationUsage {
    #[serde(rename = "ephemeral_5m_input_tokens", default)]
    pub ephemeral_5m_input_tokens: u64,
    #[serde(rename = "ephemeral_1h_input_tokens", default)]
    pub ephemeral_1h_input_tokens: u64,
}

/// True when a model's cache-write rate matches Anthropic's standard 5m rate.
#[must_use]
pub fn has_standard_anthropic_cache_pricing(
    provider: &str,
    model_id: &str,
    input_cost: f64,
    cache_write_cost: f64,
) -> bool {
    let id = model_id.to_lowercase();
    let is_anthropic =
        provider == "anthropic" || id.starts_with("anthropic/") || id.starts_with("claude-");
    if !is_anthropic {
        return false;
    }
    let expected = input_cost * ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER;
    let tolerance = f64::EPSILON * 1.0f64.max(cache_write_cost).max(expected);
    (cache_write_cost - expected).abs() <= tolerance
}

/// `(cache_read, cache_write)` multipliers for an Anthropic cache duration.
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

/// Blends 5m and 1h cache-creation tokens into one effective write cost.
#[must_use]
pub fn get_anthropic_cache_write_cost(
    input_cost: f64,
    duration: AnthropicCacheDuration,
    cache_creation: Option<&AnthropicCacheCreationUsage>,
) -> f64 {
    let Some(creation) = cache_creation else {
        return get_anthropic_cache_costs(input_cost, duration).1;
    };
    #[allow(clippy::cast_precision_loss)]
    let five_minute_tokens = creation.ephemeral_5m_input_tokens as f64;
    #[allow(clippy::cast_precision_loss)]
    let one_hour_tokens = creation.ephemeral_1h_input_tokens as f64;
    let total_tokens = five_minute_tokens + one_hour_tokens;
    if total_tokens == 0.0 {
        return get_anthropic_cache_costs(input_cost, duration).1;
    }
    input_cost
        * (five_minute_tokens * ANTHROPIC_FIVE_MINUTE_CACHE_WRITE_COST_MULTIPLIER
            + one_hour_tokens * ANTHROPIC_ONE_HOUR_CACHE_WRITE_COST_MULTIPLIER)
        / total_tokens
}

/// Extracts a genuinely reported cost from an OpenRouter-style usage object.
///
/// BYOK upstream billing replaces the catalog estimate; the platform fee
/// (`cost`) is added on top of the upstream inference cost.
#[must_use]
pub fn reported_cost(raw_usage: &Value) -> Option<f64> {
    let credits = raw_usage
        .get("cost")
        .and_then(Value::as_f64)
        .filter(|cost| *cost > 0.0);
    if raw_usage.get("is_byok").and_then(Value::as_bool) == Some(true) {
        let upstream = raw_usage
            .get("cost_details")
            .and_then(|details| details.get("upstream_inference_cost"))
            .and_then(Value::as_f64);
        return upstream
            .filter(|upstream| *upstream > 0.0)
            .map(|upstream| upstream + credits.unwrap_or(0.0));
    }
    credits
}

/// Scales an estimated breakdown to a reported total (or apportions it by
/// token share when the estimate was zero).
#[must_use]
pub fn scale_to_reported_cost(
    breakdown: CostBreakdown,
    tokens: &TokenCounts,
    reported: f64,
) -> CostBreakdown {
    let estimated_total = breakdown.total.as_f64();
    if estimated_total > 0.0 {
        let scale = reported / estimated_total;
        CostBreakdown {
            input: (breakdown.input.as_f64() * scale).into(),
            output: (breakdown.output.as_f64() * scale).into(),
            cache_read: (breakdown.cache_read.as_f64() * scale).into(),
            cache_write: (breakdown.cache_write.as_f64() * scale).into(),
            total: reported.into(),
        }
    } else {
        let total_tokens = tokens.total();
        #[allow(clippy::cast_precision_loss)]
        let total_tokens_f64 = total_tokens as f64;
        if total_tokens > 0 {
            CostBreakdown {
                input: (reported * tokens.input as f64 / total_tokens_f64).into(),
                output: (reported * tokens.output as f64 / total_tokens_f64).into(),
                cache_read: (reported * tokens.cache_read as f64 / total_tokens_f64).into(),
                cache_write: (reported * tokens.cache_write as f64 / total_tokens_f64).into(),
                total: reported.into(),
            }
        } else {
            CostBreakdown {
                total: reported.into(),
                ..breakdown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn computes_per_million_cost() {
        let breakdown = calculate_cost_values(
            CostRates {
                input: 10.0,
                output: 50.0,
                cache_read: 1.0,
                cache_write: 12.5,
            },
            TokenCounts {
                input: 1_000_000,
                output: 100_000,
                cache_read: 10_000,
                cache_write: 20_000,
            },
            None,
        );
        assert!((breakdown.input.as_f64() - 10.0).abs() < 1e-9);
        assert!((breakdown.output.as_f64() - 5.0).abs() < 1e-9);
        assert!((breakdown.cache_read.as_f64() - 0.01).abs() < 1e-9);
        assert!((breakdown.cache_write.as_f64() - 0.25).abs() < 1e-9);
        assert!((breakdown.total.as_f64() - 15.26).abs() < 1e-9);
    }

    #[test]
    fn cache_write_override_replaces_the_catalog_rate() {
        let breakdown = calculate_cost_values(
            CostRates {
                cache_write: 12.5,
                ..CostRates::default()
            },
            TokenCounts {
                cache_write: 1_000_000,
                ..TokenCounts::default()
            },
            Some(&CostOverrides {
                cache_write: Some(2.0),
            }),
        );
        assert!((breakdown.cache_write.as_f64() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn blends_five_minute_and_one_hour_cache_creation() {
        let creation = AnthropicCacheCreationUsage {
            ephemeral_5m_input_tokens: 1_000,
            ephemeral_1h_input_tokens: 3_000,
        };
        let cost = get_anthropic_cache_write_cost(10.0, "5m", Some(&creation));
        assert!((cost - 18.125).abs() < 1e-9);
        let (read, write) = get_anthropic_cache_costs(10.0, "1h");
        assert!((read - 1.0).abs() < 1e-9);
        assert!((write - 20.0).abs() < 1e-9);
        assert_eq!(
            get_anthropic_cache_write_cost(10.0, "5m", None),
            get_anthropic_cache_costs(10.0, "5m").1
        );
        assert_eq!(
            get_anthropic_cache_write_cost(
                10.0,
                "5m",
                Some(&AnthropicCacheCreationUsage::default())
            ),
            get_anthropic_cache_costs(10.0, "5m").1
        );
    }

    #[test]
    fn recognizes_standard_anthropic_cache_pricing() {
        assert!(has_standard_anthropic_cache_pricing(
            "anthropic",
            "claude-opus-5",
            10.0,
            12.5
        ));
        assert!(!has_standard_anthropic_cache_pricing(
            "openrouter",
            "claude-opus-5",
            10.0,
            12.5
        ));
        assert!(!has_standard_anthropic_cache_pricing(
            "anthropic",
            "claude-opus-5",
            10.0,
            20.0
        ));
    }

    #[test]
    fn reported_cost_ignores_zero_and_non_byok_details() {
        assert_eq!(reported_cost(&json!({"cost": 0.0})), None);
        assert_eq!(reported_cost(&json!({"cost": 0.07})), Some(0.07));
        assert_eq!(
            reported_cost(&json!({"cost": 0.003, "is_byok": true})),
            None
        );
    }

    #[test]
    fn byok_upstream_bill_replaces_the_estimate_and_adds_the_fee() {
        let raw = json!({
            "cost": 0.003,
            "is_byok": true,
            "cost_details": {"upstream_inference_cost": 0.2}
        });
        assert_eq!(reported_cost(&raw), Some(0.203));

        let tokens = TokenCounts {
            input: 50_000,
            output: 50_000,
            ..TokenCounts::default()
        };
        let estimate = calculate_cost_values(
            CostRates {
                input: 0.5,
                output: 0.5,
                ..CostRates::default()
            },
            tokens,
            None,
        );
        assert!((estimate.total.as_f64() - 0.05).abs() < 1e-9);
        let scaled = scale_to_reported_cost(estimate, &tokens, reported_cost(&raw).unwrap());
        assert!((scaled.input.as_f64() - 0.1015).abs() < 1e-9);
        assert!((scaled.output.as_f64() - 0.1015).abs() < 1e-9);
        assert!((scaled.total.as_f64() - 0.203).abs() < 1e-9);
    }

    #[test]
    fn zero_estimate_apportions_by_token_share() {
        let estimate = CostBreakdown::default();
        let tokens = TokenCounts {
            input: 100,
            output: 300,
            ..TokenCounts::default()
        };
        let scaled = scale_to_reported_cost(estimate, &tokens, 0.4);
        assert!((scaled.input.as_f64() - 0.1).abs() < 1e-9);
        assert!((scaled.output.as_f64() - 0.3).abs() < 1e-9);
        assert!((scaled.total.as_f64() - 0.4).abs() < 1e-9);
    }
}
