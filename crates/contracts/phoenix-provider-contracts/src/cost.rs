//! Cost math primitives extracted from the A provider stack (master plan §8.3).
//!
//! Ports `phoenix-ai-types::models::calculate_cost_values`, the Anthropic
//! 5m/1h cache-write blend from `cache_pricing.rs`, and the BYOK/ `OpenRouter`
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

/// Converts a token count to `f64` for cost math.
///
/// `u32 -> f64` is exact, so the count is assembled from its two halves and
/// rounds once at the final addition - the same value a native 64-bit
/// integer-to-float conversion produces, without a precision-losing cast.
fn tokens_as_f64(tokens: u64) -> f64 {
    let high = f64::from(u32::try_from(tokens >> 32).unwrap_or(0));
    let low = f64::from(u32::try_from(tokens & u64::from(u32::MAX)).unwrap_or(0));
    high * 4_294_967_296.0 + low
}

/// Typed bundle handed to the canonical cost engine.
///
/// Overrides are resolved by [`CostMath::breakdown`], so callers pass the
/// catalog rates and the raw counters exactly as they were measured.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CostInput {
    pub rates: CostRates,
    pub tokens: TokenCounts,
}

impl CostInput {
    #[must_use]
    pub const fn new(rates: CostRates, tokens: TokenCounts) -> Self {
        Self { rates, tokens }
    }
}

/// The single arithmetic engine behind every cost wrapper in the workspace.
///
/// The methods below deliberately preserve the exact floating-point operation
/// order of the legacy callers (per-component division for the A-stack and
/// phoenix-core paths, summed token/rate products for canonical pricing), so
/// delegating to them is behavior-identical rather than merely equivalent.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CostMath;

impl CostMath {
    /// Single validity gate for untrusted cost values (audit R-03): finite
    /// and non-negative. `phoenix_core::price_usage` applies the same rule;
    /// the reported-cost wrappers delegate here so the two gates cannot
    /// drift apart again.
    #[must_use]
    pub fn sanitize(value: f64) -> Option<f64> {
        if value.is_finite() && value >= 0.0 {
            Some(value)
        } else {
            None
        }
    }

    /// One per-million rate applied to a token count.
    #[must_use]
    pub fn per_million(rate: f64, tokens: u64) -> f64 {
        rate / 1_000_000.0 * tokens_as_f64(tokens)
    }

    /// Full breakdown in the legacy component order (input, output, cache
    /// read, cache write). An override replaces only the cache-write rate.
    #[must_use]
    pub fn breakdown(input: CostInput, overrides: Option<&CostOverrides>) -> CostBreakdown {
        let rates = CostRates {
            cache_write: overrides
                .and_then(|overrides| overrides.cache_write)
                .unwrap_or(input.rates.cache_write),
            ..input.rates
        };
        let input_cost = Self::per_million(rates.input, input.tokens.input);
        let output_cost = Self::per_million(rates.output, input.tokens.output);
        let cache_read_cost = Self::per_million(rates.cache_read, input.tokens.cache_read);
        let cache_write_cost = Self::per_million(rates.cache_write, input.tokens.cache_write);
        CostBreakdown {
            input: input_cost.into(),
            output: output_cost.into(),
            cache_read: cache_read_cost.into(),
            cache_write: cache_write_cost.into(),
            total: (input_cost + output_cost + cache_read_cost + cache_write_cost).into(),
        }
    }

    /// Total in the phoenix-core order: fresh input, cached input, output.
    #[must_use]
    pub fn core_total(input: CostInput) -> f64 {
        Self::per_million(input.rates.input, input.tokens.input)
            + Self::per_million(input.rates.cache_read, input.tokens.cache_read)
            + Self::per_million(input.rates.output, input.tokens.output)
    }

    /// Canonical `estimate_cost` entry point used by the model registry.
    /// Same ordered math as [`Self::core_total`] (which phoenix-core calls
    /// directly); the alias keeps legacy `estimate_cost` call sites on the
    /// shared engine.
    #[must_use]
    pub fn estimate_cost(input: CostInput) -> f64 {
        Self::core_total(input)
    }

