use std::time::Duration;

use rand::{Rng, RngExt};

const NANOS_PER_MILLISECOND: u128 = 1_000_000;
const U32_RADIX_AS_F64: f64 = 4_294_967_296.0;

/// Converts millisecond bounds through two exact `u32` terms for floating-point growth math.
fn u64_as_f64(value: u64) -> f64 {
    let upper = u32::try_from(value >> 32).unwrap_or(u32::MAX);
    let lower = u32::try_from(value & u64::from(u32::MAX)).unwrap_or(u32::MAX);
    f64::from(upper) * U32_RADIX_AS_F64 + f64::from(lower)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackoffPolicy {
    pub base_ms: u64,
    pub max_ms: u64,
    pub multiplier: f64,
    /// Fraction of the delay ceiling available for downward jitter.
    pub jitter: f64,
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self {
            base_ms: 1_000,
            max_ms: 60_000,
            multiplier: 2.0,
            jitter: 0.5,
        }
    }
}

impl BackoffPolicy {
    pub fn new(base_ms: u64, max_ms: u64, multiplier: f64, jitter: f64) -> Self {
        Self {
            base_ms: base_ms.max(1),
            max_ms: max_ms.max(1),
            multiplier: if multiplier.is_finite() {
                multiplier.clamp(1.0, 10.0)
            } else {
                1.0
            },
            jitter: if jitter.is_finite() {
                jitter.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }

    pub fn from_config(config: &phoenix_config::ServiceConfig) -> Self {
        Self::new(
            config.backoff_base_ms,
            config.backoff_max_ms,
            config.backoff_multiplier,
            config.backoff_jitter,
        )
    }

    pub fn ceiling_for(&self, attempt: u32) -> Duration {
        let exponent = f64::from(attempt.saturating_sub(1));
        let multiplier = if self.multiplier.is_finite() {
            self.multiplier.clamp(1.0, 10.0)
        } else {
            1.0
        };
        let base_ms = self.base_ms.max(1);
        let max_ms = self.max_ms.max(1);
        let scaled = u64_as_f64(base_ms) * multiplier.powf(exponent);
        let capped_ms = scaled.min(u64_as_f64(max_ms)).max(1.0).floor();
        let maximum = Duration::from_millis(max_ms);
        Duration::try_from_secs_f64(capped_ms / 1_000.0)
            .map_or(maximum, |duration| duration.min(maximum))
    }

    pub fn delay_for<R>(&self, attempt: u32, rng: &mut R) -> Duration
    where
        R: Rng + ?Sized,
    {
        let ceiling = self.ceiling_for(attempt);
        let jitter = if self.jitter.is_finite() {
            self.jitter.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if jitter == 0.0 {
            return ceiling;
        }

        let maximum_ms = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
        let minimum = ceiling.mul_f64(1.0 - jitter);
        let minimum_ns = minimum.as_nanos();
        let minimum_ms = minimum_ns.div_ceil(NANOS_PER_MILLISECOND).max(1);
        let minimum_ms = u64::try_from(minimum_ms)
            .unwrap_or(maximum_ms)
            .min(maximum_ms)
            .max(1);

        Duration::from_millis(rng.random_range(minimum_ms..=maximum_ms))
    }

    pub fn delay(&self, attempt: u32) -> Duration {
        let mut rng = rand::rng();
        self.delay_for(attempt, &mut rng)
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use rand::rngs::StdRng;
    use rand::SeedableRng;

    #[test]
    fn the_first_attempt_waits_the_base_delay() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        assert_eq!(policy.ceiling_for(1), Duration::from_millis(1_000));
    }

    #[test]
    fn the_delay_grows_by_the_multiplier() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        assert_eq!(policy.ceiling_for(2), Duration::from_millis(2_000));
        assert_eq!(policy.ceiling_for(3), Duration::from_millis(4_000));
        assert_eq!(policy.ceiling_for(4), Duration::from_millis(8_000));
    }

    #[test]
    fn the_delay_never_exceeds_the_ceiling() {
        let policy = BackoffPolicy::new(1_000, 5_000, 2.0, 0.0);
        assert_eq!(policy.ceiling_for(20), Duration::from_millis(5_000));
    }

    #[test]
    fn the_jittered_delay_stays_inside_half_the_ceiling_and_the_whole_of_it() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.5);
        let mut rng = StdRng::seed_from_u64(42);
        for attempt in 1..12 {
            let ceiling = policy.ceiling_for(attempt);
            for _ in 0..25 {
                let delay = policy.delay_for(attempt, &mut rng);
                assert!(
                    delay >= ceiling.mul_f64(0.5),
                    "the delay {delay:?} is below half of the ceiling {ceiling:?}"
                );
                assert!(
                    delay <= ceiling,
                    "the delay {delay:?} is above the ceiling {ceiling:?}"
                );
            }
        }
    }

    #[test]
    fn configured_jitter_fraction_controls_the_restart_delay_spread() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.1);
        let mut rng = StdRng::seed_from_u64(42);

        for _ in 0..128 {
            let delay = policy.delay_for(1, &mut rng).as_millis();
            assert!(
                (900..=1_000).contains(&delay),
                "10% jitter must keep a 1-second restart delay between 900 and 1000 ms, got {delay} ms"
            );
        }
    }

    #[test]
    fn full_jitter_never_returns_a_zero_restart_delay() {
        let policy = BackoffPolicy::new(1, 1, 1.0, 1.0);
        let mut rng = StdRng::seed_from_u64(23);

        for _ in 0..128 {
            assert_eq!(policy.delay_for(1, &mut rng), Duration::from_millis(1));
        }
    }

    #[test]
    fn non_finite_public_jitter_does_not_panic_or_reduce_the_ceiling() {
        let policy = BackoffPolicy {
            base_ms: 1_000,
            max_ms: 60_000,
            multiplier: 2.0,
            jitter: f64::NAN,
        };
        let mut rng = StdRng::seed_from_u64(7);
        assert_eq!(policy.delay_for(1, &mut rng), Duration::from_millis(1_000));
    }

    #[test]
    fn a_non_finite_public_multiplier_keeps_the_base_delay() {
        let policy = BackoffPolicy {
            base_ms: 1_000,
            max_ms: 60_000,
            multiplier: f64::NAN,
            jitter: 0.0,
        };
        assert_eq!(policy.ceiling_for(10), Duration::from_millis(1_000));
    }

    #[test]
    fn the_constructor_normalizes_non_finite_backoff_values() {
        let policy = BackoffPolicy::new(1_000, 60_000, f64::INFINITY, f64::NAN);
        assert_eq!(policy.multiplier, 1.0);
        assert_eq!(policy.jitter, 0.0);
        assert_eq!(policy.ceiling_for(4), Duration::from_millis(1_000));
    }

    #[test]
    fn a_zero_jitter_is_the_exact_ceiling() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let mut rng = StdRng::seed_from_u64(7);
        assert_eq!(policy.delay_for(3, &mut rng), Duration::from_millis(4_000));
    }

    #[test]
    fn an_absurd_multiplier_is_clamped() {
        let policy = BackoffPolicy::new(1_000, 60_000, 1_000.0, 0.0);
        assert_eq!(policy.ceiling_for(2), Duration::from_millis(10_000));
        assert_eq!(policy.ceiling_for(20), Duration::from_millis(60_000));
    }

    #[test]
    fn the_ceiling_never_exceeds_the_configured_u64_maximum() {
        let policy = BackoffPolicy::new(u64::MAX, u64::MAX, 10.0, 0.0);
        assert_eq!(policy.ceiling_for(4), Duration::from_millis(u64::MAX));
    }
}
