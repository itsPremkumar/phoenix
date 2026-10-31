// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\agent_eye.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_catalogue_covers_every_category() {
        for category in SourceCategory::all() {
            assert!(
                CATALOG.iter().any(|source| source.category == category),
                "the catalogue has nothing in {}",
                category.as_str()
            );
        }
