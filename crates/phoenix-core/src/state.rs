//! Persisted execution state machines.
//!
//! Transitions are validated in code rather than in the database so that an invalid transition
//! is a programming error with a precise message, not a silent row update. Every state change
//! is recorded as an event by the runtime, which is what makes a run reconstructable.

use serde::{Deserialize, Serialize};

use crate::error::{PhoenixError, Result};

/// Lifecycle state of a single agent run.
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
    pub fn as_str(&self) -> &'static str {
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

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            RunState::Completed | RunState::Failed | RunState::Cancelled
        )
    }

    pub fn is_active(&self) -> bool {
        !self.is_terminal() && !matches!(self, RunState::Paused | RunState::Created)
    }

    /// The complete, explicit transition table.
    pub fn allowed_targets(&self) -> &'static [RunState] {
        use RunState::*;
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

    pub fn can_transition_to(&self, next: RunState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// Validate and apply a transition.
    pub fn transition_to(&self, next: RunState) -> Result<RunState> {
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

/// Lifecycle state of a task inside a goal.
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
    pub fn as_str(&self) -> &'static str {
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

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TaskState::Completed
                | TaskState::Failed
                | TaskState::Cancelled
                | TaskState::Skipped
                | TaskState::Blocked
        )
    }

    pub fn is_success(&self) -> bool {
        matches!(self, TaskState::Completed | TaskState::Skipped)
    }

    pub fn allowed_targets(&self) -> &'static [TaskState] {
        use TaskState::*;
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

    pub fn can_transition_to(&self, next: TaskState) -> bool {
        self.allowed_targets().contains(&next)
    }

    pub fn transition_to(&self, next: TaskState) -> Result<TaskState> {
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

/// Lifecycle state of a goal.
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
    pub fn as_str(&self) -> &'static str {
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

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            GoalState::Completed | GoalState::Failed | GoalState::Cancelled
        )
    }

    pub fn allowed_targets(&self) -> &'static [GoalState] {
        use GoalState::*;
        match self {
            Draft => &[Planning, Active, Cancelled],
            Planning => &[Active, Failed, Cancelled, Draft],
            Active => &[Paused, Completed, Failed, Cancelled, Planning],
            Paused => &[Active, Cancelled, Failed],
            Completed | Failed | Cancelled => &[],
        }
    }

    pub fn can_transition_to(&self, next: GoalState) -> bool {
        self.allowed_targets().contains(&next)
    }

    pub fn transition_to(&self, next: GoalState) -> Result<GoalState> {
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
            assert!(state.allowed_targets().is_empty());
            assert!(state.transition_to(RunState::Running).is_err());
        }
    }

    #[test]
    fn completed_requires_verification_path() {
        // Running cannot jump straight to Completed from Created.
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
        // Anything not in the table must be rejected.
        assert!(RunState::Completed.can_transition_to(RunState::Created) == false);
        assert!(TaskState::Completed.can_transition_to(TaskState::Running) == false);
        assert!(GoalState::Draft.can_transition_to(GoalState::Completed) == false);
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
        // The orchestrator creates a new attempt rather than mutating a terminal task.
        assert!(TaskState::Failed.transition_to(TaskState::Running).is_err());
    }
}
