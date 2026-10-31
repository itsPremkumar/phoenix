//! End-to-end tests for the per-user tool permission surface.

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
            .and_then(|value| value.to_str().ok())
            .map(|value| value.split(';').next().unwrap_or("").to_string())
            .unwrap_or_default();
        (Self { app, cookie }, store, directory)
    }

    async fn request(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header(header::COOKIE, self.cookie.clone());
        let request = match body {
            Some(value) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
            .await
            .unwrap();
        let parsed = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, parsed)
    }
}

#[tokio::test]
async fn a_permission_is_recorded_and_listed() {
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "shell_exec", "requirement": "ask"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["capability"], json!("shell_exec"));
    assert_eq!(body["requirement"], json!("ask"));

    let (status, body) = client.request("GET", "/api/tools/permissions", None).await;
    assert_eq!(status, StatusCode::OK);
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["capability"], json!("shell_exec"));
}

#[tokio::test]
async fn an_unknown_requirement_is_refused() {
    // A typo that silently became "ask" would hide a permission the operator meant to
    // forbid.
    let (client, _store, _dir) = Client::new().await;
    let (status, body) = client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "shell_exec", "requirement": "sort-of"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["detail"].as_str().unwrap().contains("requirement"));
}

#[tokio::test]
async fn an_empty_capability_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let (status, _body) = client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "  ", "requirement": "ask"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_second_permission_for_one_capability_replaces_the_first() {
    let (client, _store, _dir) = Client::new().await;
    client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "shell_exec", "requirement": "ask"})),
        )
        .await;
    client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "shell_exec", "requirement": "forbidden"})),
        )
        .await;
    let (_status, body) = client.request("GET", "/api/tools/permissions", None).await;
    let data = body["data"].as_array().unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["requirement"], json!("forbidden"));
}

#[tokio::test]
async fn a_permission_is_removable() {
    let (client, _store, _dir) = Client::new().await;
    client
        .request(
            "POST",
            "/api/tools/permissions",
            Some(json!({"capability": "shell_exec", "requirement": "ask"})),
        )
        .await;
    let (status, _body) = client
        .request("DELETE", "/api/tools/permissions/shell_exec", None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = client.request("GET", "/api/tools/permissions", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn removing_a_permission_that_does_not_exist_is_a_not_found() {
    let (client, _store, _dir) = Client::new().await;
    let (status, _body) = client
        .request("DELETE", "/api/tools/permissions/nothing", None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
