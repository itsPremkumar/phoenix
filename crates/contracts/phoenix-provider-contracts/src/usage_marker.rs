//! Usage-reporting marker, without changing any existing field layout.
//!
//! The canonical [`Usage`] type stores counters as `Option<i32>`: *absent* is
//! naturally "the provider reported nothing", while an explicit `Some(0)` is a
//! genuine zero observation.  This module gives both canonical types the
//! `zero() / reported() / was_reported()` vocabulary from
//! `phoenix-agent-types::ai::Usage` (master plan §8.3) using that existing
//! distinction, so no struct gains a field and no existing call site changes.
//!
//! `LegacyUsage` mirrors the old u64 + `usageReported` wire shape so a future
//! bridge can convert losslessly between the two stacks.

use serde::{Deserialize, Serialize};

use crate::conversation::token_usage::{CostSource, ProviderUsage, Usage};
use crate::utils::counter_as_u64;

/// f64 stand-in for the legacy `JsNumber` cost fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyUsageCost {
    pub input: f64,
    pub output: f64,
    #[serde(rename = "cacheRead")]
    pub cache_read: f64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: f64,
    pub total: f64,
}

/// The pre-consolidation usage wire shape (`input`, `totalTokens`,
/// `usageReported`, ...). Kept here so `to_legacy_usage` / `from_legacy_usage`
/// can be implemented without a dependency on `phoenix-agent-types`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyUsage {
    pub input: u64,
    pub output: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
    #[serde(rename = "totalTokens")]
    pub total_tokens: u64,
    pub cost: LegacyUsageCost,
    #[serde(default)]
    pub usage_reported: bool,
}

/// Minimal legacy provider-usage wrapper (the full B-stack type carries more
/// metadata; only the fields needed for the marker bridge are reproduced).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyProviderUsage {
    pub model: String,
    pub usage: LegacyUsage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

impl LegacyUsage {
    /// An explicitly empty, *unreported* legacy usage.
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            total_tokens: 0,
            cost: LegacyUsageCost {
                input: 0.0,
                output: 0.0,
                cache_read: 0.0,
                cache_write: 0.0,
                total: 0.0,
            },
            usage_reported: false,
        }
    }

    /// Marks these counters as a genuine provider observation.
    #[must_use]
    pub fn reported(mut self) -> Self {
        self.usage_reported = true;
        self
    }

    #[must_use]
    pub const fn was_reported(&self) -> bool {
        self.usage_reported
    }
}

/// True when at least one canonical counter was actually observed.
#[must_use]
pub fn usage_has_any_field(usage: &Usage) -> bool {
    usage.input_tokens.is_some()
        || usage.output_tokens.is_some()
        || usage.total_tokens.is_some()
        || usage.cache_read_input_tokens.is_some()
        || usage.cache_write_input_tokens.is_some()
}

/// `total` when present, otherwise the sum of the reported parts (never a
/// fabricated non-zero from a single partial counter).
#[must_use]
pub fn reported_total_or_sum(usage: &Usage) -> Option<i32> {
    if usage.total_tokens.is_some() {
        return usage.total_tokens;
    }
    let parts = [
        usage.input_tokens,
        usage.output_tokens,
        usage.cache_read_input_tokens,
        usage.cache_write_input_tokens,
    ];
    if parts.iter().all(Option::is_some) {
        Some(
            parts
                .into_iter()
                .map(Option::unwrap_or_default)
                .fold(0_i32, i32::saturating_add),
        )
    } else {
        None
    }
}

fn clamp_to_u64(value: Option<i32>) -> u64 {
    counter_as_u64(value.unwrap_or(0))
}

fn clamp_to_i32(value: u64) -> Option<i32> {
    i32::try_from(value).ok()
}

impl Usage {
    /// An empty, unreported usage: every counter stays `None`.
    #[must_use]
    pub fn zero() -> Self {
        Self::default()
    }

