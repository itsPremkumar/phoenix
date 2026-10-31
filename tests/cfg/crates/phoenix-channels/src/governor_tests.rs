// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-channels\src\governor.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_first_burst_is_allowed() {
        let mut governor = RateGovernor::new(60, 3);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
    }

    #[test]
    fn the_burst_is_bounded() {
        let mut governor = RateGovernor::new(60, 2);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert!(matches!(governor.take("telegram"), RateLimit::Delayed(_)));
    }

    #[test]
    fn the_buckets_are_per_channel() {
        let mut governor = RateGovernor::new(60, 1);
        assert_eq!(governor.take("telegram"), RateLimit::Allowed);
        assert_eq!(
            governor.take("slack"),
            RateLimit::Allowed,
            "one channel's burst must not consume another's"
        );
    }

    #[test]
    fn a_delayed_message_says_how_long_to_wait() {
        let mut governor = RateGovernor::new(60, 1);
        governor.take("telegram");
        match governor.take("telegram") {
            RateLimit::Delayed(duration) => assert!(duration.as_secs_f64() >= 0.5),
            other => panic!("expected a delay, got {other:?}"),
        }
