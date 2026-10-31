// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\selection.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_preference_follows_its_user() {
        let mut preferences = ModelPreferences::new();
        preferences.set(UserModelPreference::new("user-1", "the-good-model"));
        assert_eq!(
            preferences.get("user-1").map(|p| p.model_id.as_str()),
            Some("the-good-model")
        );
        assert!(preferences.get("user-2").is_none());
    }

    #[test]
    fn a_second_choice_replaces_the_first() {
        let mut preferences = ModelPreferences::new();
        preferences.set(UserModelPreference::new("user-1", "first"));
        preferences.set(UserModelPreference::new("user-1", "second"));
        assert_eq!(preferences.all().len(), 1);
        assert_eq!(preferences.get("user-1").unwrap().model_id, "second");
    }

    #[test]
    fn an_unrestricted_policy_allows_anything() {
        let policy = ModelSelectionPolicy::unrestricted();
        assert!(policy.allows("anything"));
        assert_eq!(
            policy
                .resolve(Some(&UserModelPreference::new("u", "anything")))
                .unwrap(),
            Some("anything")
        );
    }

    #[test]
    fn a_restricted_policy_refuses_a_model_the_user_may_not_choose() {
        let policy = ModelSelectionPolicy::restricted(["allowed-model".to_string()]);
        assert!(policy.allows("allowed-model"));
        assert!(!policy.allows("forbidden-model"));
        // The refusal is an error, not a silent redirect.
        let error = policy
            .resolve(Some(&UserModelPreference::new("u", "forbidden-model")))
            .unwrap_err();
        assert_eq!(
            error,
            SelectionError::NotAllowed {
                model_id: "forbidden-model".to_string()
            }
        );
    }

    #[test]
    fn a_user_without_a_preference_gets_the_default() {
        let policy = ModelSelectionPolicy {
            selectable: ["a".to_string()].into_iter().collect(),
            default_model: Some("a".to_string()),
        };
        assert_eq!(policy.resolve(None).unwrap(), Some("a"));
    }

    #[test]
    fn a_user_without_a_preference_and_without_a_default_gets_nothing() {
        let policy = ModelSelectionPolicy::unrestricted();
        assert_eq!(policy.resolve(None).unwrap(), None);
    }
