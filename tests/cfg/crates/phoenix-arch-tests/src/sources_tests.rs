// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-arch-tests\src\sources.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_deserialize_derive_on_the_guarded_type_is_found() {
        let source = "\
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EffectiveTrustClass {
    System,
}
";
        let problems = check_file(std::path::Path::new("trust.rs"), source);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("EffectiveTrustClass"));
    }

    #[test]
    fn a_serialize_only_derive_is_fine() {
        let source = "\
#[derive(Debug, Clone, Serialize)]
pub enum EffectiveTrustClass {
    System,
}
";
        assert!(check_file(std::path::Path::new("trust.rs"), source).is_empty());
    }

    #[test]
    fn a_deserialize_derive_on_another_type_is_fine() {
        let source = "\
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SomethingElse {
    A,
}
";
        assert!(check_file(std::path::Path::new("trust.rs"), source).is_empty());
    }
