// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-runtime\src\agent_loop\tool_call.rs
// original inline module name: tests

    use super::*;
    use std::sync::Mutex;

    struct NeverTool;

    impl AgentTool for NeverTool {
        fn name(&self) -> &'static str {
            "never"
        }
        fn description(&self) -> &'static str {
            "never finishes on its own"
        }
        fn parameters(&self) -> &serde_json::Value {
            static PARAMETERS: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
            PARAMETERS.get_or_init(|| serde_json::json!({ "type": "object" }))
        }
        fn execute(
            self: Arc<Self>,
            _tool_call_id: String,
            _params: serde_json::Value,
            _signal: crate::abort::AbortSignal,
            _on_update: AgentToolUpdateCallback,
        ) -> crate::BoxFut<'static, anyhow::Result<AgentToolResult>> {
            Box::pin(std::future::pending())
        }
