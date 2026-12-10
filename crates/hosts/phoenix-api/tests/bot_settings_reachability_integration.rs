//! Reachability coverage for the frontend's `/api/bots/{name}/settings...`
//! calls.
//!
//! The settings behavior is owned by the `phoenix-bot` plugin's `BotService`;
//! the host only serves it at the `/api/bots` paths
//! `frontend/src/lib/bot-settings.ts` calls. These tests drive the composed
//! host router the Gateway serves against an isolated namespace/database on
//! the configured external SurrealDB service - never a local or in-memory
//! datastore - and remove that database at the end.

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn external_app() -> (Router, SurrealRepositories, String) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings::default();
    settings.namespace = "phoenix_test".into();
    settings.database = format!("api_bot_settings_reach_{}", uuid::Uuid::new_v4().simple());
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value["host"].as_str().expect("endpoint host is configured");
                let port = value["surreal"]
                    .as_u64()
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let database = settings.database.clone();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
        .expect("configured external SurrealDB");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "bot settings route tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = phoenix_config::Config::default();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras::default(),
    );
    (app, repositories, database)
}

/// Create one bot through the compat store facade, exactly as the workforce
/// routes do, and return its row.
async fn create_bot(repositories: &SurrealRepositories) -> phoenix_storage_surrealdb::BotRow {
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    store
        .create_bot(
            "settings-worker",
            Some("Settings Worker"),
            "general",
            Some("You keep the settings honest."),
            None,
            None,
            &[],
            &[],
            &[],
            None,
            1,
            None,
            "test",
        )
        .await
        .expect("create bot")
}

async fn request(app: &Router, method: &str, path: &str, body: Option<Value>) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    let body = if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).expect("valid request"))
        .await
        .expect("router responded")
}

async fn json(response: Response) -> Value {
    serde_json::from_slice(
        &to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("read body"),
    )
    .expect("JSON body")
}

async fn cleanup(repositories: SurrealRepositories, database: String) {
    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}

/// Requirement 1: the index the frontend reads is served at `/api/bots`, not
/// only on the plugin's own prefix.
#[tokio::test]
async fn settings_index_is_served_at_the_bots_path() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;

    let response = request(
        &app,
        "GET",
        &format!("/api/bots/{}/settings", bot.name),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = json(response).await;
    assert!(
        body["sections"].is_object(),
        "GET /api/bots/{{id}}/settings must answer the section index: {body}"
    );

    cleanup(repositories, database).await;
}

/// Requirement 2: a write is readable back and bumps the version.
#[tokio::test]
async fn settings_put_then_get_round_trips_and_bumps_the_version() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;
    let path = format!("/api/bots/{}/settings/general", bot.name);

    let written = request(
        &app,
        "PUT",
        &path,
        Some(json!({"value": {"display_name": "Ops", "heartbeat": "30s"}})),
    )
    .await;
    assert_eq!(written.status(), StatusCode::OK);
    let written = json(written).await;
    assert_eq!(written["section"], "general");
    assert_eq!(written["value"]["display_name"], "Ops");
    assert_eq!(written["version"], 1);

    let read = request(&app, "GET", &path, None).await;
    assert_eq!(read.status(), StatusCode::OK);
    let read = json(read).await;
    assert_eq!(read["value"], written["value"]);
    assert_eq!(read["version"], 1);

    let updated = request(
        &app,
        "PUT",
        &path,
        Some(json!({"value": {"display_name": "Ops 2"}, "expected_version": 1})),
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    assert_eq!(json(updated).await["version"], 2);

    let read = json(request(&app, "GET", &path, None).await).await;
    assert_eq!(read["value"]["display_name"], "Ops 2");
    assert_eq!(read["version"], 2);

    cleanup(repositories, database).await;
}

/// Requirement 3: a stale optimistic token is a conflict and never overwrites.
#[tokio::test]
async fn stale_version_put_conflicts_and_keeps_the_stored_value() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;
    let path = format!("/api/bots/{}/settings/general", bot.name);

    let created = request(
        &app,
        "PUT",
        &path,
        Some(json!({"value": {"display_name": "Ops"}})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);

    let stale = request(
        &app,
        "PUT",
        &path,
        Some(json!({"value": {"display_name": "Stale"}, "expected_version": 0})),
    )
    .await;
    assert_eq!(stale.status(), StatusCode::CONFLICT);

    let read = json(request(&app, "GET", &path, None).await).await;
    assert_eq!(read["value"]["display_name"], "Ops");
    assert_eq!(read["version"], 1);

    cleanup(repositories, database).await;
}

/// Requirement 4: an unknown section is a 404, on read and on write.
#[tokio::test]
async fn unknown_section_is_a_404() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;

    let read = request(
        &app,
        "GET",
        &format!("/api/bots/{}/settings/nope", bot.name),
        None,
    )
    .await;
    assert_eq!(read.status(), StatusCode::NOT_FOUND);

    let write = request(
        &app,
        "PUT",
        &format!("/api/bots/{}/settings/nope", bot.name),
        Some(json!({"value": {}})),
    )
    .await;
    assert_eq!(write.status(), StatusCode::NOT_FOUND);

    let unknown_bot = request(&app, "GET", "/api/bots/no-such-bot/settings", None).await;
    assert_eq!(unknown_bot.status(), StatusCode::NOT_FOUND);

    cleanup(repositories, database).await;
}

/// Requirement 5: no settings response ever carries a secret value.
#[tokio::test]
async fn settings_responses_never_carry_a_secret() {
    let (app, repositories, database) = external_app().await;
    let bot = create_bot(&repositories).await;
    let path = format!("/api/bots/{}/settings/providers", bot.name);
    let secret = "sk-live-secret";

    let written = request(
        &app,
        "PUT",
        &path,
        Some(json!({"value": {
            "routing": [{"provider": "openai", "api_key": secret}],
            "fallbacks": ["anthropic"]
        }})),
    )
    .await;
    assert_eq!(written.status(), StatusCode::OK);
    let written = json(written).await;
    assert!(
        !written.to_string().contains(secret),
        "the write response leaked the secret: {written}"
    );
    assert_eq!(written["value"]["routing"][0]["provider"], "openai");

    let read = json(request(&app, "GET", &path, None).await).await;
    assert!(
        !read.to_string().contains(secret),
        "the section read leaked the secret: {read}"
    );

    let index = json(
        request(
            &app,
            "GET",
            &format!("/api/bots/{}/settings", bot.name),
            None,
        )
        .await,
    )
    .await;
    assert!(
        !index.to_string().contains(secret),
        "the index read leaked the secret: {index}"
    );

    cleanup(repositories, database).await;
}
