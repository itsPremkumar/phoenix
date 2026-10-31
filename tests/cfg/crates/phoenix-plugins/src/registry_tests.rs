// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\registry.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    fn manifest(id: &str) -> PackageManifest {
        PackageManifest {
            id: id.into(),
            version: "1.0.0".into(),
            api_version: PLUGIN_API_VERSION,
            category: None,
            subcategory: None,
            description: "a test package".into(),
            dependencies: Vec::new(),
            capabilities: vec!["tool.test".into()],
            requested_permissions: vec!["tools.register".into()],
            tools: vec![DeclarativeTool {
                name: "test_tool".into(),
                description: "does nothing".into(),
                risk: "read_only".into(),
                input_schema: serde_json::json!({"type": "object"}),
                kind: ToolKind::Http {
                    url: "https://example.invalid/status".into(),
                    method: None,
                    body: None,
                    headers: BTreeMap::new(),
                },
            }],
