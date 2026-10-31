// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\plugins.rs
// original inline module name: tests

    use super::{plugin_status_details, plugin_status_json};
    use phoenix_plugins::{PluginCategory, PluginState, PluginStatus};

    #[test]
    fn linked_plugin_inventory_keeps_category_and_lifecycle_metadata() {
        let status = PluginStatus {
            id: "memory.vector".into(),
            version: "1.2.0".into(),
            category: Some(PluginCategory::new("memory", "vector")),
            dependencies: vec!["storage.surreal".into()],
            capabilities: vec!["memory.search".into()],
            requested_permissions: vec!["database.read".into()],
            granted_permissions: vec!["database.read".into()],
            state: PluginState::Active,
            failure_reason: None,
        };

        let json = plugin_status_json(&status);
        assert_eq!(json["category"]["category"], "memory");
        assert_eq!(json["category"]["subcategory"], "vector");
        assert_eq!(json["dependencies"][0], "storage.surreal");
        assert_eq!(json["requestedPermissions"][0], "database.read");
        assert_eq!(json["grantedPermissions"][0], "database.read");
        assert!(json["failureReason"].is_null());
    }

    #[test]
    fn text_inventory_includes_failure_description_and_dependencies() {
        let entry = serde_json::json!({
            "description": "An external plugin.",
            "failureReason": "manifest could not be parsed",
            "dependencies": ["phoenix.storage.surreal", "phoenix.memory.core"]
        });
        assert_eq!(
            plugin_status_details(&entry),
            "failure: manifest could not be parsed; An external plugin.; depends on: phoenix.storage.surreal, phoenix.memory.core"
        );
    }
