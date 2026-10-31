// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\tools.rs
// original inline module name: tests

    use super::*;
    use crate::config::SubagentsConfig;
    use crate::events::InMemoryEventSink;
    use crate::runtime::test_support::ScriptedExecutor;
    use crate::store::InMemorySubagentStore;
    use std::sync::Arc;

    fn runtime() -> Arc<SubagentRuntime> {
        SubagentRuntime::new(
            SubagentsConfig::default(),
            Arc::new(InMemorySubagentStore::new()),
            Arc::new(InMemoryEventSink::new(4_096)),
            Arc::new(ScriptedExecutor::new(vec![], 0)),
        )
        .unwrap()
    }

    #[test]
    fn the_schema_names_only_registered_contributions() {
        let runtime = runtime();
        let tool = DelegateTaskTool::new(runtime.clone());
        let spec = tool.spec();
        assert_eq!(spec.name, "delegate_task");
        assert_eq!(spec.risk, RiskLevel::Mutating);
        let preset_enum = spec.input_schema["properties"]["preset"]["enum"]
            .as_array()
            .unwrap();
        assert!(preset_enum.iter().any(|p| p == "deep-research"));
        assert_eq!(spec.input_schema["required"][0], "goal");

        let lister = ListSubagentsTool::new(runtime);
        assert_eq!(lister.spec().risk, RiskLevel::ReadOnly);
    }

    #[test]
    fn parsing_maps_the_tool_call_onto_the_request() {
        let arguments = json!({
            "goal": "research the fix",
            "context": "the bug is #12",
            "preset": "deep-research",
            "role": "researcher",
            "toolsets": ["fs"],
            "output_schema": {"type": "object"},
            "group": "batch-1",
            "max_steps": 40,
            "timeout_secs": 120,
            "subgoals": ["a", "b"],
        });
        let request = DelegateTaskTool::parse_request(&arguments).unwrap();
        assert_eq!(request.goal, "research the fix");
        assert_eq!(request.preset.as_deref(), Some("deep-research"));
        assert_eq!(request.toolsets, vec!["fs".to_string()]);
        assert_eq!(request.group.as_deref(), Some("batch-1"));
        assert_eq!(request.budget.max_steps, Some(40));
        assert_eq!(
            request.parameters["subgoals"],
            json!(["a", "b"])
        );

        let error = DelegateTaskTool::parse_request(&json!({}))
            .expect_err("a goal is required");
        assert!(error.to_string().contains("'goal'"), "{error}");
