//! Route-level coverage for the war-room lifecycle gap recorded in
//! `docs/consolidation/audits/crud-coverage-2026-12-06.md`: create and
//! contribution existed, close and delete had no route.
//!
//! These tests follow the external-store route test pattern: an isolated
//! namespace/database on the configured SurrealDB service, never a local or
//! in-memory datastore. The test removes its database at the end.

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn external_app() -> (
    Router,
    phoenix_storage_surrealdb::SurrealRepositories,
    String,
) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings::default();
    settings.namespace = "phoenix_test".into();
    settings.database = format!("api_war_rooms_{}", uuid::Uuid::new_v4().simple());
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
        "war-room lifecycle route tests require the configured external SurrealDB service"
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

#[tokio::test]
async fn war_room_lifecycle_create_contribute_close_and_delete() {
    let (app, repositories, database) = external_app().await;

    // Create: the route existed before this gap fix and must keep working.
    let created = request(
        &app,
        "POST",
        "/api/war-rooms",
        Some(json!({"question": "Should the lifecycle be completed?", "policy": "majority"})),
    )
    .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let created = json(created).await;
    let room_id = created["data"]["id"]
        .as_str()
        .expect("created room id")
        .to_string();
    assert_eq!(created["data"]["state"], "open");

    // Typed 400s: an unusable question and an unknown quorum policy.
    let empty_question = request(
        &app,
        "POST",
        "/api/war-rooms",
        Some(json!({"question": "   "})),
    )
    .await;
    assert_eq!(empty_question.status(), StatusCode::BAD_REQUEST);
    let bad_policy = request(
        &app,
        "POST",
        "/api/war-rooms",
        Some(json!({"question": "Is this policy real?", "policy": "nobody"})),
    )
    .await;
    assert_eq!(bad_policy.status(), StatusCode::BAD_REQUEST);

    // Contribute: an "unsure" vote cannot meet a majority quorum, so the room
    // is still open afterwards and the close route can be exercised.
    let contributed = request(
        &app,
        "POST",
        &format!("/api/war-rooms/{room_id}/contributions"),
        Some(json!({"author": "operator", "stance": "unsure", "body": "I need more evidence."})),
    )
    .await;
    assert_eq!(contributed.status(), StatusCode::OK);
    let contributed = json(contributed).await;
    assert_eq!(contributed["room"]["state"], "open");
    assert_eq!(contributed["agreed"], false);

    // Close: the missing lifecycle write.
    let closed = request(
        &app,
        "POST",
        &format!("/api/war-rooms/{room_id}/close"),
        None,
    )
    .await;
    assert_eq!(closed.status(), StatusCode::OK);
    let closed = json(closed).await;
    assert_eq!(closed["data"]["state"], "closed");
    assert!(closed["data"]["closed_at"].is_string());

    // Closing twice is a conflict, not a second close and not a 404.
    let again = request(
        &app,
        "POST",
        &format!("/api/war-rooms/{room_id}/close"),
        None,
    )
    .await;
    assert_eq!(again.status(), StatusCode::CONFLICT);

    // A contribution to a closed room is refused by the repository.
    let refused = request(
        &app,
        "POST",
        &format!("/api/war-rooms/{room_id}/contributions"),
        Some(json!({"author": "operator", "stance": "supports", "body": "Too late."})),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);

    // Unknown rooms are a typed 404 on both new routes.
    let unknown = phoenix_core::EventId::new().to_string();
    let missing_close = request(
        &app,
        "POST",
        &format!("/api/war-rooms/{unknown}/close"),
        None,
    )
    .await;
    assert_eq!(missing_close.status(), StatusCode::NOT_FOUND);
    let missing_delete = request(&app, "DELETE", &format!("/api/war-rooms/{unknown}"), None).await;
    assert_eq!(missing_delete.status(), StatusCode::NOT_FOUND);

    // Delete: the room and its contributions go away together.
    let deleted = request(&app, "DELETE", &format!("/api/war-rooms/{room_id}"), None).await;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);
    let gone = request(&app, "GET", &format!("/api/war-rooms/{room_id}"), None).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    let gone_again = request(&app, "DELETE", &format!("/api/war-rooms/{room_id}"), None).await;
    assert_eq!(gone_again.status(), StatusCode::NOT_FOUND);
    assert!(
        repositories
            .war_rooms
            .list_war_contributions(&room_id, 10)
            .await
            .expect("read contributions")
            .is_empty(),
        "deleting a room must not leave its contributions behind"
    );

    repositories
        .engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}
