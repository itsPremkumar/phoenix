//! End-to-end tests for the automations API.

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

    async fn delete(&self, path: &str) -> axum::response::Response {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn cron_job(name: &str) -> Value {
    json!({
        "name": name,
        "schedule": {"kind": "cron", "expr": "0 7 * * *"},
        "payload": {"kind": "agent_message", "message": "Summarize the night"},
        "session_target": "isolated",
    })
}

#[tokio::test]
async fn an_automation_is_created_listed_and_deleted() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post("/api/automations", cron_job("Morning brief"))
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["name"], json!("Morning brief"));
    assert!(body["enabled"].as_bool().unwrap());
    assert!(body["state"]["next_run_at"].is_string());

    let listed = client.get("/api/automations").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let shown = client.get(&format!("/api/automations/{id}")).await;
    assert_eq!(shown.status(), StatusCode::OK);

    let removed = client.delete(&format!("/api/automations/{id}")).await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);

    let listed = client.get("/api/automations").await;
    let body = body_json(listed).await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn an_invalid_schedule_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let mut job = cron_job("Broken");
    job["schedule"] = json!({"kind": "cron", "expr": "not a cron"});
    let created = client.post("/api/automations", job).await;
    assert_eq!(created.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_invalid_payload_is_refused() {
    let (client, _store, _dir) = Client::new().await;
    let mut job = cron_job("Broken");
    job["payload"] = json!({"kind": "system_event", "text": "   "});
    let created = client.post("/api/automations", job).await;
    assert_eq!(created.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_job_can_be_disabled_and_enabled_again() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/automations", cron_job("Toggle")).await;
    let body = body_json(created).await;
    let id = body["id"].as_str().unwrap().to_string();

    let disabled = client
        .post(&format!("/api/automations/{id}/disable"), json!({}))
        .await;
    assert_eq!(disabled.status(), StatusCode::OK);
    let body = body_json(disabled).await;
    assert!(!body["enabled"].as_bool().unwrap());

    // A disabled job is hidden from the default listing.
    let listed = client.get("/api/automations").await;
    let body = body_json(listed).await;
    assert!(body["data"].as_array().unwrap().is_empty());

    // It is visible with `all`.
    let listed = client.get("/api/automations?all=true").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let enabled = client
        .post(&format!("/api/automations/{id}/enable"), json!({}))
        .await;
    assert_eq!(enabled.status(), StatusCode::OK);
    let body = body_json(enabled).await;
    assert!(body["enabled"].as_bool().unwrap());
}

#[tokio::test]
async fn a_job_can_be_edited() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/automations", cron_job("Editable")).await;
    let body = body_json(created).await;
    let id = body["id"].as_str().unwrap().to_string();

    let updated = client
        .patch(
            &format!("/api/automations/{id}"),
            json!({"name": "Renamed", "schedule": {"kind": "cron", "expr": "30 6 * * *"}}),
        )
        .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let body = body_json(updated).await;
    assert_eq!(body["name"], json!("Renamed"));
    assert_eq!(body["schedule"]["expr"], json!("30 6 * * *"));
}

#[tokio::test]
async fn a_missing_automation_is_not_found() {
    let (client, _store, _dir) = Client::new().await;
    let shown = client.get("/api/automations/auto_missing").await;
    assert_eq!(shown.status(), StatusCode::NOT_FOUND);
    let removed = client.delete("/api/automations/auto_missing").await;
    assert_eq!(removed.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn forcing_a_run_records_it_in_the_history() {
    let (client, _store, _dir) = Client::new().await;
    let created = client.post("/api/automations", cron_job("Runnable")).await;
    let body = body_json(created).await;
    let id = body["id"].as_str().unwrap().to_string();

    // No executor is attached to the API's service, so the run is recorded as skipped rather
    // than silently disappearing.
    let ran = client
        .post(&format!("/api/automations/{id}/run"), json!({}))
        .await;
    assert_eq!(ran.status(), StatusCode::OK);
    let body = body_json(ran).await;
    assert_eq!(body["status"], json!("skipped"));

    let runs = client.get(&format!("/api/automations/{id}/runs")).await;
    let body = body_json(runs).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}
