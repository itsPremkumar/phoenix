// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\test_runner.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn detects_only_fixed_allowlisted_commands() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Cargo.toml"), "[package]\nname='sample'\n").unwrap();
        let detected = detect(root.path(), &["cargo".into()]).unwrap();
        assert_eq!(detected.program, "cargo");
        assert_eq!(detected.args, vec!["test".to_owned()]);
        assert!(detect(root.path(), &["git".into()]).is_none());
    }

    #[test]
    fn node_detection_requires_a_test_script_and_lockfile_for_pnpm() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("package.json"), r#"{"scripts":{"test":"node test.js"}}"#).unwrap();
        std::fs::write(root.path().join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
        assert_eq!(detect(root.path(), &["pnpm".into()]).unwrap().program, "pnpm");
        assert!(detect(root.path(), &["git".into()]).is_none());
