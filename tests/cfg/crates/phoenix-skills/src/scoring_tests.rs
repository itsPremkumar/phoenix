// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\scoring.rs
// original inline module name: tests

    use super::*;

    fn criteria(keywords: &[&str], excludes: &[&str]) -> ActivationCriteria {
        ActivationCriteria::default()
            .with_keywords(keywords)
            .with_exclude_keywords(excludes)
    }

    #[test]
    fn a_matching_keyword_activates_the_skill() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard of open commitments",
            &criteria(&["commitment", "digest"], &[]),
            "please give me a commitment digest",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.is_active());
        assert!(score.score >= KEYWORD_EXACT_SCORE * 2);
        assert!(score.matched_keywords.contains(&"commitment".to_string()));
    }

    #[test]
    fn a_veto_keyword_forces_the_score_to_zero() {
        let score = score_skill(
            "coding",
            "edit source files",
            &criteria(&["code", "edit"], &["code"]),
            "please edit the code",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.vetoed);
        assert_eq!(score.score, 0);
        assert!(!score.is_active());
    }

    #[test]
    fn the_criteria_only_strategy_ignores_the_name() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard",
            &ActivationCriteria::default(),
            "tell me about a commitment digest",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn the_name_and_description_strategy_is_a_rescue_not_a_compromise() {
        let score = score_skill(
            "commitment-digest",
            "compose a dashboard of open commitments",
            &ActivationCriteria::default(),
            "tell me about a commitment digest",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(score.is_active());
        // The fallback is capped, so it can never outrank a curated keyword on its own.
        assert!(score.score <= MAX_FALLBACK_SCORE);
    }

    #[test]
    fn a_curated_keyword_outranks_the_name_fallback() {
        let curated = score_skill(
            "helper",
            "a helper",
            &criteria(&["digest"], &[]),
            "digest",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(curated.score >= KEYWORD_EXACT_SCORE);
    }

    #[test]
    fn a_multi_word_keyword_matches_as_a_phrase() {
        let score = score_skill(
            "tech-debt-tracker",
            "track technical debt",
            &criteria(&["tech debt"], &[]),
            "we have some tech debt to pay down",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(score.is_active());
        assert_eq!(score.matched_keywords, vec!["tech debt"]);
    }

    #[test]
    fn a_phrase_does_not_match_inside_a_longer_word() {
        let score = score_skill(
            "x",
            "x",
            &criteria(&["pr"], &[]),
            "the program is running",
            &ActivationStrategy::CriteriaOnly,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn the_stop_words_do_not_activate_a_skill() {
        let score = score_skill(
            "the commit helper",
            "a helper for tasks",
            &ActivationCriteria::default(),
            "the are here",
            &ActivationStrategy::NameAndDescription,
        );
        assert!(!score.is_active());
    }

    #[test]
    fn the_disabled_strategy_never_activates() {
        let score = score_skill(
            "anything",
            "anything",
            &criteria(&["anything"], &[]),
            "anything",
            &ActivationStrategy::Disabled,
        );
        assert!(!score.is_active());
        assert_eq!(score.score, 0);
    }

    #[test]
    fn the_third_party_strategy_is_scored_by_its_owner() {
        let score = score_skill(
            "anything",
            "anything",
            &criteria(&["anything"], &[]),
            "anything",
            &ActivationStrategy::ThirdParty {
                extension_id: "acme".to_string(),
            },
        );
        assert!(!score.is_active());
        assert!(score.reasons[0].contains("acme"));
    }

    #[test]
    fn selection_is_stable_and_best_first() {
        let skills = vec![
            (
                "b-skill".to_string(),
                "second".to_string(),
                criteria(&["alpha"], &[]),
            ),
            (
                "a-skill".to_string(),
                "first".to_string(),
                criteria(&["alpha", "beta"], &[]),
            ),
        ];
        let selected = select_activated(&skills, "alpha beta", &ActivationStrategy::CriteriaOnly);
        assert_eq!(selected[0].name, "a-skill");
        assert_eq!(selected[1].name, "b-skill");
    }
