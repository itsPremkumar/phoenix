// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\automations.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    fn tool(dir: &tempfile::TempDir) -> AutomationManageTool {
        let store = phoenix_storage::Store::new(&dir.path().join("automations.db")).unwrap();
        AutomationManageTool::new(store)
    }

    #[tokio::test]
    async fn the_tool_creates_lists_and_removes_an_automation() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let created = tool
            .execute(&json!({
                "action": "create",
                "name": "Morning brief",
                "schedule_kind": "cron",
                "cron": "0 7 * * *",
                "payload_kind": "agent_message",
                "message": "Summarize the night"
            }))
            .await;
        assert!(!created.is_error, "{}", created.content);
        let id = created
            .structured
            .as_ref()
            .and_then(|value| value.get("id"))
            .and_then(Value::as_str)
            .unwrap()
            .to_string();

        let listed = tool.execute(&json!({"action": "list"})).await;
        assert!(!listed.is_error);
        let items = listed
            .structured
            .as_ref()
            .and_then(|value| value.get("data"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert_eq!(items.len(), 1);

        let removed = tool
            .execute(&json!({"action": "remove", "id": id.clone()}))
            .await;
        assert!(!removed.is_error);
        let listed = tool.execute(&json!({"action": "list"})).await;
        let items = listed
            .structured
            .as_ref()
            .and_then(|value| value.get("data"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        assert!(items.is_empty());
    }

    #[tokio::test]
    async fn the_tool_refuses_an_invalid_schedule() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let result = tool
            .execute(&json!({
                "action": "create",
                "name": "Broken",
                "schedule_kind": "cron",
                "cron": "not a cron",
                "payload_kind": "agent_message",
                "message": "hello"
            }))
            .await;
        assert!(result.is_error);
    }

    #[tokio::test]
    async fn the_tool_refuses_an_unknown_action() {
        let dir = tempdir().unwrap();
        let tool = tool(&dir);
        let result = tool.execute(&json!({"action": "explode"})).await;
        assert!(result.is_error);
    }
