// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-mcp\src\costs.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn policy_value() -> Value {
        json!({
            "cheap_tool": 1,
            "banded_tool": [1, 4],
            "noted_tool": {"credits": 2.5, "note": "metered per page"},
            "free_tool": 0
        })
