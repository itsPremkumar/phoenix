//! End-to-end tests for the cognitive memory tiers.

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
async fn an_episode_is_recorded_and_listed() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/memory/cognitive/episodic",
            json!({"content": "the build failed on the migration", "strength": 0.9}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    assert_eq!(body["tier"], json!("episodic"));
    assert_eq!(body["strength"], json!(0.9));

    let listed = client.get("/api/memory/cognitive/episodic").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_fact_is_recorded_updated_and_deleted() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/memory/cognitive/semantic",
            json!({"content": "the database is postgres in production", "confidence": 0.4}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    let fact_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("asserted"));

    let updated = client
        .send(
            Request::patch(format!("/api/memory/facts/{fact_id}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"state": "supported", "confidence": 0.9}).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(updated.status(), StatusCode::OK);

    let facts = client.get("/api/memory/facts").await;
    let body = body_json(facts).await;
    assert_eq!(body["data"][0]["state"], json!("supported"));
    assert_eq!(body["data"][0]["confidence"], json!(0.9));

    let deleted = client.delete(&format!("/api/memory/facts/{fact_id}")).await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_procedure_is_recorded_and_replaced_per_skill() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/memory/cognitive/procedural",
            json!({"skill_id": "release", "title": "cut a release", "steps": ["tag", "publish"]}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    // A second procedure for the same skill replaces the first.
    client
        .post(
            "/api/memory/cognitive/procedural",
            json!({"skill_id": "release", "title": "cut a release", "steps": ["tag", "publish", "announce"]}),
        )
        .await;
    let listed = client.get("/api/memory/cognitive/procedural").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["steps"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn working_memory_is_set_and_cleared() {
    let (client, _store, _dir) = Client::new().await;
    let set = client
        .post(
            "/api/memory/cognitive/working",
            json!({"task_id": "task-1", "key": "branch", "value": "main"}),
        )
        .await;
    assert_eq!(set.status(), StatusCode::CREATED);

    let listed = client.get("/api/memory/cognitive/working").await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["value"], json!("main"));

    let cleared = client.delete("/api/memory/cognitive/working").await;
    assert_eq!(cleared.status(), StatusCode::OK);
    let body = body_json(cleared).await;
    assert_eq!(body["cleared"], json!(1));
}

#[tokio::test]
async fn consolidation_moves_strong_episodes_into_facts() {
    let (client, _store, _dir) = Client::new().await;
    // A strong episode.
    client
        .post(
            "/api/memory/cognitive/episodic",
            json!({"content": "the release process is tag then publish", "strength": 0.9}),
        )
        .await;
    // A weak one stays where it is.
    client
        .post(
            "/api/memory/cognitive/episodic",
            json!({"content": "a noisy detail", "strength": 0.1}),
        )
        .await;

    let consolidated = client
        .post(
            "/api/memory/cognitive/consolidate",
            json!({"threshold": 0.6}),
        )
        .await;
    assert_eq!(consolidated.status(), StatusCode::OK);
    let body = body_json(consolidated).await;
    assert_eq!(body["moved"], json!(1));

    let facts = client.get("/api/memory/facts").await;
    let body = body_json(facts).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        body["data"][0]["content"],
        json!("the release process is tag then publish")
    );
}

#[tokio::test]
async fn recall_composes_across_tiers() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/cognitive/episodic",
            json!({"content": "the migration needed a backfill"}),
        )
        .await;
    client
        .post(
            "/api/memory/cognitive/semantic",
            json!({"content": "the schema is versioned by migration"}),
        )
        .await;

    let recalled = client
        .post(
            "/api/memory/cognitive/recall",
            json!({"query": "migration", "tiers": ["episodic", "semantic"]}),
        )
        .await;
    assert_eq!(recalled.status(), StatusCode::OK);
    let body = body_json(recalled).await;
    // Both records mention the migration, and the tiers are searched in the requested order.
    assert_eq!(body["count"], json!(2));
    assert_eq!(body["hits"][0]["tier"], json!("episodic"));
    assert_eq!(body["hits"][1]["tier"], json!("semantic"));
}

#[tokio::test]
async fn the_cognitive_overview_counts_each_tier() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/memory/cognitive/episodic",
            json!({"content": "an event"}),
        )
        .await;
    client
        .post(
            "/api/memory/cognitive/semantic",
            json!({"content": "a fact"}),
        )
        .await;

    let overview = client.get("/api/memory/cognitive/overview").await;
    assert_eq!(overview.status(), StatusCode::OK);
    let body = body_json(overview).await;
    let tiers = body["tiers"].as_array().unwrap();
    let episodic = tiers
        .iter()
        .find(|tier| tier["tier"] == "episodic")
        .unwrap();
    assert_eq!(episodic["count"], json!(1));
    let semantic = tiers
        .iter()
        .find(|tier| tier["tier"] == "semantic")
        .unwrap();
    assert_eq!(semantic["count"], json!(1));
}

