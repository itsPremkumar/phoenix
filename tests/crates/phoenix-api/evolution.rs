//! End-to-end tests for the self-evolution HTTP surface.

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_core::{FinishReason, PhoenixError, ProviderKind, Result as PResult, Usage};
use phoenix_models::{
    ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter, UpstreamModel,
};
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

/// The improved artifact the mock provider proposes.
const IMPROVED: &str = "cut a release: follow the documented procedure for each step in order, \
                        then tag the repository and publish the release notes";

/// A scripted provider.
///
/// It answers the four prompts the evolution subsystem issues — the task, the judgement, the
/// reflection and the candidate proposal — so the whole workflow can be exercised over HTTP
/// without a real model.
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
        let prompt = req
            .messages
            .iter()
            .map(|message| message.text())
            .collect::<Vec<_>>()
            .join("\n\n");
        let content = if prompt.contains("Score the response on three dimensions") {
            // The judge: the answer is the text after the marker.
            let answer = prompt
                .split("The agent's actual response:")
                .nth(1)
                .unwrap_or_default();
            if answer.contains("tag the repository") {
                "correctness: 1.0\nprocedure_following: 1.0\nconciseness: 1.0\nfeedback: the required steps are named"
                    .to_string()
            } else {
                "correctness: 0.2\nprocedure_following: 0.2\nconciseness: 0.6\nfeedback: the required steps are never named"
                    .to_string()
            }
        } else if prompt.contains("Propose variant") {
            format!("rationale: the baseline never names the required steps\nbody:\n{IMPROVED}")
        } else if prompt.contains("Name the specific weaknesses") {
            "weakness: the required steps are never named\nproposed_change: name the required steps explicitly"
                .to_string()
        } else if prompt.contains("tag the repository") {
            IMPROVED.to_string()
        } else {
            "follow the documented procedure for each step in order".to_string()
        };
        Ok(ChatResponse {
            content,
            tool_calls: Vec::new(),
            reasoning_content: None,
            finish_reason: FinishReason::Stop,
            usage: Usage {
                input_tokens: 10,
                output_tokens: 10,
                cached_input_tokens: None,
                reasoning_tokens: None,
                reported_cost_usd: None,
                estimated_cost_usd: None,
            },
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

struct Client {
    app: axum::Router,
    cookie: String,
}

impl Client {
    async fn new() -> (Self, Store, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        config.default_model = Some("mock-model".to_string());
        config.evolution.eval_model = "mock-model".to_string();
        config.evolution.optimizer_model = "mock-model".to_string();
        config.evolution.eval_dataset_size = 8;
        config.evolution.iterations = 1;
        config.evolution.population_size = 1;
        // The mock's proposal is longer than the baseline, so the growth limit is relaxed
        // for this test. The limit has its own test in the evolution crate.
        config.evolution.max_growth = 1.0;

        // The mock provider is registered as a configured provider and model, so the
        // router can resolve `mock-model` to it.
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
        let models = ModelRouter::new(vec![Arc::new(MockProvider)], registry, None, None);
        let tools = ToolRegistry::new(&[], true, &[]).unwrap();
        let app = phoenix_api::router(store.clone(), config, models, tools);
        app.clone()
            .oneshot(
                Request::post("/api/v1/auth/initialize")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let login = app
            .clone()
            .oneshot(
                Request::post("/api/v1/auth/login/local")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "email": "owner@example.com",
                            "password": "correct horse battery staple"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let cookie = login
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .unwrap_or_default()
            .to_string();
        (Self { app, cookie }, store, directory)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::get(path)
                    .header(header::COOKIE, self.cookie.clone())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::post(path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::COOKIE, self.cookie.clone())
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }
}

/// A golden dataset with eight requirements that the baseline does not meet.
fn golden_dataset() -> Value {
    json!([
        {"id": "g1", "task_input": "cut a release", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g2", "task_input": "ship a hotfix", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g3", "task_input": "prepare a candidate", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g4", "task_input": "ship a nightly", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g5", "task_input": "roll back a release", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g6", "task_input": "verify a release", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g7", "task_input": "draft release notes", "expected_behavior": "tag the repository and publish the release notes"},
        {"id": "g8", "task_input": "publish a release", "expected_behavior": "tag the repository and publish the release notes"}
    ])
}

#[tokio::test]
async fn the_config_endpoint_reports_the_bounds() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client.get("/api/evolution/config").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["iterations"].as_u64().unwrap() >= 1);
    assert_eq!(body["require_approval"], json!(true));
    assert_eq!(body["allow_session_history"], json!(false));
}

#[tokio::test]
async fn the_experiment_list_is_empty_before_a_run() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client.get("/api/evolution").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn a_prompt_target_can_be_run_and_reported() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt",
                "dataset_source": "golden",
                "dataset_json": golden_dataset().to_string(),
                "baseline": "cut a release: follow the documented procedure for each step in order"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let experiment_id = body["experiment_id"].as_str().unwrap().to_string();
    assert!(body["baseline_score"].as_f64().unwrap() > 0.0);

    // The experiment is readable.
    let (status, experiment) = client.get(&format!("/api/evolution/{experiment_id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(experiment["status"], json!("completed"));

    // The candidates are readable.
    let (status, candidates) = client
        .get(&format!("/api/evolution/{experiment_id}/candidates"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!candidates["data"].as_array().unwrap().is_empty());

    // The report is exportable.
    let (status, report) = client
        .get(&format!("/api/evolution/{experiment_id}/report"))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(report["experiment"]["id"], json!(experiment_id));
    assert!(report["candidates"].as_array().is_some());
}

#[tokio::test]
async fn an_unknown_target_kind_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "widget",
                "target_name": "thing"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("widget"));
}

#[tokio::test]
async fn a_prompt_target_without_a_baseline_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("baseline"));
}