    /// Total in the canonical `Pricing::estimate_cost` order: sum the
    /// token/rate products first, then divide by one million. Cache tokens
    /// above the input count are clamped exactly as the legacy wrapper did.
    #[must_use]
    pub fn estimate_total(input: CostInput) -> f64 {
        let input_tokens = tokens_as_f64(input.tokens.input);
        let output_tokens = tokens_as_f64(input.tokens.output);
        let cache_read_tokens = tokens_as_f64(input.tokens.cache_read);
        let cache_write_tokens = tokens_as_f64(input.tokens.cache_write);
        let uncached_input_tokens =
            (input_tokens - cache_read_tokens - cache_write_tokens).max(0.0);
        (uncached_input_tokens * input.rates.input
            + cache_read_tokens * input.rates.cache_read
            + cache_write_tokens * input.rates.cache_write
            + output_tokens * input.rates.output)
            / 1_000_000.0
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
    CostMath::per_million(rate, tokens)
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
    CostMath::breakdown(CostInput::new(rates, tokens), overrides)
}

/// Alias preserving the source module's mutating helper name.
#[must_use]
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

/// Extracts a genuinely reported cost from an OpenRouter-style usage object.
///
/// BYOK upstream billing replaces the catalog estimate; the platform fee
/// (`cost`) is added on top of the upstream inference cost.
#[must_use]
pub fn reported_cost(raw_usage: &Value) -> Option<f64> {
    // Untrusted provider JSON (audit R-03): a positive-only filter admits
    // +inf, so every candidate passes the shared finite/non-negative gate.
    let credits = raw_usage
        .get("cost")
        .and_then(Value::as_f64)
        .and_then(CostMath::sanitize)
        .filter(|cost| *cost > 0.0);
    if raw_usage.get("is_byok").and_then(Value::as_bool) == Some(true) {
        let upstream = raw_usage
            .get("cost_details")
            .and_then(|details| details.get("upstream_inference_cost"))
            .and_then(Value::as_f64)
            .and_then(CostMath::sanitize)
            .filter(|upstream| *upstream > 0.0);
        return upstream
            .map(|upstream| upstream + credits.unwrap_or(0.0))
            .and_then(CostMath::sanitize);
    }
    credits
}

/// A breakdown whose every component is a finite value; `serde_json` refuses
/// to serialize NaN/Inf, so a non-finite component turns billing into a
/// request failure (audit R-03).
fn breakdown_is_finite(breakdown: &CostBreakdown) -> bool {
    [
        breakdown.input.as_f64(),
        breakdown.output.as_f64(),
        breakdown.cache_read.as_f64(),
        breakdown.cache_write.as_f64(),
        breakdown.total.as_f64(),
    ]
    .into_iter()
    .all(f64::is_finite)
}

/// Scales an estimated breakdown to a reported total (or apportions it by
/// token share when the estimate was zero).
#[must_use]
pub fn scale_to_reported_cost(
    breakdown: CostBreakdown,
    tokens: &TokenCounts,
    reported: f64,
) -> CostBreakdown {
    // A non-finite report must never poison the breakdown (audit R-03);
    // keep the estimate unchanged instead of writing Inf/NaN components.
    if CostMath::sanitize(reported).is_none() {
        return breakdown;
    }
    let estimated_total = breakdown.total.as_f64();
    if estimated_total > 0.0 {
        let scale = reported / estimated_total;
        if !scale.is_finite() {
            return breakdown;
        }
        let scaled = CostBreakdown {
            input: (breakdown.input.as_f64() * scale).into(),
            output: (breakdown.output.as_f64() * scale).into(),
            cache_read: (breakdown.cache_read.as_f64() * scale).into(),
            cache_write: (breakdown.cache_write.as_f64() * scale).into(),
            total: reported.into(),
        };
        if breakdown_is_finite(&scaled) {
            scaled
        } else {
            breakdown
        }
    } else {
        let total_tokens = tokens.total();
        let total_tokens_f64 = tokens_as_f64(total_tokens);
        if total_tokens > 0 {
            let apportioned = CostBreakdown {
                input: (reported * tokens_as_f64(tokens.input) / total_tokens_f64).into(),
                output: (reported * tokens_as_f64(tokens.output) / total_tokens_f64).into(),
                cache_read: (reported * tokens_as_f64(tokens.cache_read) / total_tokens_f64).into(),
                cache_write: (reported * tokens_as_f64(tokens.cache_write) / total_tokens_f64)
                    .into(),
                total: reported.into(),
            };
            if breakdown_is_finite(&apportioned) {
                apportioned
            } else {
                breakdown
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

    /// Audit R-03: non-finite reported costs must be rejected, never billed.
    #[test]
    fn reported_cost_rejects_non_finite_values() {
        assert_eq!(reported_cost(&json!({ "cost": f64::INFINITY })), None);
        assert_eq!(reported_cost(&json!({ "cost": -5.0 })), None);
        assert_eq!(reported_cost(&json!({ "cost": 1.5 })), Some(1.5));
        assert_eq!(
            reported_cost(&json!({
                "is_byok": true,
                "cost": 0.5,
                "cost_details": { "upstream_inference_cost": f64::INFINITY },
            })),
            None,
            "a non-finite upstream cost must not bill"
        );
    }

    /// Audit R-03: a scale that overflows (huge report against a tiny
    /// estimate) must keep the estimate, not write Inf/NaN components that
    /// `serde_json` refuses to serialize.
    #[test]
    fn scale_to_reported_cost_keeps_the_estimate_when_the_scale_is_not_finite() {
        let breakdown = calculate_cost_values(
            CostRates {
                input: 1e-300,
                output: 0.0,
                cache_read: 0.0,
                cache_write: 0.0,
            },
            TokenCounts {
                input: 1,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            },
            None,
        );
        let kept = scale_to_reported_cost(breakdown, &TokenCounts::default(), f64::MAX);
        assert_eq!(kept, breakdown, "a non-finite scale keeps the estimate");

        let kept = scale_to_reported_cost(breakdown, &TokenCounts::default(), f64::NAN);
        assert_eq!(kept, breakdown, "a NaN report keeps the estimate");
    }

    #[test]
    fn token_conversion_rounds_like_a_native_wide_conversion() {
        assert_eq!(tokens_as_f64(0), 0.0);
        assert_eq!(tokens_as_f64(u64::from(u32::MAX) + 1), 4_294_967_296.0);
        assert_eq!(tokens_as_f64((1 << 53) + 1), 9_007_199_254_740_992.0);
        assert_eq!(tokens_as_f64(u64::MAX), 18_446_744_073_709_551_616.0);
    }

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

    /// Parity corpus: each case is recomputed with the *legacy* expression of
    /// every wrapper and compared bit-for-bit with [`CostMath`]. This is the
    /// guard that keeps the A-stack, phoenix-core, canonical-pricing and
    /// registry wrappers behavior-identical while they delegate here.
    #[test]
    fn wrapper_corpus_matches_the_canonical_cost_math() {
        use crate::canonical::{Pricing, PricingTier};
        use crate::conversation::token_usage::Usage;

        struct Case {
            name: &'static str,
            rates: CostRates,
            tokens: TokenCounts,
            tier: Option<(u64, f64, f64, f64, f64)>,
        }

        let corpus = [
            Case {
                name: "chat",
                rates: CostRates {
                    input: 2.5,
                    output: 10.0,
                    cache_read: 1.25,
                    cache_write: 10.0,
                },
                tokens: TokenCounts {
                    input: 1_200,
                    output: 340,
                    cache_read: 0,
                    cache_write: 0,
                },
                tier: None,
            },
            Case {
                name: "cached input",
                rates: CostRates {
                    input: 3.0,
                    output: 15.0,
                    cache_read: 0.3,
                    cache_write: 3.75,
                },
                tokens: TokenCounts {
                    input: 10_000,
                    output: 1_000,
                    cache_read: 8_000,
                    cache_write: 500,
                },
                tier: None,
            },
            Case {
                name: "free model",
                rates: CostRates::default(),
                tokens: TokenCounts {
                    input: 9_999,
                    output: 9_999,
                    cache_read: 1,
                    cache_write: 1,
                },
                tier: None,
            },
            Case {
                name: "tiered",
                rates: CostRates {
                    input: 2.0,
                    output: 8.0,
                    cache_read: 1.0,
                    cache_write: 2.5,
                },
                tokens: TokenCounts {
                    input: 200_000,
                    output: 4_000,
                    cache_read: 10_000,
                    cache_write: 0,
                },
                tier: Some((100_000, 1.0, 4.0, 0.5, 1.25)),
            },
        ];

        let legacy_ai_rate = |rate: f64, tokens: u64| (rate / 1_000_000.0) * tokens_as_f64(tokens);

        for case in &corpus {
            let input = CostInput::new(case.rates, case.tokens);

            // 1. phoenix-ai-types::models::calculate_cost_values legacy math.
            let breakdown = CostMath::breakdown(input, None);
            assert_eq!(
                breakdown.input.as_f64(),
                legacy_ai_rate(case.rates.input, case.tokens.input),
                "{} input",
                case.name
            );
            assert_eq!(
                breakdown.output.as_f64(),
                legacy_ai_rate(case.rates.output, case.tokens.output),
                "{} output",
                case.name
            );
            assert_eq!(
                breakdown.cache_read.as_f64(),
                legacy_ai_rate(case.rates.cache_read, case.tokens.cache_read),
                "{} cache read",
                case.name
            );
            assert_eq!(
                breakdown.cache_write.as_f64(),
                legacy_ai_rate(case.rates.cache_write, case.tokens.cache_write),
                "{} cache write",
                case.name
            );
            assert_eq!(
                breakdown.total.as_f64(),
                breakdown.input.as_f64()
                    + breakdown.output.as_f64()
                    + breakdown.cache_read.as_f64()
                    + breakdown.cache_write.as_f64(),
                "{} total",
                case.name
            );
            assert_eq!(
                calculate_cost_values(case.rates, case.tokens, None),
                breakdown,
                "{} public wrapper",
                case.name
            );

            // 2. phoenix-core::cost::price_usage legacy math: cached input is
            //    split out of the input tokens and billed at the cache rate.
            let fresh = case.tokens.input.saturating_sub(case.tokens.cache_read);
            let legacy_core = (tokens_as_f64(fresh) / 1_000_000.0) * case.rates.input
                + (tokens_as_f64(case.tokens.cache_read) / 1_000_000.0) * case.rates.cache_read
                + (tokens_as_f64(case.tokens.output) / 1_000_000.0) * case.rates.output;
            assert_eq!(
                CostMath::core_total(CostInput::new(
                    case.rates,
                    TokenCounts {
                        input: fresh,
                        output: case.tokens.output,
                        cache_read: case.tokens.cache_read,
                        cache_write: 0,
                    }
                )),
                legacy_core,
                "{} core price",
                case.name
            );

            // 3. phoenix-models::registry::estimate_cost legacy math (the
            //    saturating subtraction lives in the caller, not CostMath).
            let legacy_registry = (tokens_as_f64(fresh) / 1_000_000.0) * case.rates.input
                + (tokens_as_f64(case.tokens.cache_read) / 1_000_000.0) * case.rates.cache_read
                + (tokens_as_f64(case.tokens.output) / 1_000_000.0) * case.rates.output;
            assert_eq!(
                CostMath::core_total(CostInput::new(
                    case.rates,
                    TokenCounts {
                        input: fresh,
                        output: case.tokens.output,
                        cache_read: case.tokens.cache_read,
                        cache_write: case.tokens.cache_write,
                    }
                )),
                legacy_registry,
                "{} registry price",
                case.name
            );
            assert_eq!(legacy_registry, legacy_core, "{} registry price", case.name);

            // 4. canonical Pricing::estimate_cost: tier resolution + summed
            //    token/rate products, with cache tokens clamped to input.
            let (input_price, output_price, cache_read_price, cache_write_price) = match case
                .tier
                .filter(|(threshold, ..)| case.tokens.input > *threshold)
            {
                Some((_, input, output, cache_read, cache_write)) => {
                    (input, output, cache_read, cache_write)
                }
                None => (
                    case.rates.input,
                    case.rates.output,
                    case.rates.cache_read,
                    case.rates.cache_write,
                ),
            };
            let pricing = Pricing {
                input: Some(case.rates.input),
                output: Some(case.rates.output),
                cache_read: Some(case.rates.cache_read),
                cache_write: Some(case.rates.cache_write),
                tiers: case
                    .tier
                    .map(|(above, input, output, cache_read, cache_write)| {
                        vec![PricingTier {
                            above_input_tokens: above,
                            input: Some(input),
                            output: Some(output),
                            cache_read: Some(cache_read),
                            cache_write: Some(cache_write),
                        }]
                    })
                    .unwrap_or_default(),
            };
            let usage = Usage::new(
                Some(case.tokens.input as i32),
                Some(case.tokens.output as i32),
                None,
            )
            .with_cache_tokens(
                Some(case.tokens.cache_read as i32),
                Some(case.tokens.cache_write as i32),
            );
            let input_tokens = tokens_as_f64(case.tokens.input);
            let output_tokens = tokens_as_f64(case.tokens.output);
            let cache_read_tokens = tokens_as_f64(case.tokens.cache_read);
            let cache_write_tokens = tokens_as_f64(case.tokens.cache_write);
            let uncached_input_tokens =
                (input_tokens - cache_read_tokens - cache_write_tokens).max(0.0);
            let legacy_canonical = (uncached_input_tokens * input_price
                + cache_read_tokens * cache_read_price
                + cache_write_tokens * cache_write_price
                + output_tokens * output_price)
                / 1_000_000.0;
            assert_eq!(
                CostMath::estimate_total(CostInput::new(
                    CostRates {
                        input: input_price,
                        output: output_price,
                        cache_read: cache_read_price,
                        cache_write: cache_write_price,
                    },
                    case.tokens,
                )),
                legacy_canonical,
                "{} canonical estimate",
                case.name
            );
            assert_eq!(
                pricing.estimate_cost(&usage),
                Some(legacy_canonical),
                "{} canonical wrapper",
                case.name
            );
        }
    }
}
