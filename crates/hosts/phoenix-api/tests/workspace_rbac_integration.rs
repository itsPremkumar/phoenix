//! Regression: workspace/hashline file routes must enforce the same RBAC as
//! the rest of the API. The auth middleware establishes identity only; without
//! a per-handler permission check a `viewer` (read-only) account could write
//! arbitrary files inside the configured workspace roots.

use axum::body::{to_bytes, Body};
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:3034";
const PASSWORD: &str = "Isolated-Viewer-2026!";

async fn application(root: &std::path::Path) -> Router {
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
    config.security.workspace_roots = vec![root.to_path_buf()];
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

async fn login_cookie(app: &Router, email: &str) -> String {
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
async fn a_viewer_cannot_write_workspace_files_or_edit_lines() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("note.txt"), "original\n").unwrap();
    let app = application(root).await;

    assert_eq!(
        request(
            &app,
            "POST",
            "/api/v1/auth/initialize",
            Some(json!({"email":"owner@fixture.test", "password":PASSWORD})),
            None,
        )
        .await
        .status(),
        StatusCode::OK
    );
    let registered = request(
        &app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email":"viewer@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    assert_eq!(registered.status(), StatusCode::OK);
    let viewer = login_cookie(&app, "viewer@fixture.test").await;

    let write = request(
        &app,
        "PUT",
        "/api/workspace/fs/write",
        Some(json!({"path": "note.txt", "content": "overwritten"})),
        Some(&viewer),
    )
    .await;
    assert_eq!(write.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "original\n"
    );

    let edit = request(
        &app,
        "POST",
        "/api/hashline/edit",
        Some(json!({"path": "note.txt", "edits": []})),
        Some(&viewer),
    )
    .await;
    assert_eq!(edit.status(), StatusCode::FORBIDDEN);

    let owner = login_cookie(&app, "owner@fixture.test").await;
    let allowed = request(
        &app,
        "PUT",
        "/api/workspace/fs/write",
        Some(json!({"path": "note.txt", "content": "owner write"})),
        Some(&owner),
    )
    .await;
    assert!(allowed.status().is_success());
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "owner write"
    );
}

#[tokio::test]
async fn viewer_can_still_read_workspace_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("note.txt"), "readable\n").unwrap();
    let app = application(root).await;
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
        Some(json!({"email":"viewer@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    let viewer = login_cookie(&app, "viewer@fixture.test").await;
    let response = request(
        &app,
        "GET",
        "/api/workspace/fs/read?path=note.txt",
        None,
        Some(&viewer),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(
        &to_bytes(response.into_body(), 32 * 1024).await.unwrap(),
    )
    .unwrap();
    assert_eq!(body["content"], "readable\n");
}
