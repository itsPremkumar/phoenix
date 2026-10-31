// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\router.rs
// original inline module name: tests

    use super::*;
    use crate::registry::ModelRegistry;
    use async_trait::async_trait;
    use phoenix_config::{ModelConfig, ProviderConfig};
    use phoenix_core::{Capabilities, CapabilityState, FinishReason, Message, ProviderKind};
    use std::sync::atomic::{AtomicU32, Ordering};

    use crate::types::ChatChunk;

    struct EchoProvider {
        id: String,
        should_fail: std::sync::atomic::AtomicBool,
        failures_left: AtomicU32,
        complete_calls: AtomicU32,
    }

    impl EchoProvider {
        fn new(id: &str) -> Self {
            Self {
                id: id.into(),
                should_fail: std::sync::atomic::AtomicBool::new(false),
                failures_left: AtomicU32::new(0),
                complete_calls: AtomicU32::new(0),
            }
        }

        fn failing_until(&self, failures: u32) {
            self.failures_left.store(failures, Ordering::SeqCst);
        }
