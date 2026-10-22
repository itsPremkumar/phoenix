//! End-to-end tests for the audit stream.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_core::{AuditActor, AuditEvent, AuditKind, AuditOutcome};
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

struct Client {
    app: axum::Router,
    cookie: String,
    store: Store,
}

impl Client {
    async fn new() -> (Self, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
        let mut config = Config::default();
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        let models = build_router(&config, None, None).unwrap();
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
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        (
            Self {
                app,
                cookie,
                store,
            },
            directory,
        )
    }

    async fn get(&self, path: &str) -> axum::response::Response {
        let (mut parts, body) = Request::get(path).body(Body::empty()).unwrap().into_parts();
        parts.headers.insert(
            header::COOKIE,
            header::HeaderValue::from_str(&self.cookie).unwrap(),
        );
        self.app
            .clone()
            .oneshot(Request::from_parts(parts, body))
            .await
            .unwrap()
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn the_audit_stream_is_readable_and_cursor_addressable() {
    let (client, _dir) = Client::new().await;
    for sequence in 1..=3 {
        let event = AuditEvent::new(
            AuditKind::AgentRun,
            AuditOutcome::Succeeded,
            "agent.run.finished",
            "run:1",
            sequence,
        )
        .with_run("run_1")
        .with_actor(AuditActor::Agent, "phoenix")
        .with_summary("the run finished");
        client.store.append_audit_event(&event).await.unwrap();
    }

    let listed = client.get("/api/audit").await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 3);
    assert_eq!(data[0]["kind"], json!("agent_run"));
    assert_eq!(data[0]["outcome"], json!("succeeded"));
    assert_eq!(body["schema_version"], json!(1));

    // The cursor reads only what is new.
    let cursor = data[0]["seq"].as_i64().unwrap();
    let after = client
        .get(&format!("/api/audit?after={cursor}"))
        .await;
    let body = body_json(after).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn the_audit_stream_can_be_filtered_by_kind() {
    let (client, _dir) = Client::new().await;
    let run = AuditEvent::new(
        AuditKind::AgentRun,
        AuditOutcome::Started,
        "agent.run.started",
        "run:1",
        1,
    );
    client.store.append_audit_event(&run).await.unwrap();
    let mut tool = AuditEvent::new(
        AuditKind::ToolAction,
        AuditOutcome::Blocked,
        "tool.action.finished",
        "tool:1",
        1,
    );
    tool.tool_name = Some("shell_exec".into());
    client.store.append_audit_event(&tool).await.unwrap();

    let listed = client.get("/api/audit?kind=tool_action").await;
    let body = body_json(listed).await;
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["tool_name"], json!("shell_exec"));
    assert_eq!(data[0]["outcome"], json!("blocked"));
}

#[tokio::test]
async fn a_missing_audit_event_is_not_found() {
    let (client, _dir) = Client::new().await;
    let shown = client.get("/api/audit/aud_missing").await;
    assert_eq!(shown.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_audit_stream_holds_no_content() {
    let (client, _dir) = Client::new().await;
    let event = AuditEvent::new(
        AuditKind::Message,
        AuditOutcome::Started,
        "message.inbound",
        "message:1",
        1,
    )
    .with_summary("a message arrived on web");
    client.store.append_audit_event(&event).await.unwrap();
    let listed = client.get("/api/audit").await;
    let body = body_json(listed).await;
    let rendered = body.to_string();
    assert!(!rendered.contains("hello"));
    assert!(rendered.contains("a message arrived on web"));
}
