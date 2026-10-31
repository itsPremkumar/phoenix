// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\goal_engine\supervise.rs
// original inline module name: tests

    use super::*;

    fn obs(tasks: Vec<TaskObservation>, deps: Vec<(&str, &str)>) -> GoalObservation {
        GoalObservation {
            tasks,
            dependencies: deps
                .into_iter()
                .map(|(task, dep)| (task.to_string(), dep.to_string()))
                .collect(),
        }
    }

    fn task(id: &str, state: TaskState) -> TaskObservation {
        TaskObservation {
            id: id.into(),
            title: format!("task {id}"),
            state,
            attempts: 1,
            max_attempts: 2,
            error: None,
        }
