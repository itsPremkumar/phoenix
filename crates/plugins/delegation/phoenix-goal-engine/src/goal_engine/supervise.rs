use phoenix_core::TaskState;

#[derive(Debug, Clone, Copy)]
pub struct SupervisionPolicy {
    pub allow_replan: bool,
    pub replans_left: u32,
    pub max_repair_tasks: usize,
}

#[derive(Debug, Clone)]
pub struct TaskObservation {
    pub id: String,
    pub title: String,
    pub state: TaskState,
    pub attempts: i64,
    pub max_attempts: i64,
    pub error: Option<String>,
}

impl TaskObservation {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            TaskState::Completed | TaskState::Failed | TaskState::Cancelled | TaskState::Skipped
        )
    }

    pub fn is_exhausted(&self) -> bool {
        self.state == TaskState::Failed && self.attempts >= self.max_attempts.max(1)
    }

    pub fn is_live(&self) -> bool {
        matches!(
            self.state,
            TaskState::Running | TaskState::Verifying | TaskState::Retrying
        )
    }

    pub fn is_waiting(&self) -> bool {
        matches!(
            self.state,
            TaskState::Pending
                | TaskState::Ready
                | TaskState::WaitingDependency
                | TaskState::Blocked
        )
    }
}

#[derive(Debug, Clone, Default)]
pub struct GoalObservation {
    pub tasks: Vec<TaskObservation>,
    pub dependencies: Vec<(String, String)>,
}

impl GoalObservation {
    fn task(&self, id: &str) -> Option<&TaskObservation> {
        self.tasks.iter().find(|task| task.id == id)
    }

