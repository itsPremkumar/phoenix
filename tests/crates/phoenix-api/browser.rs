//! The browser uses real Rust runs and SQLite, never a synthetic UI-only lifecycle.

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use async_trait::async_trait;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use phoenix_config::{Config, ModelConfig, ProviderConfig};
use phoenix_core::{FinishReason, PhoenixError, ProviderKind, RunId, ThreadId, Usage};
use phoenix_models::{
    ChatChunk, ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry, ModelRouter,
    UpstreamModel,
};
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct TestProvider {
    calls: Arc<AtomicUsize>,
    seen_models: Arc<std::sync::Mutex<Vec<String>>>,
    tool: bool,
    fail: bool,
}

#[async_trait]
impl ChatProvider for TestProvider {
    fn id(&self) -> &str {
        "browser-test"
    }
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }
    async fn complete(&self, _: &ChatRequest) -> phoenix_core::Result<ChatResponse> {
        Err(PhoenixError::provider(
            self.id(),
            "test expects genuine streaming",
        ))
    }
    async fn stream(&self, request: ChatRequest) -> phoenix_core::Result<ChatStream> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen_models.lock().unwrap().push(request.model);
        if self.fail {
            return Err(PhoenixError::provider_status(
                self.id(),
                "Budget pool quota has been exhausted (request id: req-browser)",
                402,
            ));
        }
        let chunk = if self.tool && call < 2 {
            ChatChunk {
                tool_call_index: Some(0),
                tool_call_id: Some(format!("call-{call}")),
                tool_call_name: Some("fs_write".into()),
                tool_call_arguments_delta: Some(
                    json!({"path":format!("file-{call}.txt"),"content":"approved"}).to_string(),
                ),
                finish_reason: Some(FinishReason::ToolCalls),
                ..Default::default()
            }
        } else {
            ChatChunk {
                delta_text: "Hello from selected model".into(),
                finish_reason: Some(FinishReason::Stop),
                usage: Some(Usage {
                    input_tokens: 10,
                    output_tokens: 5,
                    ..Default::default()
                }),
                ..Default::default()
            }
        };
        let stream = async_stream::stream! {
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            yield Ok(chunk);
        };
        Ok(Box::pin(stream))
    }
    async fn list_models(&self) -> phoenix_core::Result<Vec<UpstreamModel>> {
        Ok(vec![])
    }
    async fn embeddings(&self, _: &str, _: &[String]) -> phoenix_core::Result<Vec<Vec<f32>>> {
        Ok(vec![])
    }
}

struct Fixture {
    app: axum::Router,
    store: Store,
    thread: ThreadId,
    calls: Arc<AtomicUsize>,
    models: Arc<std::sync::Mutex<Vec<String>>>,
    dir: TempDir,
}

fn fixture(tool: bool, fail: bool) -> Fixture {
    let dir = tempdir().unwrap();
    let store = Store::new(&dir.path().join("browser.db")).unwrap();
    let mut config = Config::default();
    config.memory.retrieval_enabled = false;
    config.default_model = Some("default".into());
    config.providers.push(ProviderConfig {
        id: "browser-test".into(),
        ..Default::default()
    });
    for (id, model) in [
        ("default", "default-upstream"),
        ("selected", "selected-upstream"),
    ] {
        config.models.push(ModelConfig {
            id: id.into(),
            provider: "browser-test".into(),
            model: model.into(),
            ..Default::default()
        });
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let seen_models = Arc::new(std::sync::Mutex::new(vec![]));
    let registry = ModelRegistry::build(&config.models, &config.providers);
    let models = ModelRouter::new(
        vec![Arc::new(TestProvider {
            calls: calls.clone(),
            seen_models: seen_models.clone(),
            tool,
            fail,
        })],
        registry,
        None,
        None,
    );
    let tools = ToolRegistry::with_policy(&phoenix_tools::ToolPolicyConfig {
        roots: vec![dir.path().to_owned()],
        read_only: false,
        max_auto_risk: Some(phoenix_core::RiskLevel::ReadOnly),
        ..Default::default()
    })
    .unwrap();
    let app = phoenix_api::router(store.clone(), config, models, tools);
    Fixture {
        app,
        store,
        thread: ThreadId::new(),
        calls,
        models: seen_models,
        dir,
    }
}

fn post(path: &str, value: Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(value.to_string()))
        .unwrap()
}

async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_slice(
        &to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap()
}

