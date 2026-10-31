// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-mcp\src\server.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::RiskLevel;

    fn request(method: &str, params: Value) -> JsonRpcRequest {
        JsonRpcRequest {
            jsonrpc: "2.0".into(),
            id: Value::Number(1.into()),
            method: method.into(),
            params: Some(params),
        }
    }

    #[tokio::test]
    async fn the_server_lists_and_calls_its_tools() {
        let tools = vec![ServerTool {
            name: "echo".into(),
            description: "echo the input".into(),
            input_schema: json!({"type": "object"}),
        }];
        let server = McpServer::new("phoenix", tools, |name: String, arguments: Value| {
            Box::pin(async move {
                assert_eq!(name, "echo");
                Ok(arguments["text"].as_str().unwrap_or("").to_string())
            })
        });

        let response = server.handle(&request("initialize", json!({}))).await;
        assert!(response.error.is_none());
        assert_eq!(
            response.result.unwrap()["serverInfo"]["name"],
            Value::String("phoenix".into())
        );

        let response = server.handle(&request("tools/list", json!({}))).await;
        let tools = response.result.unwrap();
        assert_eq!(tools["tools"][0]["name"], "echo");

        let response = server
            .handle(&request(
                "tools/call",
                json!({"name": "echo", "arguments": {"text": "hi"}}),
            ))
            .await;
        let result = response.result.unwrap();
        assert_eq!(result["content"][0]["text"], "hi");
        assert_eq!(result["isError"], false);

        // An unknown tool is an error, not a silent success.
        let response = server
            .handle(&request(
                "tools/call",
                json!({"name": "nope", "arguments": {}}),
            ))
            .await;
        assert!(response.error.is_some());
