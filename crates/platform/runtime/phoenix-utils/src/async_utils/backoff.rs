use std::time::Duration;

use rand::RngExt;

const INITIAL_DELAY_MS: u64 = 200;
const BACKOFF_FACTOR: f64 = 2.0;

#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::as_conversions,
    reason = "exponential backoff is float math; the duration is clamped positive and fits u64"
)]
pub fn backoff(attempt: u64) -> Duration {
    let exp = BACKOFF_FACTOR.powi(i32::try_from(attempt.saturating_sub(1)).unwrap_or(i32::MAX));
    let base = INITIAL_DELAY_MS as f64 * exp;
    let jitter = rand::rng().random_range(0.9..1.1);
    Duration::from_millis((base * jitter) as u64)
}
