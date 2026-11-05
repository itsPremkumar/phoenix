//! Goal supervision: the pure decision layer of the monitor loop.
//!
//! [`decide_actions`] looks at one goal's task graph and answers "what should
//! the engine do this tick?" — nothing more. The engine executes the returned
//! action; keeping the decision pure makes every transition testable without
//! a database or a model.

use phoenix_core::TaskState;

/// How many repair rounds and extra attempts the policy allows.
#[derive(Debug, Clone, Copy)]
pub struct SupervisionPolicy {
    /// Strategy rotation is allowed at all.
    pub allow_replan: bool,
    /// Repair rounds still available for this goal.
    pub replans_left: u32,
    /// The most repair tasks one round may add.
    pub max_repair_tasks: usize,
}

/// One task as the supervisor sees it.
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
    /// True when the scheduler cannot move this task any further.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            TaskState::Completed | TaskState::Failed | TaskState::Cancelled | TaskState::Skipped
        )
    }

    /// True when the task exhausted every retry it had.
    pub fn is_exhausted(&self) -> bool {
        self.state == TaskState::Failed && self.attempts >= self.max_attempts.max(1)
    }

    /// True when the task is in a live execution state.
    pub fn is_live(&self) -> bool {
        matches!(
            self.state,
            TaskState::Running | TaskState::Verifying | TaskState::Retrying
        )
    }

    /// True when the task is waiting for a dependency to finish.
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

/// The task graph as the supervisor sees it.
#[derive(Debug, Clone, Default)]
pub struct GoalObservation {
    pub tasks: Vec<TaskObservation>,
    /// `(task_id, depends_on_id)` edges.
    pub dependencies: Vec<(String, String)>,
}

impl GoalObservation {
    fn task(&self, id: &str) -> Option<&TaskObservation> {
        self.tasks.iter().find(|task| task.id == id)
    }

    /// Whether every waiting task is stuck behind a terminal-failed or
    /// cancelled dependency, transitively: nothing runnable remains on any path.
    /// A waiting task with no dependencies is never blocked; a task blocked
    /// behind a blocked task is blocked. Cycles resolve to "not blocked".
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
                // A task with no dependency edges is runnable, never blocked.
                if dependencies.is_empty() {
                    continue;
                }
                let every_edge_dead_or_blocked = dependencies.iter().all(|dependency| {
                    match self.task(dependency) {
                        Some(dependency) => {
                            dependency.state == TaskState::Failed
                                || dependency.state == TaskState::Cancelled
                                || blocked.contains(dependency.id.as_str())
                        }
                        // An unknown dependency id cannot unblock anything.
                        None => true,
                    }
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

/// What the engine should do this tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisionAction {
    /// Nothing to do; keep watching.
    Wait,
    /// Every task settled successfully — verify and complete the goal.
    Complete,
    /// Nothing runnable remains and replans are available — schedule repairs.
    Repair {
        failed_task_ids: Vec<String>,
        reason: String,
    },
    /// The goal cannot be achieved under the current policy.
    Fail { reason: String },
}

/// Decide this tick's action for one goal.
pub fn decide_actions(
    observation: &GoalObservation,
    policy: &SupervisionPolicy,
) -> SupervisionAction {
    if observation.tasks.is_empty() {
        // A goal with a plan but no tasks cannot be driven; the engine treats
        // an empty graph as complete only after integrity checking, which the
        // engine performs separately. Here: nothing to watch.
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
    // Something is still moving or could move.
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
}
