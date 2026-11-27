//! Regression: skill mutation routes must require `skills:write`. Previously
//! only identity was checked, so a `viewer` could install and modify skills.

use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:3036";
const PASSWORD: &str = "Isolated-Skills-2026!";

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
async fn a_viewer_cannot_install_or_edit_skills_but_can_list_them() {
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
        Some(json!({"email":"viewer@fixture.test", "password":PASSWORD})),
        None,
    )
    .await;
    let viewer = cookie(&app, "viewer@fixture.test").await;

    assert_eq!(
        request(
            &app,
            "POST",
            "/api/skills/install",
            Some(json!({"name":"viewer-skill"})),
            Some(&viewer),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            "PUT",
            "/api/skills/custom/viewer-skill",
            Some(json!({"body":"content"})),
            Some(&viewer),
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(&app, "GET", "/api/skills", None, Some(&viewer))
            .await
            .status(),
        StatusCode::OK
    );
}
