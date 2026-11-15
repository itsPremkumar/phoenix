// extracted from crates\phoenix-agent\src\selfheal\mod.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn call(name: &str) -> ToolCall {
        ToolCall {
            id: "call-1".into(),
            name: name.into(),
            arguments: json!({}),
        }
