// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-pipeline\src\lib.rs
// original inline module name: tests

    use super::*;
    use crate::context::TURN_ABORTED_MARKER;
    use async_trait::async_trait;
    use phoenix_core::{Message, Role, ToolSpec};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingModelHook {
        calls: Arc<AtomicUsize>,
        veto: bool,
    }

    #[async_trait]
    impl ModelHook for CountingModelHook {
        fn name(&self) -> &str {
            "counting"
        }

        async fn on_model_call(
            &self,
            _ctx: &mut ModelCallCtx<'_>,
        ) -> phoenix_core::Result<HookOutcome> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.veto {
                Ok(HookOutcome::Veto {
                    reason: "refused".into(),
                })
            } else {
                Ok(HookOutcome::Continue)
            }
