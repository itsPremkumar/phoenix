// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\error.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn server_errors_are_retryable() {
        let err = PhoenixError::provider_status("openai", "boom", 503);
        assert!(err.is_retryable());
        assert_eq!(err.class(), ErrorClass::Provider);
    }

    #[test]
    fn client_errors_are_not_retryable() {
        let err = PhoenixError::provider_status("openai", "bad request", 400);
        assert!(!err.is_retryable());
    }

    #[test]
    fn internal_errors_are_redacted_publicly() {
        let err = PhoenixError::Storage("disk /dev/sda failed".into());
        assert!(!err.public_message().contains("/dev/sda"));
    }

    #[test]
    fn rate_limit_exposes_retry_after() {
        let err = PhoenixError::RateLimited {
            provider: "x".into(),
            retry_after_ms: 1500,
        };
        assert_eq!(err.retry_after(), Some(Duration::from_millis(1500)));
    }
