// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\template.rs
// original inline module name: tests

    use super::*;

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), Value::String(value.to_string())))
            .collect()
    }

    #[test]
    fn a_variable_is_substituted() {
        let out =
            render("Hello {{ name }}!", &params(&[("name", "world")]), None).expect("renders");
        assert_eq!(out, "Hello world!");
