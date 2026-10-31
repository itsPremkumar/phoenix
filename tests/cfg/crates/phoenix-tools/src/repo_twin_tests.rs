// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\repo_twin.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    fn tree(root: &Path) {
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("README.md"), "hello\n").unwrap();
    }

    #[test]
    fn a_write_is_previewed_without_touching_the_tree() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let report = preview(
            root,
            &[ProposedWrite::new(
                "src/main.rs",
                "fn main() { println!(); }\n",
            )],
            &[],
            &TwinLimits::default(),
        )
        .unwrap();
        assert_eq!(report.changes.len(), 1);
        assert_eq!(report.changes[0].kind, ChangeKind::Modified);
        assert!(!report.working_tree_touched);
        // The real tree still holds the original.
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    #[test]
    fn a_new_file_is_an_addition_and_a_removed_one_is_a_removal() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let report = preview(
            root,
            &[ProposedWrite::new("src/new.rs", "pub fn new() {}\n")],
            &["README.md".to_string()],
            &TwinLimits::default(),
        )
        .unwrap();
        let added = report
            .changes
            .iter()
            .find(|change| change.path == "src/new.rs")
            .unwrap();
        assert_eq!(added.kind, ChangeKind::Added);
        let removed = report
            .changes
            .iter()
            .find(|change| change.path == "README.md")
            .unwrap();
        assert_eq!(removed.kind, ChangeKind::Removed);
    }

    #[test]
    fn a_path_that_climbs_out_is_refused() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let shadow = Shadow::create(root, &TwinLimits::default()).unwrap();
        assert!(shadow.write("../escape.rs", "x").is_err());
        assert!(shadow.write("/etc/passwd", "x").is_err());
        let _ = shadow.cleanup();
    }

    #[test]
    fn the_shadow_is_removed_after_a_preview() {
        fn shadows() -> usize {
            std::fs::read_dir(std::env::temp_dir())
                .unwrap()
                .filter(|entry| {
                    entry
                        .as_ref()
                        .ok()
                        .map(|entry| entry.file_name().to_string_lossy().to_string())
                        .map(|name| name.starts_with("phoenix-twin-"))
                        .unwrap_or(false)
                })
                .count()
        }
        let dir = tempdir().unwrap();
        let root = dir.path();
        tree(root);
        let before = shadows();
        preview(root, &[], &[], &TwinLimits::default()).unwrap();
        assert_eq!(before, shadows());
