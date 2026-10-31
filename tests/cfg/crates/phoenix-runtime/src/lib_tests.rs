// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-runtime\src\lib.rs
// original inline module name: lifecycle_tests

    use super::*;
    use std::future::pending;

    #[tokio::test]
    async fn service_completion_before_signal_returns_normally() {
        let cancellation = CancellationToken::new();
        let result = supervise(
            async { 42 },
            pending::<()>(),
            cancellation.clone(),
            Duration::from_millis(50),
        )
        .await
        .unwrap();
        assert_eq!(result, 42);
        assert!(!cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn shutdown_cancels_then_allows_service_to_drain() {
        let cancellation = CancellationToken::new();
        let service_token = cancellation.clone();
        let result = supervise(
            async move {
                service_token.cancelled().await;
                "drained"
            },
            async {},
            cancellation.clone(),
            Duration::from_millis(100),
        )
        .await
        .unwrap();
        assert_eq!(result, "drained");
        assert!(cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn shutdown_timeout_is_reported_if_service_does_not_drain() {
        let cancellation = CancellationToken::new();
        let result = supervise(
            pending::<()>(),
            async {},
            cancellation.clone(),
            Duration::from_millis(5),
        )
        .await;
        assert_eq!(
            result.unwrap_err(),
            ShutdownTimeout {
                grace: Duration::from_millis(5)
            }
        );
        assert!(cancellation.is_cancelled());
    }
