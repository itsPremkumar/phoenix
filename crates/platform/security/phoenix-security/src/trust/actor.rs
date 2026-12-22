use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorBinding {
    pub user_id: Option<String>,
}

impl ActorBinding {
    pub fn user(user_id: impl Into<String>) -> Self {
        Self {
            user_id: Some(user_id.into()),
        }
    }

    #[must_use]
    pub fn anonymous() -> Self {
        Self { user_id: None }
    }

    #[must_use]
    pub fn matches(&self, other: &ActorBinding) -> bool {
        self.user_id == other.user_id
    }

    #[must_use]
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
