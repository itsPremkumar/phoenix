// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-evolution\src\bundles.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    fn file(path: &str, content: &str) -> BundleFile {
        BundleFile {
            path: path.into(),
            content: content.into(),
        }
    }

    #[test]
    fn the_identifier_does_not_depend_on_the_order_of_the_files() {
        let first = Bundle::build(vec![file("a.rs", "1"), file("b.rs", "2")]).unwrap();
        let second = Bundle::build(vec![file("b.rs", "2"), file("a.rs", "1")]).unwrap();
        assert_eq!(first.id, second.id);
    }

    #[test]
    fn different_content_has_a_different_identifier() {
        let first = Bundle::build(vec![file("a.rs", "1")]).unwrap();
        let second = Bundle::build(vec![file("a.rs", "2")]).unwrap();
        assert_ne!(first.id, second.id);
    }

    #[test]
    fn a_bundle_holds_each_file_once() {
        let error = Bundle::build(vec![file("a.rs", "1"), file("a.rs", "2")]).unwrap_err();
        assert!(error.contains("more than once"));
    }

    #[test]
    fn a_bundle_that_climbs_out_is_refused() {
        assert!(Bundle::build(vec![file("../escape.rs", "1")]).is_err());
    }

    #[test]
    fn applying_a_bundle_writes_the_files_and_refuses_to_change_one() {
        let dir = tempdir().unwrap();
        let bundle = Bundle::build(vec![file("a.rs", "1"), file("dir/b.rs", "2")]).unwrap();
        let written = bundle.apply(dir.path()).unwrap();
        assert_eq!(written.len(), 2);
        // Applying it again changes nothing.
        assert!(bundle.apply(dir.path()).unwrap().is_empty());
        // A file that is there with different content is refused.
        std::fs::write(dir.path().join("a.rs"), "different").unwrap();
        assert!(bundle.apply(dir.path()).is_err());
    }
