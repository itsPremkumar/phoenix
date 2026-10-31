// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\declarative.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;

    fn manifest() -> PackageManifest {
        PackageManifest {
            id: "acme.status".into(),
            version: "1.0.0".into(),
            api_version: crate::PLUGIN_API_VERSION,
            category: Some("integration".into()),
            subcategory: Some("status".into()),
            description: "a test package".into(),
            dependencies: Vec::new(),
            capabilities: vec!["tool.acme_status".into()],
            requested_permissions: vec!["tools.register".into()],
            tools: vec![DeclarativeTool {
                name: "acme_status".into(),
                description: "fetch the status".into(),
                risk: "external".into(),
                input_schema: json!({"type": "object"}),
                kind: ToolKind::Http {
                    url: "https://example.invalid/status".into(),
                    method: None,
                    body: None,
                    headers: Default::default(),
                },
            }],
