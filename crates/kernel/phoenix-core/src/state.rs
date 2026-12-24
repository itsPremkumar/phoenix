use serde::{Deserialize, Serialize};

use crate::error::{PhoenixError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Created,
    Planning,
    AwaitingApproval,
    Ready,
    Running,
    WaitingDependency,
    WaitingTool,
    Verifying,
    Retrying,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl RunState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Created => "created",
            RunState::Planning => "planning",
            RunState::AwaitingApproval => "awaiting_approval",
            RunState::Ready => "ready",
            RunState::Running => "running",
            RunState::WaitingDependency => "waiting_dependency",
            RunState::WaitingTool => "waiting_tool",
            RunState::Verifying => "verifying",
            RunState::Retrying => "retrying",
            RunState::Paused => "paused",
            RunState::Completed => "completed",
            RunState::Failed => "failed",
            RunState::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "created" => RunState::Created,
            "planning" => RunState::Planning,
            "awaiting_approval" => RunState::AwaitingApproval,
            "ready" => RunState::Ready,
            "running" => RunState::Running,
            "waiting_dependency" => RunState::WaitingDependency,
            "waiting_tool" => RunState::WaitingTool,
            "verifying" => RunState::Verifying,
            "retrying" => RunState::Retrying,
            "paused" => RunState::Paused,
            "completed" => RunState::Completed,
            "failed" => RunState::Failed,
            "cancelled" => RunState::Cancelled,
            _ => return None,
        })
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            RunState::Completed | RunState::Failed | RunState::Cancelled
        )
    }

    #[must_use]
    pub fn is_active(self) -> bool {
        !self.is_terminal() && !matches!(self, RunState::Paused | RunState::Created)
    }

    #[must_use]
    pub fn allowed_targets(self) -> &'static [RunState] {
        use RunState::{
            AwaitingApproval, Cancelled, Completed, Created, Failed, Paused, Planning, Ready,
            Retrying, Running, Verifying, WaitingDependency, WaitingTool,
        };
        match self {
            Created => &[Planning, Ready, Cancelled, Failed],
            Planning => &[AwaitingApproval, Ready, Failed, Cancelled, Paused],
            AwaitingApproval => &[Ready, Running, Failed, Cancelled],
            Ready => &[Running, Planning, Cancelled, Paused, Failed],
            Running => &[
                WaitingDependency,
                WaitingTool,
                AwaitingApproval,
                Verifying,
                Retrying,
                Completed,
                Failed,
                Cancelled,
                Paused,
            ],
            WaitingDependency => &[Running, Failed, Cancelled],
            WaitingTool => &[Running, AwaitingApproval, Failed, Cancelled],
            Verifying => &[Running, Completed, Failed, Retrying, Cancelled],
            Retrying => &[Running, Failed, Cancelled, Paused],
            Paused => &[Ready, Running, Cancelled, Failed],
            Completed | Failed | Cancelled => &[],
        }
    }

    #[must_use]
    pub fn can_transition_to(self, next: RunState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// # Errors
    ///
    /// Returns [`PhoenixError::Invalid`] when `next` is not an allowed target
    /// of the current state.
    pub fn transition_to(self, next: RunState) -> Result<RunState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(PhoenixError::Invalid(format!(
                "illegal run transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Pending,
    Ready,
    Running,
    WaitingDependency,
    Retrying,
    Verifying,
    Completed,
    Failed,
    Cancelled,
    Skipped,
    Blocked,
}

impl TaskState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::Pending => "pending",
            TaskState::Ready => "ready",
            TaskState::Running => "running",
            TaskState::WaitingDependency => "waiting_dependency",
            TaskState::Retrying => "retrying",
            TaskState::Verifying => "verifying",
            TaskState::Completed => "completed",
            TaskState::Failed => "failed",
            TaskState::Cancelled => "cancelled",
            TaskState::Skipped => "skipped",
            TaskState::Blocked => "blocked",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "pending" => TaskState::Pending,
            "ready" => TaskState::Ready,
            "running" => TaskState::Running,
            "waiting_dependency" => TaskState::WaitingDependency,
            "retrying" => TaskState::Retrying,
            "verifying" => TaskState::Verifying,
            "completed" => TaskState::Completed,
            "failed" => TaskState::Failed,
            "cancelled" => TaskState::Cancelled,
            "skipped" => TaskState::Skipped,
            "blocked" => TaskState::Blocked,
            _ => return None,
        })
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TaskState::Completed
                | TaskState::Failed
                | TaskState::Cancelled
                | TaskState::Skipped
                | TaskState::Blocked
        )
    }

    #[must_use]
    pub fn is_success(self) -> bool {
        matches!(self, TaskState::Completed | TaskState::Skipped)
    }

    #[must_use]
    pub fn allowed_targets(self) -> &'static [TaskState] {
        use TaskState::{
            Blocked, Cancelled, Completed, Failed, Pending, Ready, Retrying, Running, Skipped,
            Verifying, WaitingDependency,
        };
        match self {
            Pending => &[Ready, WaitingDependency, Blocked, Cancelled, Skipped],
            Ready => &[Running, Pending, Blocked, Cancelled, Skipped],
            Running => &[
                Verifying,
                Completed,
                Failed,
                Cancelled,
                WaitingDependency,
                Retrying,
            ],
            WaitingDependency => &[Ready, Blocked, Cancelled, Failed, Skipped],
            Retrying => &[Ready, Running, Failed, Cancelled],
            Verifying => &[Completed, Failed, Running, Retrying, Cancelled],
            Completed | Failed | Cancelled | Skipped | Blocked => &[],
        }
    }

    #[must_use]
    pub fn can_transition_to(self, next: TaskState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// # Errors
    ///
    /// Returns [`PhoenixError::Invalid`] when `next` is not an allowed target
    /// of the current state.
    pub fn transition_to(self, next: TaskState) -> Result<TaskState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(PhoenixError::Invalid(format!(
                "illegal task transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalState {
    Draft,
    Planning,
    Active,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl GoalState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            GoalState::Draft => "draft",
            GoalState::Planning => "planning",
            GoalState::Active => "active",
            GoalState::Paused => "paused",
            GoalState::Completed => "completed",
            GoalState::Failed => "failed",
            GoalState::Cancelled => "cancelled",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "draft" => GoalState::Draft,
            "planning" => GoalState::Planning,
            "active" => GoalState::Active,
            "paused" => GoalState::Paused,
            "completed" => GoalState::Completed,
            "failed" => GoalState::Failed,
            "cancelled" => GoalState::Cancelled,
            _ => return None,
        })
    }

    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            GoalState::Completed | GoalState::Failed | GoalState::Cancelled
        )
    }

    #[must_use]
    pub fn allowed_targets(self) -> &'static [GoalState] {
        use GoalState::{Active, Cancelled, Completed, Draft, Failed, Paused, Planning};
        match self {
            Draft => &[Planning, Active, Cancelled],
            Planning => &[Active, Failed, Cancelled, Draft],
            Active => &[Paused, Completed, Failed, Cancelled, Planning],
            Paused => &[Active, Cancelled, Failed],
            Completed | Failed | Cancelled => &[],
        }
    }

    #[must_use]
    pub fn can_transition_to(self, next: GoalState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// # Errors
    ///
    /// Returns [`PhoenixError::Invalid`] when `next` is not an allowed target
    /// of the current state.
    pub fn transition_to(self, next: GoalState) -> Result<GoalState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(PhoenixError::Invalid(format!(
                "illegal goal transition {} -> {}",
                self.as_str(),
                next.as_str()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_run_states_are_frozen() {
        for state in [RunState::Completed, RunState::Failed, RunState::Cancelled] {
            assert!(state.is_terminal());
            assert_eq!(state.allowed_targets().len(), 0);
            assert!(state.transition_to(RunState::Running).is_err());
        }
    }

    #[test]
    fn completed_requires_verification_path() {
        assert!(RunState::Created
            .transition_to(RunState::Completed)
            .is_err());
        assert!(RunState::Running.transition_to(RunState::Verifying).is_ok());
        assert!(RunState::Verifying
            .transition_to(RunState::Completed)
            .is_ok());
    }

    #[test]
    fn every_non_terminal_state_has_a_way_out() {
        for state in [
            RunState::Created,
            RunState::Planning,
            RunState::AwaitingApproval,
            RunState::Ready,
            RunState::Running,
            RunState::WaitingDependency,
            RunState::WaitingTool,
            RunState::Verifying,
            RunState::Retrying,
            RunState::Paused,
        ] {
            assert!(
                !state.allowed_targets().is_empty(),
                "{} must not be a dead end",
                state.as_str()
            );
        }
    }

    #[test]
    fn transitions_are_symmetric_with_the_table() {
        assert!(!RunState::Completed.can_transition_to(RunState::Created));
        assert!(!TaskState::Completed.can_transition_to(TaskState::Running));
        assert!(!GoalState::Draft.can_transition_to(GoalState::Completed));
    }

    #[test]
    fn state_strings_round_trip() {
        for s in [
            "created",
            "planning",
            "awaiting_approval",
            "ready",
            "running",
            "waiting_dependency",
            "waiting_tool",
            "verifying",
            "retrying",
            "paused",
            "completed",
            "failed",
            "cancelled",
        ] {
            assert_eq!(RunState::parse(s).unwrap().as_str(), s);
        }
    }

    #[test]
    fn task_failure_is_terminal_but_retryable_by_orchestrator() {
        assert!(TaskState::Failed.is_terminal());
        assert!(!TaskState::Failed.is_success());
        assert!(TaskState::Failed.transition_to(TaskState::Running).is_err());
    }

    // Exhaustive property tests over the shared state vocabulary. Each list
    // names every variant so the properties below are checked over the whole
    // enum, not a sample. Adding a variant means extending the matching list.

    const ALL_RUN_STATES: [RunState; 13] = [
        RunState::Created,
        RunState::Planning,
        RunState::AwaitingApproval,
        RunState::Ready,
        RunState::Running,
        RunState::WaitingDependency,
        RunState::WaitingTool,
        RunState::Verifying,
        RunState::Retrying,
        RunState::Paused,
        RunState::Completed,
        RunState::Failed,
        RunState::Cancelled,
    ];

    const ALL_TASK_STATES: [TaskState; 11] = [
        TaskState::Pending,
        TaskState::Ready,
        TaskState::Running,
        TaskState::WaitingDependency,
        TaskState::Retrying,
        TaskState::Verifying,
        TaskState::Completed,
        TaskState::Failed,
        TaskState::Cancelled,
        TaskState::Skipped,
        TaskState::Blocked,
    ];

    const ALL_GOAL_STATES: [GoalState; 7] = [
        GoalState::Draft,
        GoalState::Planning,
        GoalState::Active,
        GoalState::Paused,
        GoalState::Completed,
        GoalState::Failed,
        GoalState::Cancelled,
    ];

    #[test]
    fn run_state_terminal_states_have_no_successors() {
        for state in ALL_RUN_STATES {
            if state.is_terminal() {
                assert!(
                    state.allowed_targets().is_empty(),
                    "terminal run state `{}` still has successors: {:?}",
                    state.as_str(),
                    state.allowed_targets()
                );
            }
        }
    }

    #[test]
    fn run_state_every_live_state_has_an_exit() {
        for state in ALL_RUN_STATES {
            if !state.is_terminal() {
                assert!(
                    !state.allowed_targets().is_empty(),
                    "live run state `{}` is a dead end",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn run_state_parse_and_display_round_trip() {
        for state in ALL_RUN_STATES {
            assert_eq!(
                RunState::parse(state.as_str()),
                Some(state),
                "run state `{}` must round-trip through parse",
                state.as_str()
            );
        }
    }

    #[test]
    fn run_state_can_transition_to_agrees_with_the_table() {
        for from in ALL_RUN_STATES {
            for to in ALL_RUN_STATES {
                assert_eq!(
                    from.can_transition_to(to),
                    from.allowed_targets().contains(&to),
                    "run transition {} -> {} disagrees with allowed_targets",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn run_state_transition_to_accepts_exactly_the_table() {
        for from in ALL_RUN_STATES {
            for to in ALL_RUN_STATES {
                assert_eq!(
                    from.transition_to(to).is_ok(),
                    from.can_transition_to(to),
                    "run transition {} -> {} disagrees with can_transition_to",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn task_state_terminal_states_have_no_successors() {
        for state in ALL_TASK_STATES {
            if state.is_terminal() {
                assert!(
                    state.allowed_targets().is_empty(),
                    "terminal task state `{}` still has successors: {:?}",
                    state.as_str(),
                    state.allowed_targets()
                );
            }
        }
    }

    #[test]
    fn task_state_every_live_state_has_an_exit() {
        for state in ALL_TASK_STATES {
            if !state.is_terminal() {
                assert!(
                    !state.allowed_targets().is_empty(),
                    "live task state `{}` is a dead end",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn task_state_parse_and_display_round_trip() {
        for state in ALL_TASK_STATES {
            assert_eq!(
                TaskState::parse(state.as_str()),
                Some(state),
                "task state `{}` must round-trip through parse",
                state.as_str()
            );
        }
    }

    #[test]
    fn task_state_can_transition_to_agrees_with_the_table() {
        for from in ALL_TASK_STATES {
            for to in ALL_TASK_STATES {
                assert_eq!(
                    from.can_transition_to(to),
                    from.allowed_targets().contains(&to),
                    "task transition {} -> {} disagrees with allowed_targets",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn task_state_transition_to_accepts_exactly_the_table() {
        for from in ALL_TASK_STATES {
            for to in ALL_TASK_STATES {
                assert_eq!(
                    from.transition_to(to).is_ok(),
                    from.can_transition_to(to),
                    "task transition {} -> {} disagrees with can_transition_to",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn goal_state_terminal_states_have_no_successors() {
        for state in ALL_GOAL_STATES {
            if state.is_terminal() {
                assert!(
                    state.allowed_targets().is_empty(),
                    "terminal goal state `{}` still has successors: {:?}",
                    state.as_str(),
                    state.allowed_targets()
                );
            }
        }
    }

    #[test]
    fn goal_state_every_live_state_has_an_exit() {
        for state in ALL_GOAL_STATES {
            if !state.is_terminal() {
                assert!(
                    !state.allowed_targets().is_empty(),
                    "live goal state `{}` is a dead end",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn goal_state_parse_and_display_round_trip() {
        for state in ALL_GOAL_STATES {
            assert_eq!(
                GoalState::parse(state.as_str()),
                Some(state),
                "goal state `{}` must round-trip through parse",
                state.as_str()
            );
        }
    }

    #[test]
    fn goal_state_can_transition_to_agrees_with_the_table() {
        for from in ALL_GOAL_STATES {
            for to in ALL_GOAL_STATES {
                assert_eq!(
                    from.can_transition_to(to),
                    from.allowed_targets().contains(&to),
                    "goal transition {} -> {} disagrees with allowed_targets",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn goal_state_transition_to_accepts_exactly_the_table() {
        for from in ALL_GOAL_STATES {
            for to in ALL_GOAL_STATES {
                assert_eq!(
                    from.transition_to(to).is_ok(),
                    from.can_transition_to(to),
                    "goal transition {} -> {} disagrees with can_transition_to",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }
}
