// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\personality.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_neutral_name_resolves_to_no_overlay() {
        for name in ["", "none", "default", "neutral", "NONE"] {
            assert_eq!(resolve(name, &BTreeMap::new()).unwrap(), None);
        }
    }

    #[test]
    fn a_builtin_name_resolves_to_its_overlay() {
        let overlay = resolve("concise", &BTreeMap::new()).unwrap().unwrap();
        assert!(overlay.contains("few words"));
    }

    #[test]
    fn a_builtin_name_is_case_insensitive() {
        assert!(resolve("CONCISE", &BTreeMap::new()).unwrap().is_some());
    }

    #[test]
    fn an_unknown_name_is_an_error() {
        let error = resolve("grumpy", &BTreeMap::new()).unwrap_err();
        assert!(error.contains("grumpy"));
        assert!(error.contains("concise"));
    }

    #[test]
    fn a_user_defined_personality_replaces_a_builtin() {
        let mut user = BTreeMap::new();
        user.insert("concise".to_string(), "Only the code.".to_string());
        let overlay = resolve("concise", &user).unwrap().unwrap();
        assert_eq!(overlay, "Only the code.");
    }

    #[test]
    fn a_user_defined_personality_may_be_new() {
        let mut user = BTreeMap::new();
        user.insert("terse".to_string(), "Say less.".to_string());
        assert_eq!(resolve("terse", &user).unwrap().unwrap(), "Say less.");
    }

    #[test]
    fn the_catalogue_merges_the_operator_entries() {
        let mut user = BTreeMap::new();
        user.insert("terse".to_string(), "Say less.".to_string());
        let catalogue = catalogue(&user);
        assert!(catalogue.iter().any(|p| p.name == "terse"));
        assert!(catalogue.iter().any(|p| p.name == "concise"));
    }

    #[test]
    fn every_builtin_has_a_description_and_an_overlay() {
        for personality in builtin_personalities() {
            assert!(!personality.description.is_empty(), "{}", personality.name);
            assert!(
                !personality.system_prompt.is_empty(),
                "{}",
                personality.name
            );
        }
