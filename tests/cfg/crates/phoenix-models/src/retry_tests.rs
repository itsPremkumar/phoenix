// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\retry.rs
// original inline module name: tests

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
