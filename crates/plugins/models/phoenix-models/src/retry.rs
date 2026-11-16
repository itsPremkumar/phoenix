use std::time::Duration;

use rand::Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_attempts: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub jitter: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            base_delay: Duration::from_millis(250),
            max_delay: Duration::from_secs(30),
            jitter: true,
        }
    }
}

impl RetryPolicy {
    pub fn from_provider(config: &phoenix_config::ProviderConfig) -> Self {
        Self {
            max_attempts: config.max_retries.saturating_add(1).max(1),
            base_delay: Duration::from_millis(config.retry_base_delay_ms.max(1)),
            max_delay: Duration::from_millis(
                config
                    .retry_max_delay_ms
                    .max(config.retry_base_delay_ms.max(1)),
            ),
            jitter: config.retry_jitter,
        }
    }

    pub fn allows_attempt(&self, attempts_made: u32) -> bool {
        attempts_made < self.max_attempts
    }

    pub fn delay_for(&self, retry: u32, retry_after: Option<Duration>) -> Duration {
        let computed = self.computed_delay(retry);
        match retry_after {
            Some(hint) => hint.min(self.max_delay).max(computed),
            None => computed,
        }
    }

    fn computed_delay(&self, retry: u32) -> Duration {
        let exponent = retry.saturating_sub(1).min(20);
        let factor = 1u64 << exponent;
        let exponential = self
            .base_delay
            .saturating_mul(factor.try_into().unwrap_or(u32::MAX))
            .min(self.max_delay);
        if !self.jitter {
            return exponential;
        }
        let half = exponential / 2;
        let span = exponential.saturating_sub(half).as_millis().max(1) as u64;
        let offset = rand::thread_rng().gen_range(0..=span);
        half.saturating_add(Duration::from_millis(offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_config::ProviderConfig;

    #[test]
    fn retries_count_attempts() {
        let mut config = ProviderConfig {
            max_retries: 2,
            ..Default::default()
        };
        let policy = RetryPolicy::from_provider(&config);
        assert_eq!(policy.max_attempts, 3);
        assert!(policy.allows_attempt(2));
        assert!(!policy.allows_attempt(3));

        config.max_retries = 0;
        assert_eq!(RetryPolicy::from_provider(&config).max_attempts, 1);
    }

    #[test]
    fn exponential_delay_is_capped() {
        let policy = RetryPolicy {
            max_attempts: 20,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(500),
            jitter: false,
        };
        assert_eq!(policy.delay_for(1, None), Duration::from_millis(100));
        assert_eq!(policy.delay_for(2, None), Duration::from_millis(200));
        assert_eq!(policy.delay_for(4, None), Duration::from_millis(500));
        assert_eq!(policy.delay_for(50, None), Duration::from_millis(500));
    }

    #[test]
    fn provider_hint_wins_and_is_clamped() {
        let policy = RetryPolicy {
            max_attempts: 4,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(5),
            jitter: true,
        };
        assert_eq!(
            policy.delay_for(1, Some(Duration::from_secs(2))),
            Duration::from_secs(2)
        );
        assert_eq!(
            policy.delay_for(1, Some(Duration::from_secs(60))),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn a_short_provider_hint_does_not_shorten_the_backoff() {
        let policy = RetryPolicy {
            max_attempts: 6,
            base_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(30),
            jitter: false,
        };
        assert_eq!(
            policy.delay_for(3, Some(Duration::from_secs(1))),
            Duration::from_secs(8),
            "the backoff is the floor, not the ceiling"
        );
        assert_eq!(
            policy.delay_for(1, Some(Duration::from_secs(9))),
            Duration::from_secs(9),
            "a longer hint is honoured"
        );
    }

    #[test]
    fn jitter_stays_inside_its_band() {
        let policy = RetryPolicy {
            max_attempts: 4,
            base_delay: Duration::from_millis(1000),
            max_delay: Duration::from_secs(10),
            jitter: true,
        };
        for _ in 0..50 {
            let delay = policy.delay_for(1, None);
            assert!(delay >= Duration::from_millis(500), "{delay:?}");
            assert!(delay <= Duration::from_millis(1000), "{delay:?}");
        }
    }
}
