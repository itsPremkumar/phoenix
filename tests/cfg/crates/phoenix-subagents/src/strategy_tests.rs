// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\strategy.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::sync::Arc;
    use std::sync::Mutex;

    /// A gate that answers composed children from a scripted list.
    struct FakeGate {
        answers: Vec<String>,
        calls: Mutex<usize>,
    }

    #[async_trait]
    impl SpawnGate for FakeGate {
        async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
            Ok(ChildResult::simple(&ctx.run_id, "executor work done"))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<ChildResult> {
            let mut calls = self.calls.lock().unwrap();
            let index = *calls;
            *calls += 1;
            drop(calls);
            let answer = self
                .answers
                .get(index)
                .cloned()
                .unwrap_or_else(|| format!("done: {}", request.goal));
            Ok(ChildResult::simple(&RunId::new(), answer))
        }
