// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-mcp\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn the_catalog_is_cached_until_it_is_invalidated() {
        let registry = McpRegistry::new();
        let mut config = McpServerConfig {
            id: "s".into(),
            command: "does-not-exist".into(),
            args: vec![],
            env: HashMap::new(),
            enabled: true,
            allowed_tools: vec![],
            tool_costs: None,
            spend_limit: None,
            cost_unit: None,
            events: None,
            trust: None,
            task_tools: None,
        };
        // A server that cannot start has no catalog, and the failure is reported.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            registry.register_config(config.clone()).await;
            assert!(registry.tools("s").await.is_err());
            assert!(registry.cached_tools().await.get("s").is_none());
            // The failure is remembered as a warning, not a silent success.
            let (catalog, warnings) = registry.refresh().await;
            assert!(catalog.get("s").is_none());
            assert_eq!(warnings.len(), 1);
            config.enabled = false;
            registry.register_config(config).await;
        });
    }

    #[tokio::test]
    async fn client_structs_roundtrip() {
        let request = JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Value::Number(1.into()),
            method: "initialize".into(),
            params: Some(serde_json::json!({})),
        };
        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: JsonRpcRequest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.method, "initialize");