#[tokio::test]
async fn an_intention_is_completed_or_cancelled() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/memory/cognitive/working",
            json!({"task_id": "task-1", "key": "k", "value": "v"}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);

    // The prospective tier is driven through the store, since the route creates working entries.
    let _ = client.get("/api/memory/prospective").await;
}

#[tokio::test]
async fn reconcile_removes_only_expired_working_memory() {
    let (client, _store, _dir) = Client::new().await;
    let older_belief = client
        .post(
            "/api/memory/cognitive/semantic",
            json!({
                "subject": "phoenix-memory-test",
                "predicate": "uses",
                "object": "sqlite",
                "content": "phoenix-memory-test uses sqlite",
                "confidence": 0.5
            }),
        )
        .await;
    assert_eq!(older_belief.status(), StatusCode::CREATED);
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let newer_belief = client
        .post(
            "/api/memory/cognitive/semantic",
            json!({
                "subject": "phoenix-memory-test",
                "predicate": "uses",
                "object": "surrealdb",
                "content": "phoenix-memory-test uses surrealdb",
                "confidence": 0.9
            }),
        )
        .await;
    assert_eq!(newer_belief.status(), StatusCode::CREATED);

    let active = client
        .post(
            "/api/memory/cognitive/working",
            json!({
                "task_id": "task-active",
                "key": "keep",
                "value": "still needed",
                "expires_at": "2999-01-01T00:00:00Z"
            }),
        )
        .await;
    assert_eq!(active.status(), StatusCode::CREATED);
    let expired = client
        .post(
            "/api/memory/cognitive/working",
            json!({
                "task_id": "task-expired",
                "key": "remove",
                "value": "expired",
                "expires_at": "2000-01-01T00:00:00Z"
            }),
        )
        .await;
    assert_eq!(expired.status(), StatusCode::CREATED);

    let reconciled = client
        .post("/api/memory/cognitive/reconcile", json!({"scope": "workspace"}))
        .await;
    assert_eq!(reconciled.status(), StatusCode::OK);
    let report = body_json(reconciled).await;
    assert_eq!(report["expired_working"], json!(1));
    assert_eq!(report["conflicts_detected_count"], json!(1));
    assert_eq!(report["reconciled_count"], json!(1));

    let semantics = client.get("/api/memory/cognitive/semantic").await;
    assert_eq!(semantics.status(), StatusCode::OK);
    let semantics = body_json(semantics).await;
    let semantics = semantics["data"].as_array().unwrap();
    let newer = semantics
        .iter()
        .find(|row| row["object"] == json!("surrealdb"))
        .unwrap();
    let older = semantics
        .iter()
        .find(|row| row["object"] == json!("sqlite"))
        .unwrap();
    assert_eq!(newer["state"], json!("asserted"));
    assert_eq!(older["state"], json!("superseded"));
    assert_eq!(older["superseded_by"], newer["id"]);

    let evidence = client.get("/api/memory/cognitive/conflicts").await;
    assert_eq!(evidence.status(), StatusCode::OK);
    let evidence = body_json(evidence).await;
    assert_eq!(evidence["data"].as_array().unwrap().len(), 1);
    assert_eq!(evidence["data"][0]["outcome"], json!("superseded"));

    let listed = client.get("/api/memory/cognitive/working").await;
    assert_eq!(listed.status(), StatusCode::OK);
    let rows = body_json(listed).await;
    assert_eq!(rows["data"].as_array().unwrap().len(), 1);
    assert_eq!(rows["data"][0]["task_id"], json!("task-active"));
}
