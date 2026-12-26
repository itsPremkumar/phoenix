//! Thin adapters from the legacy A-stack JSON/u64 usage shape onto the canonical
//! helpers in `phoenix_provider_contracts::usage_marker`.
//!
//! DEPRECATED (W3, master plan §8.3): this module is a compatibility bridge for
//! the legacy `phoenix-agent-ai` provider stack. New code should use
//! `phoenix_provider_contracts::usage_marker::{usage_has_any_field,
//! reported_total_or_sum}` with the canonical `Usage` type directly. The legacy
//! parsers read raw JSON counters as `u64`, so they cannot call those helpers
//! without a conversion; that conversion lives here and nowhere else.
//!
//! No Cargo.toml change is needed for this bridge: `phoenix-provider-types`
//! (already a dependency) re-exports the canonical `Usage`, whose inherent
//! `was_reported()` / `reported_total()` methods *are* the shared helpers.
//! Provider-specific field lists stay at the call sites — only the "is any
//! field present?" and "reported total or component sum?" decisions are shared.

use phoenix_provider_types::conversation::token_usage::Usage as CanonicalUsage;
use serde_json::Value;

// `i32::MAX` widened to `u64`; written out because `From` is not usable in a
// const context and a cast would be a silent conversion.
const I32_MAX_U64: u64 = 2_147_483_647;

/// Maps a provider's JSON field list onto the five canonical counters (by
/// position) and asks the canonical `usage_has_any_field` through
/// `CanonicalUsage::was_reported`. Extra provider fields beyond the fifth are
/// deliberately ignored; callers that need more keep their own list.
fn canonical_from_fields(usage: &Value, fields: &[&str]) -> CanonicalUsage {
    let counter = |index: usize| {
        fields
            .get(index)
            .and_then(|name| usage.get(*name))
            .map(|value| {
                let raw = value.as_u64().unwrap_or(0);
                // Presence is what matters for the guard; saturate rather than
                // turn a huge observation into an absent one.
                i32::try_from(raw).unwrap_or(i32::MAX)
            })
    };
    CanonicalUsage {
        input_tokens: counter(0),
        output_tokens: counter(1),
        total_tokens: counter(2),
        cache_read_input_tokens: counter(3),
        cache_write_input_tokens: counter(4),
    }
}

/// A usage object with none of `fields` is an absent observation, not a
/// measured zero-token response. Each provider passes its own field list so
/// provider-specific vocabularies and start-vs-delta semantics are unchanged.
#[must_use]
pub fn usage_has_any_field(usage: &Value, fields: &[&str]) -> bool {
    usage.is_object() && canonical_from_fields(usage, fields).was_reported()
}

