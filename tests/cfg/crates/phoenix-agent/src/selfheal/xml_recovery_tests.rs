// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\selfheal\xml_recovery.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    #[test]
    fn a_wrapped_json_call_is_recovered() {
        let text = r#"<tool_call>{"name": "fs_read", "arguments": {"path": "a.rs"}}</tool_call>"#;
        let call = XmlToolCallRecovery::recover(text).expect("recovered");
        assert_eq!(call.name, "fs_read");
        assert_eq!(call.arguments, json!({"path": "a.rs"}));
