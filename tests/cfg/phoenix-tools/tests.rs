    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_valid_json_file_passes() {
        let verdict = check(&PathBuf::from("a.json"), "{\"a\": 1}");
        assert_eq!(verdict, Verdict::Valid);
        assert!(verdict.allows());
    }

    #[test]
    fn a_broken_json_file_is_refused_with_its_reason() {
        let verdict = check(&PathBuf::from("a.json"), "{\"a\": ");
        assert!(matches!(verdict, Verdict::Invalid(_)));
        assert!(!verdict.allows());
    }

    #[test]
    fn a_valid_toml_file_passes() {
        let verdict = check(&PathBuf::from("a.toml"), "a = 1\n");
        assert_eq!(verdict, Verdict::Valid);
    }

    #[test]
    fn a_format_that_is_not_checked_is_never_reported_as_valid() {
        let verdict = check(&PathBuf::from("a.py"), "def broken(:\n");
        assert_eq!(verdict.as_str(), "not_checked");
        assert!(verdict.allows());
    }
}

