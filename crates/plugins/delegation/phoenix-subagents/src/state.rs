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

    // Exhaustive property tests over the 12-state subagent lifecycle. The
    // variant list names every state; adding one means extending it.

    const ALL_SUBAGENT_STATES: [SubagentState; 12] = [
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
    ];

    #[test]
    fn subagent_terminal_states_have_no_successors() {
        for state in ALL_SUBAGENT_STATES {
            if state.is_terminal() {
                assert!(
                    state.allowed_targets().is_empty(),
                    "terminal subagent state `{}` still has successors: {:?}",
                    state.as_str(),
                    state.allowed_targets()
                );
            }
        }
    }

    #[test]
    fn subagent_every_live_state_has_an_exit() {
        for state in ALL_SUBAGENT_STATES {
            if !state.is_terminal() {
                assert!(
                    !state.allowed_targets().is_empty(),
                    "live subagent state `{}` is a dead end",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn subagent_parse_and_display_round_trip() {
        for state in ALL_SUBAGENT_STATES {
            let displayed = state.to_string();
            assert_eq!(
                SubagentState::parse(&displayed),
                Some(state),
                "subagent state `{displayed}` must round-trip through parse"
            );
        }
    }

    #[test]
    fn subagent_can_transition_to_agrees_with_the_table() {
        for from in ALL_SUBAGENT_STATES {
            for to in ALL_SUBAGENT_STATES {
                assert_eq!(
                    from.can_transition_to(to),
                    from.allowed_targets().contains(&to),
                    "subagent transition {} -> {} disagrees with allowed_targets",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn subagent_transition_accepts_exactly_the_table() {
        for from in ALL_SUBAGENT_STATES {
            for to in ALL_SUBAGENT_STATES {
                assert_eq!(
                    from.transition(to).is_ok(),
                    from.can_transition_to(to),
                    "subagent transition {} -> {} disagrees with can_transition_to",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn subagent_every_state_is_reachable_from_created() {
        let mut reached = vec![SubagentState::Created];
        let mut queue = std::collections::VecDeque::from([SubagentState::Created]);
        while let Some(state) = queue.pop_front() {
            for &next in state.allowed_targets() {
                if !reached.contains(&next) {
                    reached.push(next);
                    queue.push_back(next);
                }
            }
        }
        for state in ALL_SUBAGENT_STATES {
            assert!(
                reached.contains(&state),
                "subagent state `{}` is unreachable from `created`",
                state.as_str()
            );
        }
    }

    #[test]
    fn subagent_terminal_state_is_sealed() {
        assert!(
            ALL_SUBAGENT_STATES
                .iter()
                .any(|state| state.is_terminal()),
            "the subagent lifecycle must have at least one terminal state"
        );
        for from in ALL_SUBAGENT_STATES {
            if !from.is_terminal() {
                continue;
            }
            for to in ALL_SUBAGENT_STATES {
                assert!(
                    !from.can_transition_to(to),
                    "terminal subagent state `{}` can still move to `{}`",
                    from.as_str(),
                    to.as_str()
                );
                assert!(
                    from.transition(to).is_err(),
                    "terminal subagent state `{}` accepted a transition to `{}`",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }
}
