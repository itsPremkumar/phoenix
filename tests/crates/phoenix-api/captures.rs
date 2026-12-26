//! End-to-end tests for the provider capture surface.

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

    async fn delete(&self, path: &str) -> axum::response::Response {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

#[tokio::test]
async fn the_capture_is_reported_as_off_when_it_is_not_enabled() {
    let (client, _store, _dir) = Client::new().await;
    let listed = client.get("/api/captures").await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    assert_eq!(body["enabled"], json!(false));
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_coverage_report_is_always_available() {
    let (client, _store, _dir) = Client::new().await;
    let report = client.get("/api/captures/coverage").await;
    assert_eq!(report.status(), StatusCode::OK);
    let body = body_json(report).await;
    // The report is honest: it names the seams that are not recorded.
    let entries = body["entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    let streaming = entries
        .iter()
        .find(|entry| entry["id"] == json!("provider-transport-stream"))
        .unwrap();
    assert_eq!(streaming["status"], json!("captured"));
    // The model listing is not an inference call, and the report says so.
    let listing = entries
        .iter()
        .find(|entry| entry["id"] == json!("provider-model-listing"))
        .unwrap();
    assert_eq!(listing["status"], json!("uncovered"));
}

#[tokio::test]
async fn clearing_a_capture_that_is_off_is_harmless() {
    let (client, _store, _dir) = Client::new().await;
    let cleared = client.delete("/api/captures").await;
    assert_eq!(cleared.status(), StatusCode::OK);
    let body = body_json(cleared).await;
    assert_eq!(body["cleared"], json!(0));
}

#[tokio::test]
async fn a_capture_is_never_missing_a_credential() {
    // The capture is built through the same helper the router uses, so the redaction is
    // exercised here rather than only in the provider crate.
    let mut config = Config::default();
    let mut provider = phoenix_config::ProviderConfig {
        id: "openai".into(),
        enabled: true,
        base_url: "https://api.openai.com".into(),
        ..Default::default()
    };
    provider.api_key = phoenix_security::Secret::new("sk-super-secret-value");
    config.providers = vec![provider];
    config.observability.capture_provider_traffic = true;
    // The capture directory is unique per run: the file sink keeps what is already on disk,
    // and a shared directory would carry an earlier run's captures into this one.
    let directory = tempfile::tempdir().unwrap();
    config.observability.capture_dir = directory.path().display().to_string();

    let (sink, redactor) = phoenix_models::build_capture(&config).expect("the capture is on");
    let request_body = json!({"model": "gpt-4o", "api_key": "sk-super-secret-value"});
    let event = phoenix_models::build_event(
        phoenix_models::CaptureEventInput {
            provider: "openai",
            seam: "provider-transport-completion",
            method: "POST",
            url: "https://api.openai.com/v1/chat/completions",
            request_headers: &[(
                "Authorization".to_string(),
                "Bearer sk-super-secret-value".to_string(),
            )],
            request_body: Some(&request_body),
            status: Some(200),
            response_body: Some("{\"ok\":true}"),
            duration_ms: 5,
            error: None,
        },
        &redactor,
    );
    sink.record(&event);

    let stored = sink.events();
    assert_eq!(stored.len(), 1);
    let rendered = serde_json::to_string(&stored[0]).unwrap();
    assert!(!rendered.contains("sk-super-secret-value"));
    assert_eq!(stored[0].request_headers["Authorization"], "[REDACTED]");
}
