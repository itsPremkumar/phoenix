// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\schema.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_matching_object_validates() {
        let schema = json!({
            "type": "object",
            "properties": {"name": {"type": "string"}, "age": {"type": "integer"}},
            "required": ["name"]
