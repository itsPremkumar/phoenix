// extracted from crates\phoenix-orchestrator\src\graph.rs
// original inline module name: tests

    use super::*;

    fn node(id: &str, state: &str) -> PlanNode {
        PlanNode {
            id: id.into(),
            title: format!("{id} title"),
            role: Some("general".into()),
            state: state.into(),
            assigned_bot: None,
            attempts: 0,
        }