/// The reported total when present (including an explicit zero), otherwise the
/// saturating sum of the component counters. Absent components contribute zero:
/// Bedrock, for example, deliberately passes `None` for its cache counters
/// because its fallback only folds input and output.
///
/// The decision is delegated to the canonical `reported_total_or_sum` through
/// `CanonicalUsage::reported_total`. Counters above `i32::MAX`, or a sum that
/// exceeds it, take an exact `u64` path so legacy output stays byte-identical.
#[must_use]
pub fn reported_total_or_sum(
    reported: Option<u64>,
    input: Option<u64>,
    output: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
) -> Option<u64> {
    let parts = [
        input.unwrap_or(0),
        output.unwrap_or(0),
        cache_read.unwrap_or(0),
        cache_write.unwrap_or(0),
    ];
    let parts_sum = parts
        .iter()
        .fold(0_u64, |acc, value| acc.saturating_add(*value));
    if reported.is_some_and(|value| value > I32_MAX_U64) || parts_sum > I32_MAX_U64 {
        if let Some(reported) = reported {
            return Some(reported);
        }
        return Some(parts_sum);
    }

    let to_i32 = |value: u64| i32::try_from(value).ok();
    let canonical = CanonicalUsage {
        input_tokens: to_i32(parts[0]),
        output_tokens: to_i32(parts[1]),
        total_tokens: reported.and_then(to_i32),
        cache_read_input_tokens: to_i32(parts[2]),
        cache_write_input_tokens: to_i32(parts[3]),
    };
    canonical
        .reported_total()
        .and_then(|value| u64::try_from(value).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const COMPLETION_FIELDS: &[&str] = &["prompt_tokens", "completion_tokens", "total_tokens"];
    const RESPONSES_FIELDS: &[&str] = &["input_tokens", "output_tokens", "total_tokens"];
    const GOOGLE_FIELDS: &[&str] = &[
        "promptTokenCount",
        "candidatesTokenCount",
        "thoughtsTokenCount",
        "totalTokenCount",
    ];
    const MISTRAL_FIELDS: &[&str] = &["prompt_tokens", "completion_tokens", "total_tokens"];
    const BEDROCK_FIELDS: &[&str] = &[
        "inputTokens",
        "outputTokens",
        "cacheReadInputTokens",
        "cacheWriteInputTokens",
        "totalTokens",
    ];

    // Legacy guard expressions, reproduced verbatim, as the characterization
    // oracle for the shared helper.
    fn legacy_guard(usage: &Value, fields: &[&str]) -> bool {
        usage.is_object() && fields.iter().any(|field| usage.get(*field).is_some())
    }

    #[test]
    fn guard_helper_matches_the_legacy_provider_filters() {
        let samples = [
            json!({}),
            json!({"unrecognized": 7}),
            Value::Null,
            json!([]),
            json!({"total_tokens": 12}),
            json!({"prompt_tokens": 3, "completion_tokens": 4}),
            json!({"input_tokens": 1}),
            json!({"totalTokenCount": 0}),
            json!({"outputTokens": 2}),
            json!({"cacheReadInputTokens": 3}),
            json!({"total_tokens": null}),
        ];
        for value in &samples {
            for fields in [
                COMPLETION_FIELDS,
                RESPONSES_FIELDS,
                GOOGLE_FIELDS,
                BEDROCK_FIELDS,
            ] {
                assert_eq!(
                    usage_has_any_field(value, fields),
                    legacy_guard(value, fields),
                    "guard parity on {value} with {fields:?}"
                );
            }
            // Mistral's *old* guard omitted `total_tokens`; compare on the old
            // vocabulary only. The added field is covered by a regression test
            // in mistral/stream.rs.
            assert_eq!(
                usage_has_any_field(value, &COMPLETION_FIELDS[..2]),
                legacy_guard(value, &COMPLETION_FIELDS[..2]),
                "mistral guard on {value}"
            );
        }
    }

    #[test]
    fn explicit_zero_fields_still_count_as_reported() {
        assert!(usage_has_any_field(
            &json!({"total_tokens": 0}),
            COMPLETION_FIELDS
        ));
        assert!(usage_has_any_field(
            &json!({"totalTokenCount": 0}),
            GOOGLE_FIELDS
        ));
        assert!(usage_has_any_field(
            &json!({"totalTokens": 0}),
            BEDROCK_FIELDS
        ));
        assert!(usage_has_any_field(
            &json!({"total_tokens": 0}),
            MISTRAL_FIELDS
        ));
        assert!(!usage_has_any_field(
            &json!({"unrecognized": 0}),
            BEDROCK_FIELDS
        ));
    }

    #[test]
    fn total_helper_preserves_an_explicit_reported_zero() {
        assert_eq!(
            reported_total_or_sum(Some(0), Some(10), Some(5), None, None),
            Some(0)
        );
        assert_eq!(
            reported_total_or_sum(Some(99), Some(10), Some(5), None, None),
            Some(99)
        );
    }

    #[test]
    fn total_helper_sums_present_parts_and_treats_absent_parts_as_zero() {
        assert_eq!(
            reported_total_or_sum(None, Some(10), Some(5), Some(3), Some(0)),
            Some(18)
        );
        // Bedrock's call site passes no cache counters at all.
        assert_eq!(
            reported_total_or_sum(None, Some(10), Some(5), None, None),
            Some(15)
        );
        assert_eq!(reported_total_or_sum(None, None, None, None, None), Some(0));
    }

    #[test]
    fn gt_zero_call_sites_match_the_legacy_parser_expressions() {
        // Google/Mistral/Bedrock filter a non-positive reported total before
        // delegating, so the helper's explicit-zero decision is neutralised.
        for reported in [0, 7] {
            for input in [0, 10] {
                for output in [0, 5] {
                    let filtered = (reported > 0).then_some(reported);
                    assert_eq!(
                        reported_total_or_sum(
                            filtered,
                            Some(input),
                            Some(output),
                            Some(0),
                            Some(0)
                        )
                        .unwrap_or(0),
                        if reported > 0 {
                            reported
                        } else {
                            input.saturating_add(output)
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn huge_counters_keep_the_exact_u64_total() {
        let huge = u64::try_from(i32::MAX).unwrap_or(0) + 7_000_000_000;
        assert_eq!(
            reported_total_or_sum(None, Some(huge), Some(3), None, None),
            Some(huge + 3)
        );
        assert_eq!(
            reported_total_or_sum(Some(huge), Some(1), Some(2), None, None),
            Some(huge)
        );
        // Individually i32-safe parts can still overflow an i32 total.
        let part = 1_000_000_000_u64;
        assert_eq!(
            reported_total_or_sum(None, Some(part), Some(part), Some(part), Some(part)),
            Some(4_000_000_000)
        );
        // A counter too big for the canonical Option<i32> still marks presence.
        let usage = json!({"inputTokens": huge});
        assert!(usage_has_any_field(&usage, &["inputTokens"]));
    }
}
