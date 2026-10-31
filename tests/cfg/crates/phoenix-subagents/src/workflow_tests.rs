// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\workflow.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ProgressReporter, ResolvedSpec};
    use phoenix_core::RunId;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// A gate whose children answer from a scripted list, in spawn order.
    struct ScriptedGate {
        replies: Mutex<VecDeque<String>>,
    }

    #[async_trait]
    impl SpawnGate for ScriptedGate {
        async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<ChildResult> {
            Ok(ChildResult::simple(&ctx.run_id, "executor work"))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<ChildResult> {
            let mut replies = self.replies.lock().unwrap();
            let answer = replies
                .pop_front()
                .unwrap_or_else(|| format!("(no script for: {})", request.goal));
            Ok(ChildResult::simple(&RunId::new(), answer))
        }
