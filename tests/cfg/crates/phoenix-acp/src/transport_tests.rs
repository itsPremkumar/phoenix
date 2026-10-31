// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-acp\src\transport.rs
// original inline module name: tests

    use super::*;
    use crate::error::AcpError;
    use crate::protocol::{
        ContentBlock, ReadTextFileRequest, SessionListResponse, SessionRequest, SessionResponse,
        StopReason, Usage,
    };
    use crate::server::{AcpBackend, AcpEvent, AcpEventStream};
    use async_trait::async_trait;
    use futures_util::stream;
    use std::pin::Pin;

    struct Echo;

    #[async_trait]
    impl AcpBackend for Echo {
        async fn create_session(
            &self,
            _request: &SessionRequest,
        ) -> Result<SessionResponse, AcpError> {
            Ok(SessionResponse {
                session_id: "s1".into(),
                modes: None,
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
                sessions: Vec::new(),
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
            let events = vec![AcpEvent::Completed {
                stop_reason: StopReason::EndTurn,
                usage: Some(Usage::default()),
            }];
            Ok(Box::pin(stream::iter(events)))
        }

        async fn cancel(&self, _session_id: &str) -> Result<(), AcpError> {
            Ok(())
        }

        async fn read_text_file(&self, _request: &ReadTextFileRequest) -> Result<String, AcpError> {
            Ok("x".into())
        }

        async fn write_text_file(&self, _path: &str, _content: &str) -> Result<(), AcpError> {
            Ok(())
        }
