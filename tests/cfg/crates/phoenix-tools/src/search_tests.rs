// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\search.rs
// original inline module name: tests

    use super::*;

    fn temp_tree() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() { println!(\"hi\"); }\n",
        )
        .unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn helper() {}\n").unwrap();
        std::fs::write(root.join("README.md"), "# Title\n").unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join("target/debug/artifact.bin"), "noise").unwrap();
        (dir, root)
    }

    #[test]
    fn finds_files_by_name_and_skips_the_build_directories() {
        let (_dir, root) = temp_tree();
        let matches = find_files(&[root.clone()], "main", 10);
        assert!(!matches.is_empty());
        assert!(matches[0].path.ends_with("main.rs"));
        assert!(
            !matches.iter().any(|m| m.path.contains("target")),
            "the build directory must not be searched"
        );
    }

    #[test]
    fn finds_nothing_for_a_query_that_does_not_match() {
        let (_dir, root) = temp_tree();
        assert!(find_files(&[root], "zzzznotthere", 10).is_empty());
    }

    #[test]
    fn greps_the_file_contents() {
        let (_dir, root) = temp_tree();
        let matches = grep_files(&[root], "println", 10).unwrap();
        assert_eq!(matches.len(), 1);
        assert!(matches[0].path.ends_with("main.rs"));
        assert_eq!(matches[0].line, 1);
    }

    #[test]
    fn an_invalid_pattern_is_reported() {
        let (_dir, root) = temp_tree();
        assert!(grep_files(&[root], "([unclosed", 10).is_err());
    }
