// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-trust\src\actor.rs
// original inline module name: tests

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
