// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-runtime\src\abort.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn abort_signal_observers_wake_up() {
        let controller = AbortController::new();
        let signal = controller.signal();
        assert!(!signal.is_aborted());
        let observer = tokio::spawn({
            let signal = signal.clone();
            async move {
                signal.aborted().await;
                true
            }
        });
        controller.abort();
        assert!(signal.is_aborted());
        assert!(observer.await.unwrap());