#[tokio::test]
async fn a_traversing_skill_name_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "skill",
                "target_name": "../../etc/passwd"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = body["error"].as_str().unwrap();
    assert!(
        message.contains("escapes") || message.contains("skill name"),
        "{message}"
    );
}

#[tokio::test]
async fn the_session_history_source_is_refused_without_an_authorization() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt",
                "dataset_source": "session_history",
                "baseline": "some instructions"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"].as_str().unwrap().contains("authorization"),
        "{body}"
    );
}

#[tokio::test]
async fn promoting_an_unapproved_candidate_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let (_, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt",
                "dataset_source": "golden",
                "dataset_json": golden_dataset().to_string(),
                "baseline": "cut a release: follow the documented procedure for each step in order"
            }),
        )
        .await;
    let experiment_id = body["experiment_id"].as_str().unwrap().to_string();

    let (status, refusal) = client
        .post(
            &format!("/api/evolution/{experiment_id}/promote"),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        refusal["error"].as_str().unwrap().contains("approved"),
        "{refusal}"
    );
}

#[tokio::test]
async fn a_candidate_can_be_approved_promoted_and_rolled_back_over_http() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt",
                "dataset_source": "golden",
                "dataset_json": golden_dataset().to_string(),
                "baseline": "cut a release: follow the documented procedure for each step in order"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["improved"].as_bool().unwrap(), "{body}");
    let experiment_id = body["experiment_id"].as_str().unwrap().to_string();

    // The candidate is listed and can be approved.
    let (_, candidates) = client
        .get(&format!("/api/evolution/{experiment_id}/candidates"))
        .await;
    let candidate_id = candidates["data"][0]["id"].as_str().unwrap().to_string();

    let (status, approval) = client
        .post(
            &format!("/api/evolution/{experiment_id}/approve"),
            json!({"candidate_id": candidate_id, "reason": "reviewed", "decided_by": "operator"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approval}");
    assert_eq!(approval["state"], json!("approved"));

    // The approved candidate is promoted and a version is written.
    let (status, promotion) = client
        .post(
            &format!("/api/evolution/{experiment_id}/promote"),
            json!({"candidate_id": candidate_id, "decided_by": "operator"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{promotion}");
    assert_eq!(promotion["state"], json!("promoted"));
    assert_eq!(promotion["version"], json!(1));

    // The version is live, and the decision is recorded.
    let (status, versions) = client
        .get("/api/evolution/versions?kind=prompt&target=system-prompt")
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(versions["data"].as_array().unwrap().len(), 1);
    assert_eq!(versions["data"][0]["live"], json!(true));

    let (_, report) = client
        .get(&format!("/api/evolution/{experiment_id}/report"))
        .await;
    let decisions = report["decisions"].as_array().unwrap();
    assert!(decisions
        .iter()
        .any(|decision| decision["decision"] == json!("promoted")));

    // A second promotion creates version two, and the rollback restores version one.
    let (_, body) = client
        .post(
            "/api/evolution",
            json!({
                "target_kind": "prompt",
                "target_name": "system-prompt",
                "dataset_source": "golden",
                "dataset_json": golden_dataset().to_string(),
                "baseline": "cut a release: follow the documented procedure for each step in order"
            }),
        )
        .await;
    let second = body["experiment_id"].as_str().unwrap().to_string();
    client
        .post(&format!("/api/evolution/{second}/approve"), json!({}))
        .await;
    let (status, promotion) = client
        .post(&format!("/api/evolution/{second}/promote"), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{promotion}");
    assert_eq!(promotion["version"], json!(2));

    let (status, rollback) = client
        .post(
            &format!("/api/evolution/{second}/rollback"),
            json!({"decided_by": "operator", "reason": "the promotion regressed"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rollback}");
    assert_eq!(rollback["state"], json!("rolled_back"));
    assert_eq!(rollback["version"], json!(1));

    // The history is intact: both versions are still there, and version one is live.
    let (_, versions) = client
        .get("/api/evolution/versions?kind=prompt&target=system-prompt")
        .await;
    let rows = versions["data"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["live"], json!(true));
    assert_eq!(rows[1]["live"], json!(false));
}

#[tokio::test]
async fn an_unknown_experiment_is_a_not_found() {
    let (client, _store, _dir) = Client::new().await;
    let (status, _body) = client.get("/api/evolution/does-not-exist").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_versions_endpoint_requires_a_target() {
    let (client, _store, _dir) = Client::new().await;
    let (status, _body) = client.get("/api/evolution/versions").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_unauthenticated_caller_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .app
        .clone()
        .oneshot(
            Request::get("/api/evolution/config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN,
        "an unauthenticated caller must be refused: {}",
        response.status()
    );
}
