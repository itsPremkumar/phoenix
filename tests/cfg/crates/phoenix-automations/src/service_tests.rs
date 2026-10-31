// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-automations\src\service.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage::Store;
    use std::sync::Mutex;
    use tempfile::tempdir;

    struct RecordingExecutor {
        outcome: Mutex<Vec<ExecutionOutcome>>,
    }

    impl RecordingExecutor {
        fn new(outcome: ExecutionOutcome) -> Arc<Self> {
            Arc::new(Self {
                outcome: Mutex::new(vec![outcome]),
            })
        }
