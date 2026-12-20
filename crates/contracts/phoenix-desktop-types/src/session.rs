//! Session lifecycle, observation envelopes and externally visible status.

use serde::{Deserialize, Serialize};

use crate::error::ControlError;
use crate::observation::ObservationId;

/// Lifecycle state of one desktop control session.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// No session is running.
    #[default]
    Idle,
    /// Actions may execute.
    Active,
    /// Actions are parked after physical takeover.
    Paused,
    /// A destructive action waits for a local confirmation.
    Reviewing,
    /// A human is editing the plan or the HUD annotation.
    Editing,
    /// The session is over; no further transitions are allowed.
    Terminated,
}

impl SessionState {
    /// True when no further transition can be applied.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Terminated)
    }

    /// The transition table of the session state machine.
    fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::Idle | Self::Paused | Self::Editing,
                Self::Active | Self::Terminated
            ) | (
                Self::Active,
                Self::Paused | Self::Reviewing | Self::Editing | Self::Terminated
            ) | (
                Self::Reviewing,
                Self::Active | Self::Editing | Self::Terminated
            )
        )
    }
}

/// The observation an action was planned against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// Observation the plan was made from.
    pub observation_id: ObservationId,
    /// Monotonic revision of the plan.
    pub revision: u64,
}

/// The session's externally visible status.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Current lifecycle state.
    pub state: SessionState,
    /// Monotonic revision, bumped on every transition.
    pub revision: u64,
    /// Review prompt identifier while `state` is [`SessionState::Reviewing`].
    pub review_id: Option<u64>,
}

impl Status {
    /// Apply `next`, bumping the revision and assigning a review id when
    /// entering [`SessionState::Reviewing`].
    ///
    /// The review id is the post-transition revision, so it increases
    /// monotonically within one session and cannot be reused.
    ///
    /// # Errors
    ///
    /// Returns [`ControlError::InvalidRequest`] when the transition is not
    /// allowed from the current state.
    pub fn transition(&mut self, next: SessionState) -> Result<(), ControlError> {
        if !self.state.can_transition_to(next) {
            return Err(ControlError::InvalidRequest(format!(
                "cannot transition from {:?} to {:?}",
                self.state, next
            )));
        }
        self.state = next;
        self.revision = self.revision.saturating_add(1);
        self.review_id = match next {
            SessionState::Reviewing => Some(self.revision),
            _ => None,
        };
        Ok(())
    }
}

/// How a local review ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOutcome {
    /// A physical confirm cleared the review.
    Confirmed,
    /// The review was cancelled.
    Cancelled,
    /// The review deadline expired.
    TimedOut,
}

#[cfg(test)]
mod tests {
    use super::{Envelope, ReviewOutcome, SessionState, Status};
    use crate::error::ControlError;
    use crate::observation::ObservationId;

    #[test]
    fn every_session_state_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let states = [
            SessionState::Idle,
            SessionState::Active,
            SessionState::Paused,
            SessionState::Reviewing,
            SessionState::Editing,
            SessionState::Terminated,
        ];
        for state in states {
            let json = serde_json::to_string(&state)?;
            let back: SessionState = serde_json::from_str(&json)?;
            assert_eq!(back, state);
        }
        Ok(())
    }

    #[test]
    fn entering_reviewing_bumps_the_revision_and_sets_the_review_id() -> Result<(), ControlError> {
        let mut status = Status::default();
        assert_eq!(status.revision, 0);
        status.transition(SessionState::Active)?;
        status.transition(SessionState::Reviewing)?;
        assert_eq!(status.state, SessionState::Reviewing);
        assert_eq!(status.revision, 2);
        assert_eq!(status.review_id, Some(2));
        status.transition(SessionState::Active)?;
        assert_eq!(status.review_id, None);
        assert_eq!(status.revision, 3);
        Ok(())
    }

    #[test]
    fn a_terminated_session_refuses_further_transitions() -> Result<(), ControlError> {
        let mut status = Status::default();
        status.transition(SessionState::Terminated)?;
        assert!(status.state.is_terminal());
        let result = status.transition(SessionState::Active);
        assert!(matches!(result, Err(ControlError::InvalidRequest(_))));
        Ok(())
    }

    #[test]
    fn paused_sessions_resume_only_to_active() -> Result<(), ControlError> {
        let mut status = Status::default();
        status.transition(SessionState::Active)?;
        status.transition(SessionState::Paused)?;
        assert!(status.transition(SessionState::Reviewing).is_err());
        status.transition(SessionState::Active)?;
        Ok(())
    }

    #[test]
    fn envelope_and_review_outcome_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        let envelope = Envelope {
            observation_id: ObservationId(42),
            revision: 3,
        };
        let json = serde_json::to_string(&envelope)?;
        let back: Envelope = serde_json::from_str(&json)?;
        assert_eq!(back, envelope);

        let outcome = ReviewOutcome::TimedOut;
        let json = serde_json::to_string(&outcome)?;
        let back: ReviewOutcome = serde_json::from_str(&json)?;
        assert_eq!(back, outcome);
        Ok(())
    }
}
