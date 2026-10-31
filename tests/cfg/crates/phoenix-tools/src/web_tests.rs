// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\web.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_specs_describe_themselves() {
        for spec in [
            search_spec(),
            extract_spec(),
            crawl_spec(),
            archive_spec(),
            sources_spec(),
            browse_spec(),
        ] {
            assert!(!spec.name.is_empty());
            assert!(!spec.description.is_empty());
        }
    }

    #[test]
    fn the_source_catalogue_is_listed() {
        let output = sources_tool(&json!({}));
        assert!(!output.is_error);
        assert!(output.content.contains("Wikipedia"));
    }

    #[test]
    fn a_narrow_catalogue_is_listed() {
        let output = sources_tool(&json!({"kind": "academic"}));
        assert!(!output.is_error);
        assert!(output.content.contains("arXiv"));
        assert!(!output.content.contains("Wiby"));
    }
