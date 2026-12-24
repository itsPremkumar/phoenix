//! Explicit scalar conversions required by the strict lint set.
//!
//! `u64 <-> f64` has no lossless or checked conversion in `std`, so the two
//! directions are isolated here with a documented contract instead of being
//! repeated as bare `as` casts across the crate.

/// Converts an integer count (tokens, micros, milliseconds) to `f64`.
///
/// This is deliberately lossy above 2^53. Callers use the result for rate
/// arithmetic or range checks and round back to an integer, where the relative
/// error is far below one unit of the result.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "std has no lossless u64 to f64 conversion; callers only use the result for rate arithmetic or range checks"
)]
pub(crate) fn count_as_f64(value: u64) -> f64 {
    value as f64
}

/// Rounds a finite, non-negative `f64` amount to `u64`.
///
/// Saturates at `u64::MAX`, exactly like the `as u64` cast it replaces, and
/// clamps negatives to zero first. Callers bound the value before calling.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "std has no checked f64 to u64 conversion; callers bound the value and saturation is the intended behavior"
)]
pub(crate) fn rounded_to_u64(value: f64) -> u64 {
    value.round().max(0.0) as u64
}
