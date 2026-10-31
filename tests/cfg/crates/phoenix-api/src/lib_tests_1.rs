// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\lib.rs
// original inline module name: tests

    use super::*;
    use async_trait::async_trait;
    use axum::body::{to_bytes, Body};
    use http::Request;
    use phoenix_core::{FinishReason, ProviderKind};
    use phoenix_models::{
        build_router, ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream,
        ModelRegistry, UpstreamModel,
    };
    use std::path::PathBuf;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[test]
    fn thread_run_content_normalizes_supported_shapes_and_limits() {
        let direct = NewThreadRun {
            assistant_id: None,
            content: Some("direct text".into()),
            input: None,
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
        };
        assert_eq!(thread_run_content(&direct).unwrap(), "direct text");

        let alpha_shape = NewThreadRun {
            assistant_id: None,
            content: None,
            input: Some(json!({"messages":[{"role":"user","content":"latest text"}]})),
            model: None,
            context: None,
            config: None,
            reasoning_effort: None,
            autonomous: None,
            checkpoint: None,
            metadata: None,