    /// Converts absent counters into an explicit reported zero.
    ///
    /// Already-observed counters are left untouched. Call this only at a site
    /// that really decoded a provider usage object.
    #[must_use]
    pub fn reported(mut self) -> Self {
        if !usage_has_any_field(&self) {
            self.total_tokens = Some(0);
        }
        self
    }

    /// Whether the provider actually reported these counters (as opposed to
    /// the counters being absent placeholders).
    #[must_use]
    pub fn was_reported(&self) -> bool {
        usage_has_any_field(self)
    }

    /// Alias matching the legacy field name.
    #[must_use]
    pub fn usage_reported(&self) -> bool {
        self.was_reported()
    }

    /// The reported total, or the sum of fully observed components.
    #[must_use]
    pub fn reported_total(&self) -> Option<i32> {
        reported_total_or_sum(self)
    }

    /// Converts to the legacy u64 + `usageReported` wire shape.
    #[must_use]
    pub fn to_legacy_usage(self) -> LegacyUsage {
        let mut legacy = LegacyUsage {
            input: clamp_to_u64(self.input_tokens),
            output: clamp_to_u64(self.output_tokens),
            cache_read: clamp_to_u64(self.cache_read_input_tokens),
            cache_write: clamp_to_u64(self.cache_write_input_tokens),
            total_tokens: clamp_to_u64(self.total_tokens),
            cost: LegacyUsageCost::default(),
            usage_reported: self.was_reported(),
        };
        let any_component = legacy.input != 0
            || legacy.output != 0
            || legacy.cache_read != 0
            || legacy.cache_write != 0;
        if legacy.total_tokens == 0 && self.was_reported() && any_component {
            legacy.total_tokens = legacy
                .input
                .saturating_add(legacy.output)
                .saturating_add(legacy.cache_read)
                .saturating_add(legacy.cache_write);
        }
        legacy
    }

    /// Converts from the legacy u64 + `usageReported` wire shape.
    #[must_use]
    pub fn from_legacy_usage(legacy: &LegacyUsage) -> Self {
        let mut usage = Self {
            input_tokens: clamp_to_i32(legacy.input),
            output_tokens: clamp_to_i32(legacy.output),
            total_tokens: clamp_to_i32(legacy.total_tokens),
            cache_read_input_tokens: clamp_to_i32(legacy.cache_read),
            cache_write_input_tokens: clamp_to_i32(legacy.cache_write),
        };
        if !legacy.was_reported() {
            // An unreported legacy zero is an unknown quantity in canonical
            // terms: keep the counters absent rather than inventing a zero.
            usage = Self::zero();
        }
        usage
    }
}

impl ProviderUsage {
    /// An unreported provider usage with the conventional unknown model.
    #[must_use]
    pub fn zero() -> Self {
        Self::new("unknown".to_string(), Usage::zero())
    }

    /// Marks the embedded usage as a genuine provider observation.
    #[must_use]
    pub fn reported(mut self) -> Self {
        self.usage = self.usage.reported();
        self
    }

    #[must_use]
    pub fn was_reported(&self) -> bool {
        self.usage.was_reported()
    }

    /// Alias matching the legacy field name.
    #[must_use]
    pub fn usage_reported(&self) -> bool {
        self.was_reported()
    }

    /// Converts to the legacy provider-usage wire shape.
    #[must_use]
    pub fn to_legacy_usage(&self) -> LegacyProviderUsage {
        LegacyProviderUsage {
            model: self.model.clone(),
            usage: self.usage.to_legacy_usage(),
            cost: self.cost,
        }
    }

