use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentState {
    Created,
    Routed,
    Authorized,
    Ready,
    Running,
    Verifying,
    Completed,
    Failed,
    Cancelled,
    Paused,
    Resumed,
    Closed,
}

impl SubagentState {
    pub fn as_str(&self) -> &'static str {
        match self {
            SubagentState::Created => "created",
            SubagentState::Routed => "routed",
            SubagentState::Authorized => "authorized",
            SubagentState::Ready => "ready",
            SubagentState::Running => "running",
            SubagentState::Verifying => "verifying",
            SubagentState::Completed => "completed",
            SubagentState::Failed => "failed",
            SubagentState::Cancelled => "cancelled",
            SubagentState::Paused => "paused",
            SubagentState::Resumed => "resumed",
            SubagentState::Closed => "closed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim() {
            "created" => SubagentState::Created,
            "routed" => SubagentState::Routed,
            "authorized" => SubagentState::Authorized,
            "ready" => SubagentState::Ready,
            "running" => SubagentState::Running,
            "verifying" => SubagentState::Verifying,
            "completed" => SubagentState::Completed,
            "failed" => SubagentState::Failed,
            "cancelled" => SubagentState::Cancelled,
            "paused" => SubagentState::Paused,
            "resumed" => SubagentState::Resumed,
            "closed" => SubagentState::Closed,
            _ => return None,
        })
    }

    pub fn allowed_targets(&self) -> &'static [SubagentState] {
        match self {
            SubagentState::Created => &[
                SubagentState::Routed,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Routed => &[
                SubagentState::Authorized,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Authorized => &[
                SubagentState::Ready,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Ready => &[
                SubagentState::Running,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Running => &[
                SubagentState::Verifying,
                SubagentState::Completed,
                SubagentState::Failed,
                SubagentState::Paused,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Verifying => &[
                SubagentState::Completed,
                SubagentState::Failed,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Completed => &[SubagentState::Resumed, SubagentState::Closed],
            SubagentState::Failed => &[SubagentState::Resumed, SubagentState::Closed],
            SubagentState::Cancelled => &[SubagentState::Resumed, SubagentState::Closed],
            SubagentState::Paused => &[
                SubagentState::Resumed,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Resumed => &[
                SubagentState::Running,
                SubagentState::Cancelled,
                SubagentState::Closed,
            ],
            SubagentState::Closed => &[],
        }
    }

    pub fn can_transition_to(&self, next: SubagentState) -> bool {
        self.allowed_targets().contains(&next)
    }

    pub fn holds_budget(&self) -> bool {
        matches!(
            self,
            SubagentState::Created
                | SubagentState::Routed
                | SubagentState::Authorized
                | SubagentState::Ready
                | SubagentState::Running
                | SubagentState::Verifying
                | SubagentState::Resumed
        )
    }

    pub fn is_resumable(&self) -> bool {
        matches!(
            self,
            SubagentState::Completed
                | SubagentState::Failed
                | SubagentState::Cancelled
                | SubagentState::Paused
        )
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, SubagentState::Closed)
    }

    pub fn has_result(&self) -> bool {
        matches!(self, SubagentState::Completed)
    }

    pub fn transition(&self, next: SubagentState) -> SubagentResult<SubagentState> {
        if self.can_transition_to(next) {
            Ok(next)
        } else {
            Err(SubagentError::IllegalTransition {
                from: self.as_str().to_string(),
                to: next.as_str().to_string(),
                reason: format!(
                    "allowed targets are: {}",
                    self.allowed_targets()
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            })
        }
    }
}

impl std::fmt::Display for SubagentState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_happy_path_walks_created_to_closed() {
        let mut state = SubagentState::Created;
        for next in [
            SubagentState::Routed,
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
            SubagentState::Verifying,
            SubagentState::Completed,
            SubagentState::Closed,
        ] {
            state = state.transition(next).expect("the happy path is legal");
        }
        assert_eq!(state, SubagentState::Closed);
        assert!(state.is_terminal());
        assert!(state.allowed_targets().is_empty());
    }

    #[test]
    fn closed_refuses_everything() {
        for next in [
            SubagentState::Running,
            SubagentState::Resumed,
            SubagentState::Completed,
            SubagentState::Closed,
        ] {
            let error = SubagentState::Closed
                .transition(next)
                .expect_err("closed is immutable history");
            assert!(error.to_string().contains("illegal transition"), "{error}");
        }
    }

    #[test]
    fn resumable_states_reenter_through_resumed_then_running() {
        for from in [
            SubagentState::Completed,
            SubagentState::Failed,
            SubagentState::Cancelled,
            SubagentState::Paused,
        ] {
            assert!(from.is_resumable(), "{} must be resumable", from);
            assert!(from.can_transition_to(SubagentState::Resumed));
            assert!(SubagentState::Resumed.can_transition_to(SubagentState::Running));
        }
        assert!(!SubagentState::Running.is_resumable());
        assert!(!SubagentState::Closed.is_resumable());
    }

    #[test]
    fn live_states_hold_budget_and_terminal_ones_do_not() {
        assert!(SubagentState::Ready.holds_budget());
        assert!(SubagentState::Verifying.holds_budget());
        assert!(!SubagentState::Completed.holds_budget());
        assert!(!SubagentState::Closed.holds_budget());
        assert!(!SubagentState::Failed.holds_budget());
    }

    #[test]
    fn states_round_trip_through_their_words() {
        for state in [
            SubagentState::Created,
            SubagentState::Routed,
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
            SubagentState::Verifying,
            SubagentState::Completed,
            SubagentState::Failed,
            SubagentState::Cancelled,
            SubagentState::Paused,
            SubagentState::Resumed,
            SubagentState::Closed,
        ] {
            assert_eq!(SubagentState::parse(state.as_str()), Some(state));
        }
        assert_eq!(SubagentState::parse("flying"), None);
    }
}
