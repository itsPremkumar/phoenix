// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\plugin.rs
// original inline module name: tests

    use super::*;
    use crate::config::SubagentsConfig;
    use crate::events::InMemoryEventSink;
    use crate::executor::SubagentExecutor;
    use crate::runtime::test_support::ScriptedExecutor;
    use crate::spawn::ChildContext;
    use crate::store::InMemorySubagentStore;
    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};
    use std::collections::BTreeSet;

    struct NoopExecutor;

    #[async_trait]
    impl SubagentExecutor for NoopExecutor {
        async fn execute(&self, ctx: ChildContext) -> crate::error::SubagentResult<crate::ChildResult> {
            Ok(crate::ChildResult::simple(&ctx.run_id, "noop"))
        }

        fn executor_name(&self) -> &str { "noop_test" }
    }

    fn runtime() -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    struct FixedPlanner;

    impl SubagentPlanner for FixedPlanner {
        fn assign(
            &self,
            tasks: &[crate::planner::PlannedTask],
            _candidates: &[crate::planner::Candidate],
        ) -> Vec<crate::planner::Assignment> {
            tasks
                .iter()
                .map(|task| crate::planner::Assignment {
                    index: task.index,
                    preset: None,
                    matched_words: Vec::new(),
                    score: 0,
                    reason: "fixed test planner".into(),
                })
                .collect()
        }

        fn planner_name(&self) -> &str {
            "fixed_test"
        }
