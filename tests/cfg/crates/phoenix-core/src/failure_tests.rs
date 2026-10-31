// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-core\src\failure.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn there_are_nineteen_classes_and_each_one_publishes_its_rule() {
        let all = NodeFailureClass::all();
        assert_eq!(all.len(), 19);
        for class in all {
            assert!(!class.rule().is_empty(), "{} has no rule", class.as_str());
        }
