// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\lib.rs
// original inline module name: tests

    use super::*;
    use async_trait::async_trait;
    use phoenix_config::{Config, ModelConfig, ProviderConfig};
    use phoenix_core::{FinishReason, GoalId, GoalState, ProviderKind, TaskState, ToolCall, Usage};
    use phoenix_models::{
        ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter,
        UpstreamModel,
    };
    use phoenix_storage::{GoalRow, TaskGraphRow, TaskRow};
    use phoenix_tools::ToolRegistry;
    use std::sync::Arc;

    #[test]
    fn persisted_plan_inspection_maps_routes_onto_edges() {
        let tasks = vec![
            TaskGraphRow {
                id: "root".into(),
                title: "Classify".into(),
                role: Some("general".into()),
                state: "completed".into(),
                assigned_bot: None,
                attempts: 1,
            },
            TaskGraphRow {
                id: "taken".into(),
                title: "Continue".into(),
                role: Some("coder".into()),
                state: "pending".into(),
                assigned_bot: Some("bot-1".into()),
                attempts: 0,
            },
            TaskGraphRow {
                id: "rejected".into(),
                title: "Stop".into(),
                role: Some("reviewer".into()),
                state: "skipped".into(),
                assigned_bot: None,
                attempts: 0,
            },
        ];
        let edges = vec![
            ("taken".to_string(), "root".to_string()),
            ("rejected".to_string(), "root".to_string()),
        ];
        let routes = vec![
            phoenix_storage::TaskRouteRow {
                source: "root".into(),
                target: "taken".into(),
                condition: phoenix_storage::TaskRouteCondition::Contains {
                    value: "continue".into(),
                },
                resolved: true,
                taken: Some(true),
                evaluated_at: Some("2026-10-20T00:00:00Z".into()),
            },
            phoenix_storage::TaskRouteRow {
                source: "root".into(),
                target: "rejected".into(),
                condition: phoenix_storage::TaskRouteCondition::NotContains {
                    value: "continue".into(),
                },
                resolved: true,
                taken: Some(false),
                evaluated_at: Some("2026-10-20T00:00:00Z".into()),
            },
        ];
        let graph = inspect_goal_plan(&tasks, &edges, &routes).unwrap();
        assert_eq!(graph.analysis.node_count, 3);
        assert_eq!(graph.analysis.edge_count, 2);
        assert_eq!(graph.analysis.roots, ["root"]);
        assert_eq!(graph.analysis.terminals.len(), 2);
        assert_eq!(graph.analysis.progress.completed, 1);
        assert_eq!(graph.analysis.progress.skipped, 1);
        assert_eq!(graph.analysis.progress.pending, 1);
        // The taken branch can run; the rejected branch was already skipped.
        assert_eq!(graph.analysis.ready_nodes, ["taken"]);
        assert!(graph.analysis.blocked_nodes.is_empty());
        let edge = graph
            .edges
            .iter()
            .find(|edge| edge.to == "taken")
            .expect("the taken branch has an edge");
        assert_eq!(edge.condition.as_deref(), Some("contains:continue"));
        assert_eq!(edge.outcome, Some(graph::EdgeOutcome::Taken));
        assert!(graph.analysis.dot.contains("contains:continue"));
