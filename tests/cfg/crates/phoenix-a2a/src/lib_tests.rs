// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-a2a\src\lib.rs
// original inline module name: tests

    use super::*;

    fn agent() -> AcpAgent {
        AcpAgent::new(AgentCard::phoenix(vec![ModelInfo {
            model_id: "test-model".into(),
            name: "Test".into(),
        }]))
    }

    fn call(agent: &mut AcpAgent, method: &str, params: Value) -> Value {
        let request = Request::call(json!(1), method, Some(params));
        match agent.handle(&request) {
            Dispatch::Value(value) => value,
            Dispatch::Notification => Value::Null,
        }
    }

    #[test]
    fn initialize_reports_the_protocol_version_and_the_capabilities() {
        let mut agent = agent();
        let response = call(&mut agent, "initialize", json!({}));
        assert_eq!(response["result"]["protocolVersion"], PROTOCOL_VERSION);
        // The protocol uses camelCase, like every other ACP field.
        assert!(response["result"]["agentCapabilities"]["loadSession"]
            .as_bool()
            .unwrap());
    }

    #[test]
    fn an_unknown_method_is_refused() {
        let mut agent = agent();
        let response = call(&mut agent, "session/teleport", json!({}));
        assert_eq!(response["error"]["code"], -32601);
    }

    #[test]
    fn a_session_is_created_and_listed() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({"cwd": "/work"}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let listed = call(&mut agent, "session/list", json!({}));
        assert_eq!(listed["result"].as_array().unwrap().len(), 1);
        assert_eq!(agent.session(&session_id).unwrap().message_count, 0);
    }

    #[test]
    fn a_prompt_is_recorded_and_marks_the_session_running() {
        let mut agent = agent();
        let created = call(&mut agent, "session/new", json!({}));
        let session_id = created["result"]["sessionId"].as_str().unwrap().to_string();
        let response = call(
            &mut agent,
            "session/prompt",
            json!({"sessionId": session_id, "prompt": [{"type": "text", "text": "hello"}]}),
        );
        assert_eq!(response["result"]["state"], "running");
        assert_eq!(
            agent.session(&session_id).unwrap().state,
            SessionState::Running
        );
        assert_eq!(agent.history(&session_id).len(), 1);
