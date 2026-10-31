// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\documents.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_path_outside_the_workspace_is_refused() {
        let root = Path::new("/workspace");
        assert!(resolve(root, &json!({"path": "../secret"})).is_err());
        assert!(resolve(root, &json!({"path": "/etc/passwd"})).is_err());
        assert!(resolve(root, &json!({"path": "docs/a.md"})).is_ok());
    }

    #[test]
    fn a_missing_path_is_refused() {
        assert!(resolve(Path::new("/workspace"), &json!({})).is_err());
    }
