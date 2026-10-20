//! End-to-end tests for the typed agent-memory API.
//!
//! These exercise the surface an operator uses: the taxonomy, typed records, hybrid
//! recall, the knowledge graph, the preferences and their privacy controls, the
//! detected conflicts and the consolidation pipeline.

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
async fn the_taxonomy_lists_every_memory_type() {
    let (client, _store, _dir) = Client::new().await;
    let response = client.get("/api/memory/types").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let types = body["data"].as_array().unwrap();
    assert!(types.len() >= 20);
    let names: Vec<&str> = types
        .iter()
        .filter_map(|entry| entry["type"].as_str())
        .collect();
    for expected in [
        "working",
        "episodic",
        "semantic",
        "procedural",
        "prospective",
        "short_term",
        "long_term",
        "preference",
        "knowledge",
        "temporal",
        "event",
        "sensory",
        "parametric",
        "reflective",
    ] {
        assert!(names.contains(&expected), "{expected} is missing from the taxonomy");
    }
}

#[tokio::test]
async fn a_typed_record_is_written_read_and_invalidated() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({
                "content": "the deployment pipeline runs on GitHub Actions",
                "type": "semantic",
                "source": "the operator",
                "confidence": 0.9
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    assert_eq!(body["data"]["memory_type"], "semantic");
    assert_eq!(body["data"]["state"], "active");
    assert_eq!(body["data"]["confidence"], 0.9);

    let response = client.get(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["data"]["id"], id.as_str());

    let response = client
        .post(
            &format!("/api/memory/records/{id}/invalidate"),
            json!({"state": "refuted"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client.get(&format!("/api/memory/records/{id}")).await;
    let body = body_json(response).await;
    assert_eq!(body["data"]["state"], "refuted");
}

#[tokio::test]
async fn a_fact_without_a_source_is_rejected() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({"content": "the sky is blue", "type": "semantic"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_unknown_memory_type_is_rejected() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/records",
            json!({"content": "something", "type": "not-a-type"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn hybrid_recall_finds_a_record_and_returns_a_bounded_context() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({
                "content": "the integration test suite runs with cargo test",
                "type": "episodic",
            }),
        )
        .await;
    let response = client
        .post(
            "/api/memory/recall",
            json!({"query": "cargo test integration", "limit": 5}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let hits = body["data"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(hits[0]["content"]
        .as_str()
        .unwrap()
        .contains("cargo test"));
    assert!(body["context"].as_str().unwrap().contains("untrusted"));
}

#[tokio::test]
async fn a_preference_is_recorded_and_its_sensitivity_is_reported() {
    let (client, _store, _dir) = Client::new().await;
    let response = client
        .post(
            "/api/memory/preferences",
            json!({
                "key": "response_style",
                "value": "concise",
                "sensitivity": "secret"
            }),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    assert_eq!(body["data"]["sensitivity"], "secret");
    assert_eq!(body["data"]["consent"], "granted");
    assert_eq!(body["data"]["is_applicable"], true);
    // A secret preference may not be shared.
    assert_eq!(body["data"]["is_shareable"], false);
    let response = client.get("/api/memory/preferences").await;
    let body = body_json(response).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn two_records_can_be_linked_in_the_knowledge_graph() {
    let (client, _store, _dir) = Client::new().await;
    let first = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "the parent fact", "type": "episodic"}),
            )
            .await,
    )
    .await;
    let second = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "the child fact", "type": "episodic"}),
            )
            .await,
    )
    .await;
    let from = first["data"]["id"].as_str().unwrap();
    let to = second["data"]["id"].as_str().unwrap();
    let response = client
        .post(
            "/api/memory/relations",
            json!({"from_id": from, "to_id": to, "relation": "derived_from"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let response = client.get(&format!("/api/memory/relations/{from}")).await;
    let body = body_json(response).await;
    let links = body["data"].as_array().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0]["relation"], "derived_from");
}

#[tokio::test]
async fn contradicting_facts_are_reported_and_can_be_resolved() {
    let (client, _store, _dir) = Client::new().await;
    let first = body_json(
        client
            .post(
                "/api/memory/records",
                json!({
                    "content": "the database engine is sqlite",
                    "type": "semantic",
                    "key": "database.engine",
                    "source": "the operator"
                }),
            )
            .await,
    )
    .await;
    let second = body_json(
        client
            .post(
                "/api/memory/records",
                json!({
                    "content": "the database engine is postgres",
                    "type": "semantic",
                    "key": "database.engine",
                    "source": "the operator"
                }),
            )
            .await,
    )
    .await;
    let keep = first["data"]["id"].as_str().unwrap().to_string();
    let refute = second["data"]["id"].as_str().unwrap().to_string();

    let response = client
        .post("/api/memory/consolidate", json!({"scope": "workspace"}))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert!(body["conflicts"].as_u64().unwrap() >= 1);

    let response = client.get("/api/memory/conflicts").await;
    let body = body_json(response).await;
    let conflicts = body["data"].as_array().unwrap();
    assert!(!conflicts.is_empty());
    let conflict_id = conflicts[0]["id"].as_str().unwrap().to_string();

    let response = client
        .post(
            &format!("/api/memory/conflicts/{conflict_id}/resolve"),
            json!({"keep": keep, "refute": refute, "resolution": "the operator confirmed it"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);

    let response = client.get("/api/memory/conflicts").await;
    let body = body_json(response).await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn the_overview_counts_the_records_of_each_type() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "an observation", "type": "episodic"}),
        )
        .await;
    client
        .post(
            "/api/memory/records",
            json!({"content": "another observation", "type": "episodic"}),
        )
        .await;
    let response = client.get("/api/memory/overview").await;
    let body = body_json(response).await;
    let data = body["data"].as_array().unwrap();
    let episodic = data
        .iter()
        .find(|entry| entry["type"] == "episodic")
        .unwrap();
    assert_eq!(episodic["count"], 2);
}

#[tokio::test]
async fn a_record_can_be_forgotten() {
    let (client, _store, _dir) = Client::new().await;
    let body = body_json(
        client
            .post(
                "/api/memory/records",
                json!({"content": "a temporary note"}),
            )
            .await,
    )
    .await;
    let id = body["data"]["id"].as_str().unwrap().to_string();
    let response = client.delete(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = client.get(&format!("/api/memory/records/{id}")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
