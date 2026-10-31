// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\runtime.rs
// original inline module name: tests

    use super::*;
    use crate::events::InMemoryEventSink;
    use crate::executor::ClosureExecutor;
    use crate::store::InMemorySubagentStore;
    use crate::verifier::{EvidenceVerifier, OutputSchemaVerifier};

    fn runtime(max_children: usize) -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig {
                max_concurrent_children: max_children,
                ..SubagentsConfig::default()
            },
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(test_support::ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    async fn wait_for_store_state(
        runtime: &SubagentRuntime,
        run_id: &str,
        wanted: SubagentState,
        tries: usize,
    ) -> bool {
        for _ in 0..tries {
            if let Ok(Some(record)) = runtime.store().get(run_id).await {
                if record.state == wanted {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
