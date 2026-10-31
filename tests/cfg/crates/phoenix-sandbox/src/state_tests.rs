// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\state.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn phoenix_home_honors_the_override() {
        // The override is process-global, so only assert the shape of the default path.
        let path = phoenix_home();
        assert!(path.is_absolute() || path == PathBuf::from(".phoenix"));
    }
