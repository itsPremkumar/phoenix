// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\loader.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_title_becomes_a_slug() {
        assert_eq!(slugify("Code Review Assistant"), "code-review-assistant");
        assert_eq!(slugify("  "), "untitled-recipe");
        assert_eq!(slugify("A/B: C"), "a-b-c");
    }

    #[test]
    fn an_identifier_is_stable_for_a_path() {
        let first = short_id_from_path(Path::new("/tmp/a.yaml"));
        let second = short_id_from_path(Path::new("/tmp/a.yaml"));
        assert_eq!(first, second);
        assert_ne!(first, short_id_from_path(Path::new("/tmp/b.yaml")));
    }

    #[test]
    fn a_saved_recipe_can_be_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe =
            Recipe::from_content("title: My Recipe\ndescription: D\nprompt: P\n").expect("parses");
        let path = save_recipe(&recipe, dir.path()).expect("saves");
        assert!(path.exists());
        let file = read_recipe_file(&path).expect("reads");
        let round_tripped = Recipe::from_content(&file.content).expect("parses");
        assert_eq!(round_tripped.title, "My Recipe");
    }

    #[test]
    fn saving_twice_does_not_overwrite() {
        let dir = tempfile::tempdir().expect("tempdir");
        let recipe =
            Recipe::from_content("title: Same\ndescription: D\nprompt: P\n").expect("parses");
        let first = save_recipe(&recipe, dir.path()).expect("saves");
        let second = save_recipe(&recipe, dir.path()).expect("saves");
        assert_ne!(first, second);
    }

    #[test]
    fn a_symbolic_link_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("real.yaml");
        std::fs::write(&target, "title: T\ndescription: D\nprompt: P\n").expect("write");
        let link = dir.path().join("link.yaml");
        #[cfg(windows)]
        {
            // Symlink creation needs a privilege on Windows, so the test is skipped there
            // when the link cannot be made.
            if std::os::windows::fs::symlink_file(&target, &link).is_err() {
                return;
            }
        }
        #[cfg(not(windows))]
        std::os::unix::fs::symlink(&target, &link).expect("link");
        let error = read_recipe_file(&link).expect_err("refused");
        assert!(error.to_string().contains("symbolic link"));
