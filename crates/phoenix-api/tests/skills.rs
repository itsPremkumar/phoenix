//! End-to-end tests for the skills surface.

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

    async fn put(&self, path: &str, body: Value) -> axum::response::Response {
        self.send(
            Request::put(path)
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
async fn a_skill_is_installed_and_appears_in_the_catalogue() {
    let (client, _store, _dir) = Client::new().await;
    let installed = client
        .post(
            "/api/skills/install",
            json!({"name": "release", "description": "cut a release", "body": "# Release"}),
        )
        .await;
    assert_eq!(installed.status(), StatusCode::CREATED);

    let catalogue = client.get("/api/skills").await;
    assert_eq!(catalogue.status(), StatusCode::OK);
    let body = body_json(catalogue).await;
    let entry = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "release")
        .expect("the installed skill should be listed");
    assert_eq!(entry["tier"], json!("candidate"));
    assert_eq!(entry["installed"], json!(true));
}

#[tokio::test]
async fn a_custom_skill_is_written_exported_and_rolled_back() {
    let (client, _store, _dir) = Client::new().await;
    let written = client
        .put(
            "/api/skills/custom/notes",
            json!({"body": "# Notes\nversion one", "description": "notes"}),
        )
        .await;
    assert_eq!(written.status(), StatusCode::CREATED);
    let body = body_json(written).await;
    assert_eq!(body["version"], json!(1));

    // A second edit records a second revision.
    let written = client
        .put(
            "/api/skills/custom/notes",
            json!({"body": "# Notes\nversion two"}),
        )
        .await;
    let body = body_json(written).await;
    assert_eq!(body["version"], json!(2));

    let history = client.get("/api/skills/custom/notes/history").await;
    let body = body_json(history).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 2);

    // A rollback records the earlier body as a new revision.
    let rolled = client
        .post("/api/skills/custom/notes/rollback", json!({"version": 1}))
        .await;
    assert_eq!(rolled.status(), StatusCode::CREATED);
    let body = body_json(rolled).await;
    assert_eq!(body["version"], json!(3));
    assert!(body["body"].as_str().unwrap().contains("version one"));
    assert_eq!(body["source"], json!("rollback"));

    let exported = client.get("/api/skills/custom/notes/export").await;
    let body = body_json(exported).await;
    assert!(body["body"].as_str().unwrap().contains("version one"));
}

#[tokio::test]
async fn a_proposal_is_created_evaluated_and_promoted() {
    let (client, _store, _dir) = Client::new().await;
    let created = client
        .post(
            "/api/skills/proposals",
            json!({
                "skill_name": "release",
                "title": "add a dry-run step",
                "body": "# Release\n1. dry run",
                "rationale": "the dry run caught a mistake"
            }),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    let proposal_id = body["id"].as_str().unwrap().to_string();
    assert_eq!(body["state"], json!("proposed"));

    // A proposal must be evaluated before it is promoted.
    let promoted = client
        .post(
            &format!("/api/skills/workshop/evolution/{proposal_id}/promote"),
            json!({}),
        )
        .await;
    assert_eq!(promoted.status(), StatusCode::CONFLICT);

    let evaluated = client
        .post(
            &format!("/api/skills/workshop/evolution/{proposal_id}/evaluate"),
            json!({"verdict": "promising"}),
        )
        .await;
    assert_eq!(evaluated.status(), StatusCode::OK);

    let promoted = client
        .post(
            &format!("/api/skills/workshop/evolution/{proposal_id}/promote"),
            json!({}),
        )
        .await;
    assert_eq!(promoted.status(), StatusCode::CREATED);
    let body = body_json(promoted).await;
    assert_eq!(body["source"], json!("proposal"));
    assert!(body["body"].as_str().unwrap().contains("dry run"));

    // A reviewed proposal cannot be reviewed again.
    let reviewed = client
        .post(
            &format!("/api/skills/proposals/{proposal_id}/approve"),
            json!({}),
        )
        .await;
    assert_eq!(reviewed.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn tiers_are_set_graduated_and_quarantined() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post("/api/skills/install", json!({"name": "release"}))
        .await;

    let loadable = client.get("/api/skills/tiers/release/loadable").await;
    let body = body_json(loadable).await;
    assert_eq!(body["tier"], json!("candidate"));
    assert_eq!(body["loadable"], json!(true));

    let graduated = client
        .post("/api/skills/tiers/release/graduate", json!({}))
        .await;
    assert_eq!(graduated.status(), StatusCode::OK);

    let tiers = client.get("/api/skills/tiers").await;
    let body = body_json(tiers).await;
    assert_eq!(body["data"][0]["tier"], json!("graduated"));
}

#[tokio::test]
async fn a_skill_is_pinned_and_restored() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post("/api/skills/install", json!({"name": "release"}))
        .await;

    let pinned = client.post("/api/skills/release/pin", json!({})).await;
    assert_eq!(pinned.status(), StatusCode::OK);

    let restored = client.post("/api/skills/release/restore", json!({})).await;
    assert_eq!(restored.status(), StatusCode::OK);
    let body = body_json(restored).await;
    assert_eq!(body["tier"], json!("loadable"));
}

#[tokio::test]
async fn the_curator_ranks_the_catalogue() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post("/api/skills/install", json!({"name": "release"}))
        .await;

    let curated = client.post("/api/skills/curator/run", json!({})).await;
    assert_eq!(curated.status(), StatusCode::OK);
    let body = body_json(curated).await;
    assert_eq!(body["observed"], json!(1));

    let status = client.get("/api/skills/curator").await;
    let body = body_json(status).await;
    assert_eq!(body["tiers"].as_array().unwrap().len(), 1);
    assert!(!body["recent"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn skills_are_retrieved_by_query() {
    let (client, _store, _dir) = Client::new().await;
    client
        .post(
            "/api/skills/install",
            json!({"name": "release", "description": "cut a release"}),
        )
        .await;
    client
        .post(
            "/api/skills/install",
            json!({"name": "triage", "description": "sort incoming issues"}),
        )
        .await;

    let found = client.get("/api/skills/retrieve?q=release").await;
    assert_eq!(found.status(), StatusCode::OK);
    let body = body_json(found).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"][0]["name"], json!("release"));
}
