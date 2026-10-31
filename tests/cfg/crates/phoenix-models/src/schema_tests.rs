// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\schema.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn an_object_schema_survives_unchanged() {
        let schema = json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"]
