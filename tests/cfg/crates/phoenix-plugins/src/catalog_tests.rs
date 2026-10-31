// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\catalog.rs
// original inline module name: tests

    use super::*;

    const SAMPLE: &str = r#"
[[plugin]]
id = "demo"
source = "https://example.invalid/demo"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[plugin]]
id = "other"
source = "https://example.invalid/other"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;

    #[test]
    fn a_catalog_is_read() {
        let catalog = Catalog::from_toml(SAMPLE).unwrap();
        assert_eq!(catalog.entries().len(), 2);
        assert!(catalog.entry("demo").is_some());
    }

    #[test]
    fn a_malformed_catalog_is_reported() {
        let error = Catalog::from_toml("this is not = = = toml").unwrap_err();
        assert!(matches!(error, CatalogError::Malformed(_)));
    }

    #[test]
    fn an_entry_without_an_id_is_refused() {
        let error = Catalog::from_toml("[[plugin]]\nsource = \"x\"\nsha256 = \"a\"\n").unwrap_err();
        assert!(matches!(error, CatalogError::Malformed(_)));
    }

    #[test]
    fn duplicate_plugin_ids_are_refused_instead_of_overwriting() {
        let document = r#"
[[plugin]]
id = "demo"
source = "first"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[plugin]]
id = "demo"
source = "second"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;
        assert!(matches!(
            Catalog::from_toml(document),
            Err(CatalogError::DuplicateEntry(id)) if id == "demo"
        ));
    }

    #[test]
    fn path_like_catalog_ids_are_refused_before_local_lookup() {
        for id in ["../outside", "folder/plugin", "folder\\plugin", "C:plugin", " demo "] {
            let document = format!(
                "[[plugin]]\nid = {id:?}\nsource = \"x\"\nsha256 = \"{}\"\n",
                "a".repeat(64)
            );
            assert!(matches!(
                Catalog::from_toml(&document),
                Err(CatalogError::Entry(ManifestError::InvalidCatalogId(_)))
            ),
            "unsafe id should be rejected: {id}");
        }