    /// Converts from the legacy provider-usage wire shape.
    #[must_use]
    pub fn from_legacy_usage(legacy: &LegacyProviderUsage) -> Self {
        let mut provider = Self::new(
            legacy.model.clone(),
            Usage::from_legacy_usage(&legacy.usage),
        );
        if let Some(cost) = legacy.cost {
            provider = provider.with_cost(cost, CostSource::Estimated);
        }
        provider
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn zero_is_unknown_not_measured_zero() {
        let usage = Usage::zero();
        assert_eq!(usage.input_tokens, None);
        assert!(!usage.was_reported());
        assert!(!usage.usage_reported());
    }

    #[test]
    fn an_explicit_zero_is_reported_and_distinct_from_absent() {
        let unreported = Usage::zero();
        let reported = Usage::zero().reported();
        assert_ne!(unreported, reported);
        assert_eq!(reported.total_tokens, Some(0));
        assert!(!unreported.was_reported());
        assert!(reported.was_reported());
    }

    #[test]
    fn any_present_counter_marks_the_usage_reported() {
        assert!(Usage::new(Some(10), None, None).was_reported());
        assert!(Usage::new(None, Some(4), None).was_reported());
        assert!(Usage::new(Some(10), Some(4), None).was_reported());
        assert_eq!(
            Usage::new(Some(10), Some(4), None).reported_total(),
            Some(14)
        );
        assert_eq!(Usage::new(Some(10), None, None).reported_total(), None);
    }

    #[test]
    fn legacy_roundtrip_preserves_counters_and_marker() {
        let reported = LegacyUsage {
            input: 1_000,
            output: 200,
            cache_read: 300,
            cache_write: 40,
            total_tokens: 1_540,
            cost: LegacyUsageCost::default(),
            usage_reported: true,
        };
        let canonical = Usage::from_legacy_usage(&reported);
        assert!(canonical.was_reported());
        assert_eq!(canonical.input_tokens, Some(1_000));
        assert_eq!(canonical.total_tokens, Some(1_540));
        assert_eq!(canonical.cache_read_input_tokens, Some(300));

        let back = canonical.to_legacy_usage();
        assert!(back.was_reported());
        assert_eq!(back.input, 1_000);
        assert_eq!(back.total_tokens, 1_540);
    }

    #[test]
    fn an_unreported_legacy_zero_maps_to_absent_canonical_counters() {
        let legacy = LegacyUsage::zero();
        let canonical = Usage::from_legacy_usage(&legacy);
        assert_eq!(canonical, Usage::zero());
        assert!(!canonical.was_reported());
    }

    #[test]
    fn legacy_serde_key_is_usage_reported() {
        let value = serde_json::to_value(LegacyUsage::zero().reported()).unwrap();
        assert_eq!(value.get("usageReported").unwrap(), &json!(true));
        let without_marker: LegacyUsage = serde_json::from_value(json!({
            "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0,
            "totalTokens": 0,
            "cost": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0}
        }))
        .unwrap();
        assert!(!without_marker.was_reported());
    }

    #[test]
    fn provider_usage_marker_follows_the_embedded_usage() {
        let provider = ProviderUsage::zero();
        assert!(!provider.was_reported());
        let provider = provider.reported();
        assert!(provider.was_reported());
        assert_eq!(provider.usage.total_tokens, Some(0));
        assert_eq!(provider.model, "unknown");
    }

    #[test]
    fn provider_usage_roundtrips_through_the_legacy_wrapper() {
        let provider = ProviderUsage::new(
            "gpt-5".to_string(),
            Usage::new(Some(100), Some(20), Some(160)).with_cache_tokens(Some(30), Some(10)),
        )
        .with_cost(0.005, CostSource::ProviderReported);
        let legacy = provider.to_legacy_usage();
        assert_eq!(legacy.model, "gpt-5");
        assert!(legacy.usage.was_reported());
        assert_eq!(legacy.usage.total_tokens, 160);

        let back = ProviderUsage::from_legacy_usage(&legacy);
        assert!(back.was_reported());
        assert_eq!(back.model, "gpt-5");
        assert_eq!(back.usage.input_tokens, Some(100));
        assert_eq!(back.usage.cache_read_input_tokens, Some(30));
        assert_eq!(back.cost, Some(0.005));
    }
}
