// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\i18n.rs
// original inline module name: tests

    use super::*;

    fn locale(tag: &str) -> Locale {
        Locale::parse(tag).expect("a valid tag")
    }

    #[test]
    fn a_region_is_dropped_for_lookup() {
        assert_eq!(locale("en-US").language(), "en");
        assert_eq!(locale("zh_CN").language(), "zh");
        assert_eq!(locale("en-US").tag(), "en-US");
    }

    #[test]
    fn a_malformed_tag_is_refused() {
        assert!(Locale::parse("").is_none());
        assert!(Locale::parse("123").is_none());
        assert!(Locale::parse("-").is_none());
    }

    #[test]
    fn every_builtin_catalog_covers_the_english_keys() {
        let english = Catalog::builtin(locale("en")).unwrap();
        for tag in ["es", "fr", "de", "hi", "zh", "ja"] {
            let catalog = Catalog::builtin(locale(tag)).expect("a built-in catalog");
            for key in english.messages.keys() {
                assert!(catalog.get(key).is_some(), "{tag} is missing `{key}`");
            }
