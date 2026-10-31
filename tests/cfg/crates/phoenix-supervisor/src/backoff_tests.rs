// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-supervisor\src\backoff.rs
// original inline module name: unit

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