async fn start(f: &Fixture, run: RunId) {
    let response = f
        .app
        .clone()
        .oneshot(post(
            &format!("/api/threads/{}/runs", f.thread),
            json!({"run_id":run,"content":"hello","model":"selected"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let body = json_body(response).await;
    assert_eq!(body["run_id"], run.to_string());
}

async fn replay(f: &Fixture, run: RunId, cursor: i64) -> String {
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run}/chat/events/stream"))
                .header("Last-Event-ID", cursor.to_string())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        to_bytes(response.into_body(), 4 * 1024 * 1024),
    )
    .await
    .unwrap()
    .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn acceptance_is_idempotent_and_replay_does_not_repeat_generation() {
    let f = fixture(false, false);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    start(&f, run).await;
    // Opening then dropping a connection leaves the durable runner untouched.
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run}/chat/events/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    drop(response);
    start(&f, run).await;
    let body = replay(&f, run, 0).await;
    assert!(body.contains("Hello from selected model"));
    assert!(body.contains("event: run-state"));
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    assert_eq!(f.models.lock().unwrap().as_slice(), ["selected-upstream"]);
    let last = f.store.latest_event_seq(run).await.unwrap();
    let tail = replay(&f, run, last).await;
    // The run state is re-sent (it carries the final output), but no text delta is replayed.
    assert!(!tail.contains("text_delta"));
    assert!(tail.contains("event: run-state"));
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run}/inspector"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let data = json_body(response).await;
    assert_eq!(data["run"]["model"], "selected");
    assert_eq!(data["verification"]["verified"], false);
    assert_eq!(data["verification"]["status"], "not_requested");
    let bad = f
        .app
        .clone()
        .oneshot(post(
            &format!("/api/threads/{}/runs", f.thread),
            json!({"run_id":run,"content":"different","model":"selected"}),
        ))
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn multiple_approvals_resume_the_same_model_and_never_repeat_the_decided_call() {
    let f = fixture(true, false);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    start(&f, run).await;
    replay(&f, run, 0).await;
    for index in 0..2 {
        let pending = f.store.list_pending_approvals(100).await.unwrap();
        assert_eq!(pending.len(), 1);
        let id = &pending[0].id;
        assert!(!f.dir.path().join(format!("file-{index}.txt")).exists());
        let response = f
            .app
            .clone()
            .oneshot(post(
                &format!("/api/approvals/{id}/decision"),
                json!({"allow":true}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let before = f.store.latest_event_seq(run).await.unwrap();
        let response = f
            .app
            .clone()
            .oneshot(post(
                &format!("/api/approvals/{id}/resume/async"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        let duplicate = f
            .app
            .clone()
            .oneshot(post(
                &format!("/api/approvals/{id}/resume/async"),
                json!({}),
            ))
            .await
            .unwrap();
        assert_eq!(duplicate.status(), StatusCode::ACCEPTED);
        assert_eq!(json_body(duplicate).await["resumed"], false);
        replay(&f, run, before).await;
        assert_eq!(
            std::fs::read_to_string(f.dir.path().join(format!("file-{index}.txt"))).unwrap(),
            "approved"
        );
    }
    assert_eq!(
        f.store.get_run(run).await.unwrap().unwrap().state,
        "completed"
    );
    assert_eq!(
        f.models.lock().unwrap().as_slice(),
        [
            "selected-upstream",
            "selected-upstream",
            "selected-upstream"
        ]
    );
}

#[tokio::test]
async fn provider_pool_error_is_actionable_and_uses_the_existing_run() {
    let f = fixture(false, true);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    start(&f, run).await;
    let body = replay(&f, run, 0).await;
    assert!(body.contains("provider_pool_exhausted"));
    assert!(body.contains("req-browser"));
    assert_eq!(f.store.get_run(run).await.unwrap().unwrap().state, "failed");
}

#[tokio::test]
async fn invalid_model_is_rejected_before_a_run_or_prompt_is_created() {
    let f = fixture(false, false);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    let response = f
        .app
        .clone()
        .oneshot(post(
            &format!("/api/threads/{}/runs", f.thread),
            json!({"run_id":run,"content":"hi","model":"not-configured"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(f.store.get_run(run).await.unwrap().is_none());
    assert!(f
        .store
        .list_messages(f.thread, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn unknown_run_and_future_cursor_fail_without_starting_work() {
    let f = fixture(false, false);
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{}/chat/events/stream", RunId::new()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    start(&f, run).await;
    replay(&f, run, 0).await;
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run}/chat/events/stream?cursor=999999"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn inspector_shows_the_recorded_diff_without_claiming_chat_verification() {
    let f = fixture(false, false);
    f.store.create_thread(f.thread, None, None).await.unwrap();
    let run = RunId::new();
    start(&f, run).await;
    replay(&f, run, 0).await;
    f.store
        .append_event(&phoenix_storage::EventRow {
            id: phoenix_core::EventId::new().to_string(),
            run_id: run.to_string(),
            seq: 0,
            kind: "turn.diff".into(),
            severity: "info".into(),
            message: "recorded diff".into(),
            payload: json!({"unified_diff":"--- a/test\n+++ b/test\n+hello"}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
        .unwrap();
    let response = f
        .app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run}/inspector"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let data = json_body(response).await;
    assert!(data["diff"]["unified_diff"]
        .as_str()
        .unwrap()
        .contains("+hello"));
    assert_eq!(data["verification"]["verified"], false);
}
