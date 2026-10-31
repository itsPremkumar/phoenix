//! End-to-end tests for the operations surfaces.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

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
        (Self { app, cookie }, store, directory)
    }

    async fn send(&self, request: Request<Body>) -> axum::response::Response {
        let (mut parts, body) = request.into_parts();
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

    async fn get(&self, path: &str) -> axum::response::Response {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn post(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn patch(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::patch(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn the_operations_surfaces_report_real_state() {
    let (client, _store, _dir) = Client::new().await;

    for path in [
        "/api/ops/status",
        "/api/ops/version",
        "/api/ops/runtime",
        "/api/ops/readiness",
        "/api/ops/metrics",
        "/api/ops/resources",
        "/api/ops/event-loop",
        "/api/ops/integration-health",
        "/api/ops/reliability",
        "/api/ops/advice",
        "/api/ops/context-windows",
        "/api/ops/network",
        "/api/security/audit",
        "/api/system/vitals",
        "/api/system/capabilities",
        "/api/system/history",
        "/api/system/alerts",
        "/api/system/processes",
        "/api/system/network/interfaces",
        "/api/console/stats",
        "/api/console/runs",
        "/api/console/usage",
        "/api/console/insights",
        "/api/suggestions/config",
        "/api/features",
    ] {
        let response = client.get(path).await;
        assert_eq!(response.status(), StatusCode::OK, "{path} should answer");
    }
}

#[tokio::test]
async fn readiness_reports_the_checks_it_ran() {
    let (client, _store, _dir) = Client::new().await;
    let response = client.get("/api/ops/readiness").await;
    let body = body_json(response).await;
    assert!(body["ready"].is_boolean());
    let checks = body["checks"].as_array().unwrap();
    assert!(checks.iter().any(|check| check["check"] == "database"));
    assert!(checks.iter().any(|check| check["check"] == "auth"));
}

#[tokio::test]
async fn a_notification_is_created_read_and_cleared() {
    let (client, _store, _dir) = Client::new().await;

    let created = client
        .post(
            "/api/notifications",
            json!({"title": "the build needs attention", "kind": "warning"}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    // The contract the operator's bell reads: the record carries its identity
    // and whether it is read, not the store's own column names.
    let id = body["notification_id"].as_str().unwrap().to_string();
    assert_eq!(body["read"], json!(false));
    assert_eq!(body["type"], json!("warning"));

    let unread = client.get("/api/notifications/unread-count").await;
    let body = body_json(unread).await;
    assert_eq!(body["unread_count"], json!(1));
    assert_eq!(body["badge"], json!("1"));

    let read = client
        .post(&format!("/api/notifications/{id}/read"), json!({}))
        .await;
    assert_eq!(read.status(), StatusCode::OK);

    let unread = client.get("/api/notifications/unread-count").await;
    let body = body_json(unread).await;
    assert_eq!(body["unread_count"], json!(0));
    // A count of zero renders no dot at all.
    assert_eq!(body["badge"], json!(""));

    // A second read of the same notification is a not-found.
    let again = client
        .post(&format!("/api/notifications/{id}/read"), json!({}))
        .await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn notification_preferences_are_stored() {
    let (client, _store, _dir) = Client::new().await;
    let updated = client
        .patch(
            "/api/notifications/preferences",
            json!({"preferences": {"warning": {"enabled": false, "channel": "none"}}}),
        )
        .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let body = body_json(updated).await;
    assert_eq!(body["data"][0]["kind"], json!("warning"));
    assert_eq!(body["data"][0]["enabled"], json!(false));
}

#[tokio::test]
async fn a_benchmark_suite_records_a_result() {
    let (client, _store, _dir) = Client::new().await;
    let run = client
        .post(
            "/api/benchmarks/suites/quality/run",
            json!({"cases": [{"passed": true}, {"passed": true}, {"passed": false}]}),
        )
        .await;
    assert_eq!(run.status(), StatusCode::CREATED);
    let body = body_json(run).await;
    assert_eq!(body["passed"], json!(2));
    assert_eq!(body["failed"], json!(1));

    let suites = client.get("/api/benchmarks/suites").await;
    let body = body_json(suites).await;
    assert_eq!(body["data"][0]["suite"], json!("quality"));
}

#[tokio::test]
async fn a_credential_request_is_recorded_and_supplied() {
    let (client, _store, _dir) = Client::new().await;
    let requested = client
        .post(
            "/api/credentials/pending",
            json!({"provider": "openai", "reason": "the run could not authenticate"}),
        )
        .await;
    assert_eq!(requested.status(), StatusCode::CREATED);

    let pending = client.get("/api/credentials/pending").await;
    let body = body_json(pending).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["state"], json!("pending"));

    let submitted = client
        .post(
            "/api/credentials/submit",
            json!({"provider": "openai", "secret": "sk-test"}),
        )
        .await;
    assert_eq!(submitted.status(), StatusCode::OK);

    let pending = client.get("/api/credentials/pending").await;
    let body = body_json(pending).await;
    assert_eq!(body["data"][0]["state"], json!("supplied"));
}

#[tokio::test]
async fn input_polish_normalises_without_inventing() {
    let (client, _store, _dir) = Client::new().await;
    let polished = client
        .post(
            "/api/input-polish",
            json!({"text": "  hello   \n\nworld  "}),
        )
        .await;
    assert_eq!(polished.status(), StatusCode::OK);
    let body = body_json(polished).await;
    assert_eq!(body["text"], json!("hello\n\nworld"));
    assert_eq!(body["changed"], json!(true));
}
