// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-acp\src\server.rs
// original inline module name: tests

    use super::*;
    use crate::protocol::PermissionOutcome;
    use crate::rpc::parse_request;
    use futures_util::stream;

    struct Scripted;

    #[async_trait]
    impl AcpBackend for Scripted {
        async fn create_session(
            &self,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: "s1".into(),
                modes: Some(default_modes()),
                config_options: None,
            })
        }

        async fn load_session(
            &self,
            session_id: &str,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: session_id.to_string(),
                modes: None,
                config_options: None,
            })
        }

        async fn list_sessions(&self) -> Result<SessionListResponse, AcpError> {
            Ok(SessionListResponse {
                sessions: vec![session_info("s1", Some("First".into()))],
                next_cursor: None,
            })
        }

        async fn delete_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn fork_session(&self, _session_id: &str) -> Result<String, AcpError> {
            Ok("s2".into())
        }

        async fn close_session(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn prompt(
            &self,
            _session_id: &str,
            _blocks: Vec<ContentBlock>,
        ) -> Result<AcpEventStream, AcpError> {
            let events = vec![
                AcpEvent::Message {
                    role: AcpRole::Agent,
                    content: ContentBlock::Text { text: "hi".into() },
                },
                AcpEvent::Completed {
                    stop_reason: StopReason::EndTurn,
                    usage: Some(Usage {
                        total_tokens: 10,
                        input_tokens: 6,
                        output_tokens: 4,
                        thought_tokens: None,
                        cached_input_tokens: None,
                    }),
                },
            ];
            Ok(Box::pin(stream::iter(events)))
