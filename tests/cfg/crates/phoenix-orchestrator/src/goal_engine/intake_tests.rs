// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\goal_engine\intake.rs
// original inline module name: tests

    use super::*;

    fn plan_with(tasks: Vec<PlannedTaskSpec>) -> PlannerOutput {
        PlannerOutput {
            summary: "test".into(),
            tasks,
        }
    }

    fn task(key: &str, deps: &[&str]) -> PlannedTaskSpec {
        PlannedTaskSpec {
            key: key.into(),
            title: format!("task {key}"),
            description: String::new(),
            role: "general".into(),
            depends_on: deps.iter().map(|dep| dep.to_string()).collect(),
            acceptance: "observable".into(),
            priority: 0,
            parent: None,
        }
