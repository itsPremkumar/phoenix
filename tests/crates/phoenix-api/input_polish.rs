//! End-to-end tests for `POST /api/input-polish`, the composer's magic-wand
//! rewrite.
//!
//! These tests run against the isolated external SurrealDB test store opened by
//! [`SurrealRepositories::open_isolated`] (normally through
//! `powershell/tests/Run-IsolatedDbTests.ps1`). There is no embedded engine:
//! without the test service endpoint the tests fail instead of falling back.

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_core::{FinishReason, PhoenixError, ProviderKind, Result as PResult, Usage};
use phoenix_models::{
    ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter, UpstreamModel,
};
use phoenix_storage_surrealdb::{SurrealRepositories, LOCAL_OWNER_SCOPE};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

/// What the scripted model answers for every draft.
const REWRITE: &str = "Hello, this is you.";

/// A provider that answers every completion with [`REWRITE`].
struct MockProvider;

#[async_trait::async_trait]
impl ChatProvider for MockProvider {
    fn id(&self) -> &str {
        "mock"
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }

    async fn complete(&self, req: &ChatRequest) -> PResult<ChatResponse> {
        Ok(ChatResponse {
            content: REWRITE.to_string(),
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: FinishReason::Stop,
            usage: Some(Usage {
                input_tokens: 10,
                output_tokens: 10,
                cached_input_tokens: None,
                reasoning_tokens: None,
                reported_cost_usd: None,
                estimated_cost_usd: None,
            }),
            model: req.model.clone(),
            latency_ms: 1,
            raw_finish: None,
        })
    }

    async fn stream(&self, _req: ChatRequest) -> PResult<ChatStream> {
        Err(PhoenixError::provider(
            "mock",
            "the mock provider does not stream",
        ))
    }

    async fn list_models(&self) -> PResult<Vec<UpstreamModel>> {
        Ok(Vec::new())
    }

    async fn embeddings(&self, _model: &str, _texts: &[String]) -> PResult<Vec<Vec<f32>>> {
        Err(PhoenixError::provider(
            "mock",
            "the mock provider does not embed",
        ))
    }
}

async fn isolated_repositories() -> SurrealRepositories {
    SurrealRepositories::open_isolated(LOCAL_OWNER_SCOPE)
        .await
        .expect("the isolated external SurrealDB test store opens")
}

/// The API application with auth disabled (the local operator) and, when
/// `with_model` is set, one configured chat model backed by [`MockProvider`].
fn application(repositories: &SurrealRepositories, with_model: bool) -> axum::Router {
    let mut config = Config::default();
    config.auth.enabled = false;
    let models = if with_model {
        config.default_model = Some("mock-model".to_string());
        config.providers.push(phoenix_config::ProviderConfig {
            id: "mock".into(),
            enabled: true,
            kind: ProviderKind::OpenAiCompatible,
            wire_api: phoenix_config::WireApi::ChatCompletions,
            profile: None,
            base_url: "http://127.0.0.1:1/mock".into(),
            api_key: phoenix_security::secret::Secret::new("test"),
            timeout_ms: 1_000,
            max_retries: 0,
            headers: Default::default(),
            ..Default::default()
        });
        config.models.push(phoenix_config::ModelConfig {
            id: "mock-model".into(),
            provider: "mock".into(),
            model: "mock-model".into(),
            display_name: "Mock model".into(),
            aliases: Vec::new(),
            context_window: Some(8_192),
            max_output_tokens: Some(1_024),
            capabilities: None,
            pricing: Default::default(),
            tags: Vec::new(),
            fallbacks: Vec::new(),
            ..Default::default()
        });
        let registry = ModelRegistry::build(&config.models, &config.providers);
        ModelRouter::new(vec![Arc::new(MockProvider)], registry, None, None)
    } else {
        phoenix_models::build_router(&config, None, None).expect("the default model router builds")
    };
    let tools = ToolRegistry::new(&[], true, &[]).expect("an empty tool registry builds");
    phoenix_api::router(
        repositories.store_for_owner(LOCAL_OWNER_SCOPE),
        config,
        models,
        tools,
    )
}

async fn polish(app: &axum::Router, body: Value) -> (StatusCode, Value) {
    let request = Request::post("/api/input-polish")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .expect("the request builds");
    let response = app.clone().oneshot(request).await.expect("the app answers");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("the response body reads");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_wand_rewrites_the_draft_with_the_model() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, true);
    let (status, body) = polish(&app, json!({"text": "hellothis is you"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["text"], json!(REWRITE));
    assert_eq!(body["changed"], json!(true));
}

#[tokio::test]
async fn a_draft_without_a_configured_model_is_refused_with_a_reason() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, false);
    let (status, body) = polish(&app, json!({"text": "hellothis is you"})).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("no chat model"),
        "the refusal names the missing model: {body}"
    );
}

#[tokio::test]
async fn an_empty_draft_is_refused_before_the_model_is_called() {
    let repositories = isolated_repositories().await;
    let app = application(&repositories, true);
    let (status, body) = polish(&app, json!({"text": "   "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("the text must not be empty"));
}
