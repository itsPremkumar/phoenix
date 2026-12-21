//! End-to-end tests for the workforce surface.
//!
//! These tests run against an isolated database of the external SurrealDB test
//! service (normally through `powershell/tests/Run-IsolatedDbTests.ps1`). There
//! is no embedded engine: without the test service endpoint the tests fail
//! instead of falling back to a local datastore.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use http::Request;
use phoenix_config::Config;
use phoenix_models::build_router;
use phoenix_storage_surrealdb::{Store, SurrealRepositories, LOCAL_OWNER_SCOPE};
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

/// The browser origin the tests trust for cookie-authenticated mutations.
const ORIGIN: &str = "http://127.0.0.1:3033";

struct Client {
    app: axum::Router,
    cookie: String,
}

impl Client {
    async fn new() -> (Self, Store) {
        Self::open(Config::default()).await
    }

    /// Opens the app on the isolated external store with `config`, auth on and
    /// the trusted test origin, and logs in the owner.
    async fn open(mut config: Config) -> (Self, Store) {
        let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
            .expect("the isolated external SurrealDB test store is configured");
        assert!(
            matches!(
                surreal.endpoint,
                phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
            ),
            "the workforce tests run only against the external SurrealDB service"
        );
        let repositories = SurrealRepositories::open(&surreal, LOCAL_OWNER_SCOPE)
            .await
            .expect("open the isolated external database");
        let store = repositories.store_for_owner(LOCAL_OWNER_SCOPE);
        config.auth.enabled = true;
        config.auth.secure_cookies = false;
        // Cookie-authenticated mutations require a trusted browser Origin.
        config.server.cors_origins = vec![ORIGIN.into()];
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
        (Self { app, cookie }, store)
    }

