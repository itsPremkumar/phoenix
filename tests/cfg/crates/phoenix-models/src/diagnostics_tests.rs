// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\diagnostics.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn key_quota_and_upstream_pool_are_distinct() {
        let redactor = Redactor::new();
        let key = PhoenixError::provider_status(
            "gateway",
            "token quota is not enough (request id: req-123)",
            403,
        );
        let pool =
            PhoenixError::provider_status("gateway", "Budget pool quota has been exhausted", 402);
        assert_eq!(
            PublicDiagnostic::from_error(&key, &redactor).code,
            "api_key_quota"
        );
        assert_eq!(
            PublicDiagnostic::from_error(&key, &redactor)
                .request_id
                .as_deref(),
            Some("req-123")
        );
        assert_eq!(
            PublicDiagnostic::from_error(&pool, &redactor).code,
            "provider_pool_exhausted"
        );
    }

    #[test]
    fn diagnostic_masks_known_credentials() {
        let key = "not-a-standard-key-but-private";
        let error = PhoenixError::provider_status("gateway", format!("invalid key: {key}"), 401);
        let diagnostic =
            PublicDiagnostic::from_error(&error, &Redactor::new().with_secrets(&[key]));
        assert!(!diagnostic.message.contains(key));
        assert_eq!(diagnostic.code, "provider_auth");
        assert!(!diagnostic.retryable);
    }

    #[test]
    fn phoenix_run_capacity_has_a_distinct_retryable_contract() {
        let error = PhoenixError::RateLimited {
            provider: "gateway_run_capacity_exhausted".into(),
            retry_after_ms: 1_000,
        };
        let diagnostic = PublicDiagnostic::from_error(&error, &Redactor::new());
        assert_eq!(diagnostic.code, "gateway_run_capacity_exhausted");
        assert_eq!(diagnostic.retry_after_ms, Some(1_000));
        assert!(diagnostic.retryable);
    }
