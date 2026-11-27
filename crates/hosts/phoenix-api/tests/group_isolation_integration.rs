//! Regression: group rooms are tenant-scoped by `owner_id`. Handlers resolve
//! rooms by name only, so the auth layer must reject a room name belonging to
//! another principal before any handler (including the SSE stream) runs.

use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:3035";
const PASSWORD: &str = "Isolated-Group-2026!";

async fn application() -> Router {
    let repositories =
        phoenix_storage_surrealdb::SurrealRepositories::open_in_memory(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.allow_registration = true;
    config.auth.secure_cookies = false;
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            identity_repository: Some(repositories.identity),
            ownership_repository: Some(repositories.ownership),
            health_repository: Some(repositories.health),
            ..Default::default()
        },
    )
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Response {
    let mut builder = axum::http::Request::builder()
        .method(method)
        .uri(path)
        .header(header::ORIGIN, ORIGIN);
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    let body = if let Some(body) = body {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(body.to_string())
    } else {
        Body::empty()
    };
    app.clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap()
}

async fn cookie(app: &Router, email: &str) -> String {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(json!({"email": email, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn a_second_tenant_cannot_read_or_stream_another_tenants_room() {
    let app = application().await;
    request(
        &app,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email":"owner@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    request(
        &app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email":"other@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    let owner = cookie(&app, "owner@fixture.test").await;
    let created = request(
        &app,
        "POST",
        "/api/groups",
        Some(json!({"name":"private-room"})),
        Some(&owner),
    )
    .await;
    assert!(created.status().is_success(), "{:?}", created.status());

    let other = cookie(&app, "other@fixture.test").await;
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/groups",
            Some(json!({"name":"viewer-created-room"})),
            Some(&other),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a viewer must not be able to create rooms"
    );
    assert_eq!(
        request(
            &app,
            "POST",
            "/api/groups/private-room/messages",
            Some(json!({"content":"hi"})),
            Some(&other),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN,
        "a viewer must not be able to post into another owner's room"
    );
    for path in [
        "/api/groups/private-room",
        "/api/groups/private-room/messages",
        "/api/groups/private-room/stream",
    ] {
        assert_eq!(
            request(&app, "GET", path, None, Some(&other)).await.status(),
            StatusCode::NOT_FOUND,
            "{path} must not leak another owner's room"
        );
    }

    assert_eq!(
        request(
            &app,
            "GET",
            "/api/groups/private-room",
            None,
            Some(&owner)
        )
        .await
        .status(),
        StatusCode::OK
    );

    let listed = request(&app, "GET", "/api/groups", None, Some(&other)).await;
    assert_eq!(listed.status(), StatusCode::OK);
    let body = axum::body::to_bytes(listed.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert!(
        body["data"]
            .as_array()
            .is_some_and(|rooms| rooms.iter().all(|room| room["name"] != "private-room")),
        "/api/groups must not list another owner's rooms"
    );
}
