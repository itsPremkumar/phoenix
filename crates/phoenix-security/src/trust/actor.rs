//! Actor binding.
//!
//! A run acts for somebody. The actor is persisted with the run, and the resume path
//! requires an **exact** match — including the difference between "there is no actor"
//! and "the actor is nobody". A comparison that treats those two as equal is a hole:
//! a run with no actor can be resumed by anyone, and a run with a specific actor can be
//! resumed by a different one.
//!
//! The comparison lives here so that every layer that checks it uses the same rule. The
//! capability host repeats the check as defence in depth, because a check that exists in
//! one place is a check that can be skipped.

use serde::{Deserialize, Serialize};

/// The actor a run acts for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorBinding {
    /// The authenticated user, if the run was authenticated as one.
    pub user_id: Option<String>,
}

impl ActorBinding {
    /// A binding for an authenticated user.
    pub fn user(user_id: impl Into<String>) -> Self {
        Self {
            user_id: Some(user_id.into()),
        }
    }

    /// A binding for a run with no authenticated user.
    pub fn anonymous() -> Self {
        Self { user_id: None }
    }

    /// Whether this binding is the same actor as another.
    ///
    /// The comparison is exact. `None` is not the same as `Some("")`, and neither is the
    /// same as `Some("user-1")`.
    pub fn matches(&self, other: &ActorBinding) -> bool {
        self.user_id == other.user_id
    }

    /// Whether a resume may continue a run bound to this actor.
    pub fn may_resume(&self, resuming: &ActorBinding) -> bool {
        self.matches(resuming)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_actor_matches() {
        let actor = ActorBinding::user("user-1");
        assert!(actor.matches(&ActorBinding::user("user-1")));
    }

    #[test]
    fn a_different_actor_does_not_match() {
        let actor = ActorBinding::user("user-1");
        assert!(!actor.matches(&ActorBinding::user("user-2")));
    }

    #[test]
    fn an_anonymous_run_is_not_anonymous_for_somebody_else() {
        // The exactness that matters: a run with no actor is not resumable by a run
        // with an actor, and the other way round.
        let anonymous = ActorBinding::anonymous();
        assert!(!anonymous.matches(&ActorBinding::user("user-1")));
        assert!(!ActorBinding::user("user-1").matches(&anonymous));
        assert!(anonymous.matches(&ActorBinding::anonymous()));
    }

    #[test]
    fn an_empty_user_id_is_not_the_same_as_no_user_id() {
        let empty = ActorBinding::user("");
        assert!(!empty.matches(&ActorBinding::anonymous()));
        assert!(!empty.matches(&ActorBinding::user("user-1")));
    }

    #[test]
    fn a_run_may_only_be_resumed_by_its_own_actor() {
        let actor = ActorBinding::user("user-1");
        assert!(actor.may_resume(&ActorBinding::user("user-1")));
        assert!(!actor.may_resume(&ActorBinding::user("user-2")));
    }
}
