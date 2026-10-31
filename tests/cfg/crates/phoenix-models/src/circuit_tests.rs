// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\circuit.rs
// original inline module name: tests

    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn breaker_trips_after_threshold_then_recovers() {
        let cb = CircuitBreaker::new(2, Duration::from_millis(10));
        let calls = Arc::new(AtomicU32::new(0));
        let c = calls.clone();
        let fail = || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                Err::<(), PhoenixError>(PhoenixError::provider("p", "boom"))
            }
        };
        let _ = cb.call(|| fail()).await;
        let _ = cb.call(|| fail()).await;
        // Now open: should fail fast without calling the function.
        let r = cb.call(|| fail()).await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        // Wait out the cooldown; a probe should be allowed and succeed.
        tokio::time::sleep(Duration::from_millis(15)).await;
        let ok = cb.call(|| async { Ok::<(), PhoenixError>(()) }).await;
        assert!(ok.is_ok());
