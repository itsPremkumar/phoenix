//! The restart backoff.
//!
//! A process that dies on every start must not be started again immediately. The delay
//! grows after every failure, so a service that is broken because something else on the
//! machine is broken gets out of the way of that something else, and a service that is
//! broken because of a transient fault gets a moment to clear.
//!
//! The delay is jittered. Two instances that failed at the same moment would otherwise
//! fail at the same moment again, forever, in lockstep.

use std::time::Duration;

use rand::Rng;

/// How the delay before a restart grows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BackoffPolicy {
    /// The delay before the first restart, in milliseconds.
    pub base_ms: u64,
    /// The longest the delay may ever become, in milliseconds.
    pub max_ms: u64,
    /// How much the delay grows after every failure.
    pub multiplier: f64,
    /// How much of the delay is randomised, between `0.0` and `1.0`.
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
    /// Build a policy from its parts.
    pub fn new(base_ms: u64, max_ms: u64, multiplier: f64, jitter: f64) -> Self {
        Self {
            base_ms: base_ms.max(1),
            max_ms: max_ms.max(1),
            multiplier: multiplier.clamp(1.0, 10.0),
            jitter: jitter.clamp(0.0, 1.0),
        }
    }

    /// Build a policy from the configuration.
    pub fn from_config(config: &phoenix_config::ServiceConfig) -> Self {
        Self::new(
            config.backoff_base_ms,
            config.backoff_max_ms,
            config.backoff_multiplier,
            config.backoff_jitter,
        )
    }

    /// The longest the delay for an attempt may be, before any jitter.
    ///
    /// The first attempt waits the base delay; every attempt after it multiplies the
    /// delay and clamps it to the ceiling.
    pub fn ceiling_for(&self, attempt: u32) -> Duration {
        let exponent = attempt.saturating_sub(1) as f64;
        let scaled = self.base_ms as f64 * self.multiplier.powf(exponent);
        let capped = scaled.min(self.max_ms as f64).max(1.0);
        Duration::from_millis(capped as u64)
    }

    /// The delay before the given attempt.
    ///
    /// The attempt number starts at one. The jitter is *equal* jitter: half of the
    /// ceiling is fixed and half is random, so the delay is never shorter than half the
    /// ceiling but never longer than the whole of it. A service that restarts
    /// instantly is not backing off, it is hammering.
    pub fn delay_for<R>(&self, attempt: u32, rng: &mut R) -> Duration
    where
        R: Rng + ?Sized,
    {
        let ceiling = self.ceiling_for(attempt);
        if self.jitter <= 0.0 {
            return ceiling;
        }
        let millis = ceiling.as_millis() as u64;
        let fixed = millis / 2;
        let spread = millis - fixed;
        if spread == 0 {
            return Duration::from_millis(fixed);
        }
        let random = rng.gen_range(0..=spread);
        Duration::from_millis(fixed + random)
    }

    /// The delay before the given attempt, with the jitter drawn from the operating
    /// system's own randomness.
    pub fn delay(&self, attempt: u32) -> Duration {
        let mut rng = rand::thread_rng();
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
            let ceiling = policy.ceiling_for(attempt).as_millis() as u64;
            for _ in 0..25 {
                let delay = policy.delay_for(attempt, &mut rng).as_millis() as u64;
                assert!(
                    delay >= ceiling / 2,
                    "the delay {delay} is below half of the ceiling {ceiling}"
                );
                assert!(
                    delay <= ceiling,
                    "the delay {delay} is above the ceiling {ceiling}"
                );
            }
        }
    }

    #[test]
    fn a_zero_jitter_is_the_exact_ceiling() {
        let policy = BackoffPolicy::new(1_000, 60_000, 2.0, 0.0);
        let mut rng = StdRng::seed_from_u64(7);
        assert_eq!(
            policy.delay_for(3, &mut rng),
            Duration::from_millis(4_000)
        );
    }

    #[test]
    fn an_absurd_multiplier_is_clamped() {
        let policy = BackoffPolicy::new(1_000, 60_000, 1_000.0, 0.0);
        // The multiplier is clamped to 10, so the second attempt waits ten times the
        // base delay and no more.
        assert_eq!(policy.ceiling_for(2), Duration::from_millis(10_000));
        assert_eq!(policy.ceiling_for(20), Duration::from_millis(60_000));
    }
}
