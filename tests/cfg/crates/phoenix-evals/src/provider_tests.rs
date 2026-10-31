// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evals\src\provider.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn every_expected_decision_is_made() {
        let report = check(&FallbackPolicy::default());
        assert!(report.ok(), "{:?}", report.problems);
    }

    #[test]
    fn a_bad_request_is_terminal() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::BadRequest, 0),
            FallbackDecision::Fail
        );
    }

    #[test]
    fn refused_credentials_are_terminal() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::Unauthorized, 0),
            FallbackDecision::Fail
        );
    }

    #[test]
    fn a_busy_provider_is_retried_and_then_falls_back() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 0),
            FallbackDecision::RetrySame
        );
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 2),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_provider_that_is_down_goes_straight_to_the_fallback() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::Unavailable, 0),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_broken_stream_goes_to_the_fallback() {
        let policy = FallbackPolicy::default();
        assert_eq!(
            policy.decide(FailureKind::StreamInterrupted, 0),
            FallbackDecision::Fallback
        );
    }

    #[test]
    fn a_policy_with_no_retries_falls_back_at_once() {
        let policy = FallbackPolicy { max_retries: 0 };
        assert_eq!(
            policy.decide(FailureKind::RateLimited, 0),
            FallbackDecision::Fallback
        );
    }
