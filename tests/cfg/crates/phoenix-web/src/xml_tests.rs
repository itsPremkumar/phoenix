// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\xml.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_namespace_is_stripped() {
        assert_eq!(local_name("atom:entry"), "entry");
        assert_eq!(local_name("Entry"), "entry");
    }
