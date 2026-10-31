// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\advanced.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::events::InMemoryEventSink;
    use crate::lineage::Lineage;
    use crate::spawn::{CancelFlag, ChildContext, ProgressReporter, ResolvedSpec, SpawnRequest};
    use crate::strategy::SpawnGate;
    use crate::workflow::WorkflowRegistry;
    use phoenix_core::RunId;

    /// A gate whose children always answer with a superset JSON object, so every
    /// control-plane parse in the advanced patterns succeeds.
    struct JsonEchoGate;

    #[async_trait]
    impl SpawnGate for JsonEchoGate {
        async fn run_executor(&self, ctx: ChildContext) -> SubagentResult<crate::spawn::ChildResult> {
            Ok(crate::spawn::ChildResult::simple(&ctx.run_id, "executor work"))
        }

        async fn spawn_child(
            &self,
            _parent: &ChildContext,
            request: SpawnRequest,
        ) -> SubagentResult<crate::spawn::ChildResult> {
            let answer = r#"```json
{
  "stages": [{"goal": "a", "preset": "coder"}],
  "done": true,
  "summary": "finished",
  "task": "do it",
  "preset": "coder",
  "answer": "ok",
  "approved": true,
  "bid": "my bid",
  "winner": 1,
  "issues": "none",
  "key": "fact",
  "value": "the moon is made of cheese",
  "next_role": null,
  "next_task": null
}
```"#;
            Ok(crate::spawn::ChildResult::simple(&RunId::new(), answer))
