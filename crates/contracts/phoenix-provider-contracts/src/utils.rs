use unicode_normalization::UnicodeNormalization;

/// Converts a `u64` to `f64` exactly.
///
/// `u32 -> f64` is exact, so the value is assembled from its two 32-bit halves
/// and rounds once at the final addition: the same value a native 64-bit
/// integer-to-float conversion produces, without the precision-losing cast.
#[must_use]
pub(crate) fn u64_as_f64(value: u64) -> f64 {
    let high = f64::from(u32::try_from(value >> 32).unwrap_or(0));
    let low = f64::from(u32::try_from(value & u64::from(u32::MAX)).unwrap_or(0));
    high * 4_294_967_296.0 + low
}

/// Widens a signed provider counter to `u64`, clamping negatives to zero.
///
/// `i32 -> u32` is checked and `u32 -> u64` is infallible; `max(0)` already
/// guarantees the checked step succeeds, so the fallback is unreachable.
#[must_use]
pub(crate) fn counter_as_u64(value: i32) -> u64 {
    u32::try_from(value.max(0)).map_or(0, u64::from)
}

fn is_in_unicode_tag_range(c: char) -> bool {
    matches!(c, '\u{E0000}'..='\u{E007F}')
}

#[must_use]
pub fn sanitize_unicode_tags(text: &str) -> String {
    let normalized: String = text.nfc().collect();
    strip_unicode_tags(&normalized)
}

#[must_use]
pub fn strip_unicode_tags(text: &str) -> String {
    text.chars()
        .filter(|&c| !is_in_unicode_tag_range(c))
        .collect()
}

#[must_use]
pub fn get_model(data: &serde_json::Value) -> String {
    if let Some(model) = data.get("model") {
        if let Some(model_str) = model.as_str() {
            model_str.to_string()
        } else {
            "Unknown".to_string()
        }
    } else {
        "Unknown".to_string()
    }
}