    fn all_remaining_blocked_by_dead(&self) -> bool {
        let mut blocked: std::collections::HashSet<&str> = std::collections::HashSet::new();
        loop {
            let mut changed = false;
            for task in &self.tasks {
                if !task.is_waiting() || blocked.contains(task.id.as_str()) {
                    continue;
                }
                let dependencies: Vec<&str> = self
                    .dependencies
                    .iter()
                    .filter(|(task_id, _)| task_id == &task.id)
                    .map(|(_, dep)| dep.as_str())
                    .collect();
                if dependencies.is_empty() {
                    continue;
                }
                let every_edge_dead_or_blocked =
                    dependencies
                        .iter()
                        .all(|dependency| match self.task(dependency) {
                            Some(dependency) => {
                                dependency.state == TaskState::Failed
                                    || dependency.state == TaskState::Cancelled
                                    || blocked.contains(dependency.id.as_str())
                            }
                            None => true,
                        });
                if every_edge_dead_or_blocked {
                    blocked.insert(task.id.as_str());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut found_blocked = false;
        for task in self.tasks.iter().filter(|task| task.is_waiting()) {
            if !blocked.contains(task.id.as_str()) {
                return false;
            }
            found_blocked = true;
        }
        found_blocked
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisionAction {
    Wait,
    Complete,
    Repair {
        failed_task_ids: Vec<String>,
        reason: String,
    },
    Fail {
        reason: String,
    },
}

pub fn decide_actions(
    observation: &GoalObservation,
    policy: &SupervisionPolicy,
) -> SupervisionAction {
    if observation.tasks.is_empty() {
        return SupervisionAction::Wait;
    }
    let all_terminal = observation.tasks.iter().all(TaskObservation::is_terminal);
    let failed: Vec<&TaskObservation> = observation
        .tasks
        .iter()
        .filter(|task| task.state == TaskState::Failed)
        .collect();
    if all_terminal {
        if failed.is_empty() {
            return SupervisionAction::Complete;
        }
        let exhausted: Vec<&TaskObservation> = failed
            .iter()
            .filter(|task| task.is_exhausted())
            .copied()
            .collect();
        if policy.allow_replan && policy.replans_left > 0 && !exhausted.is_empty() {
            let reason = exhausted
                .first()
                .and_then(|task| task.error.clone())
                .unwrap_or_else(|| "task attempts exhausted".to_string());
            return SupervisionAction::Repair {
                failed_task_ids: exhausted
                    .iter()
                    .take(policy.max_repair_tasks)
                    .map(|task| task.id.clone())
                    .collect(),
                reason,
            };
        }
        let reason = failed
            .first()
            .map(|task| {
                format!(
                    "task `{}` failed{}",
                    task.title,
                    task.error
                        .as_deref()
                        .map(|error| format!(": {error}"))
                        .unwrap_or_default()
                )
            })
            .unwrap_or_else(|| "one or more tasks failed".to_string());
        return SupervisionAction::Fail { reason };
    }
    if observation.tasks.iter().any(TaskObservation::is_live) {
        return SupervisionAction::Wait;
    }
    if observation.all_remaining_blocked_by_dead() {
        let dead: Vec<&TaskObservation> = observation
            .tasks
            .iter()
            .filter(|task| task.state == TaskState::Failed)
            .collect();
        if policy.allow_replan && policy.replans_left > 0 && !dead.is_empty() {
            return SupervisionAction::Repair {
                failed_task_ids: dead
                    .iter()
                    .take(policy.max_repair_tasks)
                    .map(|task| task.id.clone())
                    .collect(),
                reason: "every remaining task is blocked behind failed work".to_string(),
            };
        }
        return SupervisionAction::Fail {
            reason: "every remaining task is blocked behind failed work".to_string(),
        };
    }
    SupervisionAction::Wait
}

#[cfg(test)]
mod tests {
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
    }

    fn policy(allow_replan: bool, replans_left: u32) -> SupervisionPolicy {
        SupervisionPolicy {
            allow_replan,
            replans_left,
            max_repair_tasks: 8,
        }
    }

    #[test]
    fn completes_when_everything_succeeded() {
        let observation = obs(
            vec![
                task("a", TaskState::Completed),
                task("b", TaskState::Completed),
            ],
            vec![],
        );
        assert_eq!(
            decide_actions(&observation, &policy(true, 3)),
            SupervisionAction::Complete
        );
    }

    #[test]
    fn repairs_exhausted_failure_when_budget_remains() {
        let mut failed = task("a", TaskState::Failed);
        failed.attempts = 2;
        failed.max_attempts = 2;
        failed.error = Some("tests red".into());
        let observation = obs(
            vec![failed, task("b", TaskState::Completed)],
            vec![("b", "a")],
        );
        match decide_actions(&observation, &policy(true, 3)) {
            SupervisionAction::Repair {
                failed_task_ids,
                reason,
            } => {
                assert_eq!(failed_task_ids, vec!["a".to_string()]);
                assert_eq!(reason, "tests red");
            }
            other => panic!("expected repair, got {other:?}"),
        }
    }

    #[test]
    fn fails_when_replans_spent() {
        let mut failed = task("a", TaskState::Failed);
        failed.attempts = 2;
        failed.max_attempts = 2;
        let observation = obs(
            vec![failed, task("b", TaskState::Completed)],
            vec![("b", "a")],
        );
        assert_eq!(
            decide_actions(&observation, &policy(true, 0)),
            SupervisionAction::Fail {
                reason: "task `task a` failed".to_string()
            }
        );
        assert_eq!(
            decide_actions(&observation, &policy(false, 3)),
            SupervisionAction::Fail {
                reason: "task `task a` failed".to_string()
            }
        );
    }

    #[test]
    fn waits_while_anything_is_live() {
        let observation = obs(
            vec![
                task("a", TaskState::Completed),
                task("b", TaskState::Running),
            ],
            vec![("b", "a")],
        );
        assert_eq!(
            decide_actions(&observation, &policy(true, 3)),
            SupervisionAction::Wait
        );
    }

    #[test]
    fn repairs_when_everything_is_blocked_behind_dead_work() {
        let mut failed = task("a", TaskState::Failed);
        failed.attempts = 3;
        failed.max_attempts = 3;
        let observation = obs(
            vec![
                failed,
                task("b", TaskState::WaitingDependency),
                task("c", TaskState::Pending),
            ],
            vec![("b", "a"), ("c", "b")],
        );
        assert!(matches!(
            decide_actions(&observation, &policy(true, 2)),
            SupervisionAction::Repair { .. }
        ));
        assert_eq!(
            decide_actions(&observation, &policy(false, 2)),
            SupervisionAction::Fail {
                reason: "every remaining task is blocked behind failed work".to_string()
            }
        );
    }

    #[test]
    fn waits_when_ready_tasks_could_still_claim() {
        let observation = obs(
            vec![task("a", TaskState::Ready), task("b", TaskState::Pending)],
            vec![],
        );
        assert_eq!(
            decide_actions(&observation, &policy(true, 3)),
            SupervisionAction::Wait
        );
    }

    #[test]
    fn empty_graph_waits() {
        assert_eq!(
            decide_actions(&GoalObservation::default(), &policy(true, 3)),
            SupervisionAction::Wait
        );
    }

    #[test]
    fn the_stored_retry_budget_decides_exhaustion_not_a_literal_two() {
        let mut failed = task("a", TaskState::Failed);
        failed.attempts = 2;
        failed.max_attempts = 5;
        assert!(
            !failed.is_exhausted(),
            "a task with five allowed attempts is not exhausted at two"
        );
        failed.max_attempts = 2;
        assert!(failed.is_exhausted());
    }
}
