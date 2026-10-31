// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\utility.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    fn jail() -> (tempfile::TempDir, PathJail) {
        let root = tempdir().unwrap();
        let jail = PathJail::single(root.path()).unwrap();
        (root, jail)
    }

    #[test]
    fn filesystem_utilities_round_trip_inside_the_jail() {
        let (root, jail) = jail();
        std::fs::write(root.path().join("one.txt"), b"hello").unwrap();

        assert!(!execute(FS_STAT_TOOL, &json!({"path":"one.txt"}), Some(&jail)).is_error);
        let checksum = execute(FS_CHECKSUM_TOOL, &json!({"path":"one.txt"}), Some(&jail));
        assert!(!checksum.is_error);
        assert!(checksum.content.contains("sha256 "));
        assert!(
            !execute(
                FS_MOVE_TOOL,
                &json!({"from":"one.txt","to":"three.txt"}),
                Some(&jail)
            )
            .is_error
        );
        assert!(root.path().join("three.txt").exists());
        assert!(!root.path().join("one.txt").exists());
        assert!(!execute(FS_DELETE_TOOL, &json!({"path":"three.txt"}), Some(&jail)).is_error);

        // Every path helper is jailed.
        for tool in [FS_STAT_TOOL, FS_DELETE_TOOL, FS_CHECKSUM_TOOL] {
            let output = execute(tool, &json!({"path":"../outside"}), Some(&jail));
            assert!(output.is_error, "{tool} accepted an escaping path");
        }
