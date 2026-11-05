//! The subagent lifecycle state machine.
//!
//! A subagent run walks one path from creation to close:
//!
//! ```text
//! created -> routed -> authorized -> ready -> running -> verifying
//!     -> completed -> closed
//! ```
//!
//! with `failed` and `cancelled` reachable from any live state, `paused` as a
//! hold that releases back to `running`, and `resumed` as the re-entry that
//! takes a finished-but-not-closed run back to `running`. Only the runtime may
//! transition a run; the table here is the single authority on what is legal,
//! and every transition is recorded as an event by the caller.
//!
//! `closed` is the state every run ends in exactly once. Closing releases the
//! run's budget slots and makes the record immutable history; a closed run can
//! be listed and inspected but never executed, resumed or cancelled again.

use serde::{Deserialize, Serialize};

use crate::error::{SubagentError, SubagentResult};

/// Lifecycle state of one subagent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentState {
    /// The spawn request was accepted and the record persisted. Nothing runs yet.
    Created,
    /// A strategy routed the run: profile, model route and execution mode chosen.
    Routed,
    /// The budget was intersected with the parent's and the toolset narrowed.
    Authorized,
    /// Queued behind the runtime's concurrency limit; a permit will start it.
    Ready,
    /// An executor holds the run and is working.
    Running,
    /// The executor returned and a verifier is judging the result.
    Verifying,
    /// The result was promoted. The run stays resumable until it is closed.
    Completed,
    /// The executor reported a failure. Resumable until closed.
    Failed,
    /// A cancellation (own, parent cascade or close) ended the run. Resumable
    /// until closed, because a cancelled run may still hold useful context.
    Cancelled,
    /// A human or an operator policy parked the run; `resume` or `cancel` moves it.
    Paused,
    /// The run was taken up again after `completed`, `failed`, `cancelled` or
    /// `paused`. Its history stays; a new attempt begins.
    Resumed,
    /// Terminal history. Immutable, non-executable, non-resumable.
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

    /// The complete, explicit transition table. Anything not listed is refused.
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

    /// Whether the transition is legal.
    pub fn can_transition_to(&self, next: SubagentState) -> bool {
        self.allowed_targets().contains(&next)
    }

    /// Whether the run holds budget slots: it is live enough that its slots must
    /// not be handed to another child.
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

    /// Whether a `resume` may pick the run back up: finished or stopped, but
    /// history not yet sealed by a close.
    pub fn is_resumable(&self) -> bool {
        matches!(
            self,
            SubagentState::Completed
                | SubagentState::Failed
                | SubagentState::Cancelled
                | SubagentState::Paused
        )
    }

    /// Whether the run reached its final history state.
    pub fn is_terminal(&self) -> bool {
        matches!(self, SubagentState::Closed)
    }

    /// Whether the run produced a result worth collecting.
    pub fn has_result(&self) -> bool {
        matches!(self, SubagentState::Completed)
    }

    /// Validate and describe one transition, or name the refusal.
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
