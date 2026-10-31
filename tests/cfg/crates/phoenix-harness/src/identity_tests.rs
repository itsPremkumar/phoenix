// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-harness\src\identity.rs
// original inline module name: tests

    use super::*;

    fn identity(model: &str) -> RunIdentity {
        RunIdentity::of(
            "demo",
            "phoenix",
            1,
            &["agg"],
            None,
            "",
            "all",
            &BTreeMap::from([("a".to_string(), vec!["a/1".to_string()])]),
            "phoenix",
            model,
            "",
        )
    }

    #[test]
    fn a_committed_identity_verifies_itself() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").commit(dir.path()).unwrap();
        identity("model-a").verify(dir.path()).unwrap();
    }

    #[test]
    fn a_different_model_is_refused_with_the_difference_named() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").commit(dir.path()).unwrap();
        let error = identity("model-b").verify(dir.path()).unwrap_err();
        assert!(error.to_string().contains("improver model"));
        assert!(error.to_string().contains("model-a"));
        assert!(error.to_string().contains("model-b"));
    }

    #[test]
    fn a_fresh_directory_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        identity("model-a").verify(dir.path()).unwrap();
    }

    #[test]
    fn an_unreadable_identity_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(RunIdentity::path(dir.path()), "not json").unwrap();
        assert!(identity("model-a").verify(dir.path()).is_err());
    }