    async fn send(&self, request: Request<Body>) -> axum::response::Response {
        let (mut parts, body) = request.into_parts();
        parts.headers.insert(
            header::COOKIE,
            header::HeaderValue::from_str(&self.cookie).unwrap(),
        );
        parts
            .headers
            .insert(header::ORIGIN, header::HeaderValue::from_static(ORIGIN));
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

/// Create a bot and return its id.
async fn create_bot(client: &Client, name: &str) -> String {
    let response = client
        .post(
            "/api/bots",
            json!({"name": name, "role": "coder", "department": "engineering"}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    body_json(response).await["data"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn a_declared_capability_is_requested_and_never_granted() {
    let (client, _store) = Client::new().await;
    let bot_id = create_bot(&client, "alpha").await;

    let set = client
        .put(
            &format!("/api/bots/{bot_id}/capabilities"),
            json!({"capabilities": ["read"], "toolsets": ["filesystem"], "skills": []}),
        )
        .await;
    assert_eq!(set.status(), StatusCode::OK);

    let read = client
        .get(&format!("/api/bots/{bot_id}/capabilities"))
        .await;
    let body = body_json(read).await;
    // Canonical source: company_workforce.rs::bot_capabilities ->
    // phoenix-bot bot_service.rs::get_capabilities. Nothing measures a grant in
    // this build, so the measured grant stays empty and the declaration is
    // echoed only as the request.
    assert_eq!(body["capabilities"], json!([]));
    assert_eq!(body["requested_capabilities"], json!(["read"]));
    assert_eq!(body["toolsets"], json!(["filesystem"]));
    assert_eq!(body["effective_capabilities"], Value::Null);
    // The effect names the honest state: no live ceiling was read.
    assert_eq!(body["effect"], json!("not_measured"));
}

#[tokio::test]
async fn a_model_configuration_is_stored_and_previewed() {
    let mut config = Config::default();
    // The model-config routes validate every reference against the configured
    // catalogue, so the harness config declares the model this test saves.
    config.models.push(phoenix_config::ModelConfig {
        id: "fast-model".into(),
        provider: "smoke".into(),
        model: "fast-model".into(),
        display_name: "Fast model".into(),
        ..Default::default()
    });
    let (client, _store) = Client::open(config).await;
    let bot_id = create_bot(&client, "alpha").await;

    let set = client
        .put(
            &format!("/api/bots/{bot_id}/model-config"),
            json!({"config": {"primary": "fast-model", "sampling": {"temperature": 0.2}}}),
        )
        .await;
    // Canonical source: company_workforce.rs::set_bot_model_config stores the
    // `config` block and answers the resolved envelope (200 only when the
    // catalogue validates it).
    assert_eq!(set.status(), StatusCode::OK);
    let body = body_json(set).await;
    assert_eq!(body["config"]["primary"], json!("fast-model"));
    assert_eq!(body["valid"], json!(true));
    assert_eq!(body["resolved"]["plan"]["primary"], json!("fast-model"));
    assert_eq!(
        body["resolved"]["plan"]["primary_source"],
        json!("bot.model_config")
    );
    assert_eq!(
        body["resolved"]["plan"]["sampling"]["temperature"],
        json!(0.2)
    );

    let read = client
        .get(&format!("/api/bots/{bot_id}/model-config"))
        .await;
    assert_eq!(read.status(), StatusCode::OK);
    let body = body_json(read).await;
    // Canonical source: company_workforce.rs::bot_model_config reads the
    // stored block back under the bot id.
    assert_eq!(body["config"]["primary"], json!("fast-model"));
    assert_eq!(
        body["resolved"]["plan"]["sampling"]["temperature"],
        json!(0.2)
    );

    // The preview reports which models the configuration knows about.
    let preview = client
        .post(
            &format!("/api/bots/{bot_id}/model-config/preview"),
            json!({"config": {"primary": "fast-model"}}),
        )
        .await;
    assert_eq!(preview.status(), StatusCode::OK);
    let body = body_json(preview).await;
    // Canonical source: company_workforce.rs::preview_bot_model_config
    // reports the configured catalogue instead of a fabricated one.
    assert_eq!(body["known_models"], json!(["fast-model"]));
    assert_eq!(body["valid"], json!(true));

    let cleared = client
        .delete(&format!("/api/bots/{bot_id}/model-config"))
        .await;
    // Canonical source: company_workforce.rs::clear_bot_model_config answers
    // the cleared report, not an empty 204.
    assert_eq!(cleared.status(), StatusCode::OK);
    assert_eq!(body_json(cleared).await["cleared"], json!(true));
}

#[tokio::test]
async fn a_routine_is_created_and_removed() {
    let (client, _store) = Client::new().await;
    let bot_id = create_bot(&client, "alpha").await;

    let created = client
        .post(
            &format!("/api/bots/{bot_id}/routines"),
            json!({"name": "cut-a-release", "steps": ["tag", "publish"]}),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = body_json(created).await;
    assert_eq!(body["name"], json!("cut-a-release"));
    assert_eq!(body["steps"].as_array().unwrap().len(), 2);

    let listed = client.get(&format!("/api/bots/{bot_id}/routines")).await;
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    let removed = client
        .delete(&format!("/api/bots/{bot_id}/routines/cut-a-release"))
        .await;
    // Canonical source: company_workforce.rs::delete_bot_routine ->
    // routine_deletion_json. A routine has no scheduler task in this build, so
    // the route answers a JSON report instead of an empty 204.
    assert_eq!(removed.status(), StatusCode::OK);
    let body = body_json(removed).await;
    assert_eq!(body["routine"], json!("cut-a-release"));
    assert_eq!(body["removed"], json!(true));
    assert_eq!(body["task_deletion"], json!("no_task_recorded"));
}

#[tokio::test]
async fn the_organisation_chart_groups_bots_by_department() {
    let (client, _store) = Client::new().await;
    create_bot(&client, "alpha").await;
    create_bot(&client, "beta").await;

    let chart = client.get("/api/bots/organization-chart").await;
    assert_eq!(chart.status(), StatusCode::OK);
    let body = body_json(chart).await;
    let departments = body["data"].as_array().unwrap();
    assert_eq!(departments.len(), 1);
    assert_eq!(departments[0]["department"], json!("engineering"));
    assert_eq!(departments[0]["members"].as_array().unwrap().len(), 2);

    let departments = client.get("/api/bots/departments").await;
    let body = body_json(departments).await;
    assert_eq!(body["data"][0]["bots"], json!(2));
}

#[tokio::test]
async fn a_bot_can_be_cloned_and_the_clone_is_independent() {
    let (client, _store) = Client::new().await;
    let bot_id = create_bot(&client, "alpha").await;

    let cloned = client
        .post(
            &format!("/api/bots/{bot_id}/clone"),
            json!({"name": "alpha-copy"}),
        )
        .await;
    assert_eq!(cloned.status(), StatusCode::CREATED);
    let body = body_json(cloned).await;
    assert_eq!(body["name"], json!("alpha-copy"));
    assert_ne!(body["id"], json!(bot_id));
}

#[tokio::test]
async fn an_escalation_pauses_the_bot() {
    let (client, _store) = Client::new().await;
    let bot_id = create_bot(&client, "alpha").await;

    let escalated = client
        .post(
            &format!("/api/bots/{bot_id}/escalate"),
            json!({"reason": "the task needs a human"}),
        )
        .await;
    assert_eq!(escalated.status(), StatusCode::OK);

    let mode = client.get(&format!("/api/bots/{bot_id}/mode")).await;
    let body = body_json(mode).await;
    // Pausing is a flag on the profile, not a lifecycle transition.
    assert_eq!(body["paused"], json!(true));
    assert_eq!(body["paused_reason"], json!("the task needs a human"));
    assert_eq!(body["state"], json!("active"));
}

#[tokio::test]
async fn the_subagent_control_plane_spawns_and_completes_a_subagent() {
    let (client, _store) = Client::new().await;

    let spawned = client
        .post(
            "/api/subagents/control/spawn",
            json!({"name": "researcher-1", "role": "researcher"}),
        )
        .await;
    assert_eq!(spawned.status(), StatusCode::CREATED);
    let body = body_json(spawned).await;
    assert_eq!(body["name"], json!("researcher-1"));
    assert_eq!(body["state"], json!("active"));

    let checkpointed = client
        .post(
            "/api/subagents/control/researcher-1/checkpoint",
            json!({"step": 3}),
        )
        .await;
    assert_eq!(checkpointed.status(), StatusCode::OK);

    let heartbeated = client
        .post("/api/subagents/control/researcher-1/heartbeat", json!({}))
        .await;
    assert_eq!(heartbeated.status(), StatusCode::OK);

    let control = client.get("/api/subagents/control").await;
    let body = body_json(control).await;
    assert_eq!(body["subagents"], json!(1));
    assert_eq!(body["active"], json!(1));

    let cancelled = client
        .post("/api/subagents/control/researcher-1/cancel", json!({}))
        .await;
    assert_eq!(cancelled.status(), StatusCode::OK);
    let body = body_json(cancelled).await;
    assert_eq!(body["state"], json!("cancelled"));
}

#[tokio::test]
async fn promoting_a_subagent_changes_the_role_only() {
    let (client, _store) = Client::new().await;
    client
        .post(
            "/api/subagents/control/spawn",
            json!({"name": "helper", "role": "general"}),
        )
        .await;

    let promoted = client
        .post(
            "/api/subagents/control/promote",
            json!({"name": "helper", "role": "reviewer"}),
        )
        .await;
    assert_eq!(promoted.status(), StatusCode::OK);
    let body = body_json(promoted).await;
    assert_eq!(body["role"], json!("reviewer"));
    // Promotion does not grant a tool or a capability.
    assert!(body.get("tools").is_none());
    assert!(body.get("capabilities").is_none());
}

#[tokio::test]
async fn planning_a_subagent_does_not_spawn_one() {
    let (client, _store) = Client::new().await;
    let planned = client
        .post("/api/subagents/plan", json!({"count": 4}))
        .await;
    assert_eq!(planned.status(), StatusCode::OK);
    let body = body_json(planned).await;
    assert_eq!(body["planned"], json!(4));
    assert_eq!(body["spawned"], json!(false));

    let control = client.get("/api/subagents/control").await;
    let body = body_json(control).await;
    assert_eq!(body["subagents"], json!(0));
}
