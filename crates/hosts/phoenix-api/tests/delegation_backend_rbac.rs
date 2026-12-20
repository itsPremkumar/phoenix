//! Route-level RBAC pin (SWM-2) for `PUT /api/delegation/backend`.
//!
//! The handler extracts a `Principal` and requires `Settings:Write` before it
//! mutates the process-wide delegation switch. This drives the real host
//! router against an isolated database of the external SurrealDB test service
//! with real `AuthService` sessions - never a mocked principal:
//!
//! - a viewer (registered account, read-only role) gets 403 and the switch
//!   keeps its configured value;
//! - the owner gets 200 and the switch changes.
//!
//! The switch is observable through `GET /api/delegation/routing`, which
//! reports the current `configured` backend.

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::response::Response;
use axum::Router;
use phoenix_storage_surrealdb::SurrealRepositories;
use serde_json::{json, Value};
use tower::ServiceExt;

mod support {
    include!("support/json.rs");
}

use support::json;

const PASSWORD: &str = "Isolated-Delegation-2026!";
const OWNER_EMAIL: &str = "owner@delegation.fixture";
const VIEWER_EMAIL: &str = "viewer@delegation.fixture";
/// The backend the process starts configured with: a valid backend name that
/// no provider installs, so a successful switch to the installed `default`
/// backend is observable in the stored value.
const SEEDED_BACKEND: &str = "seeded_backend";
const INSTALLED_BACKEND: &str = "default";

struct Fixture {
    app: Router,
    repositories: SurrealRepositories,
    database: String,
}

/// Opens the composed host router on a fresh isolated database of the
/// external test store with authentication enabled. Fails closed: there is no
/// embedded fallback.
async fn external_app() -> Fixture {
    let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
        .expect("the isolated external SurrealDB test store is configured");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "the RBAC test runs only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories =
        SurrealRepositories::open(&surreal, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .expect("open the isolated external database");
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.allow_registration = true;
    config.auth.secure_cookies = false;
    config.delegation.backend = SEEDED_BACKEND.to_owned();
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    let app = phoenix_api::router_with_extras(
        store,
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            identity_repository: Some(repositories.identity.clone()),
            ownership_repository: Some(repositories.ownership.clone()),
            health_repository: Some(repositories.health.clone()),
            ..phoenix_api::Extras::default()
        },
    );
    Fixture {
        app,
        repositories,
        database,
    }
}

async fn cleanup(fixture: Fixture) {
    fixture
        .repositories
        .engine
        .remove_database(&fixture.database)
        .await
        .expect("remove the isolated test database");
}

/// Sends one request, optionally presenting a session token as a bearer
/// credential (the real `AuthService::resolve_bearer` path, no test bypass).
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    body: Option<Value>,
    bearer: Option<&str>,
) -> Response {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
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

/// Logs in through the real local login route and returns the session token
/// (the value of the session cookie) to present as a bearer credential.
async fn login(app: &Router, email: &str) -> String {
    let response = request(
        app,
        "POST",
        "/api/v1/auth/login/local",
        Some(json!({"email": email, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK, "logging in `{email}`");
    let set_cookie = response.headers()[header::SET_COOKIE]
        .to_str()
        .expect("the login answer sets a session cookie");
    set_cookie
        .split(';')
        .next()
        .expect("the cookie pair")
        .split_once('=')
        .expect("the cookie carries a value")
        .1
        .to_owned()
}

async fn roles(app: &Router, bearer: &str) -> Value {
    let response = request(app, "GET", "/api/v1/auth/me", None, Some(bearer)).await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "reading the caller identity"
    );
    json(response).await["roles"].clone()
}

async fn configured_backend(app: &Router, bearer: &str) -> Value {
    let response = request(app, "GET", "/api/delegation/routing", None, Some(bearer)).await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "reading the delegation routing"
    );
    json(response).await["configured"].clone()
}

#[tokio::test]
async fn a_viewer_cannot_write_the_delegation_switch_but_the_owner_can() {
    let fixture = external_app().await;

    let initialized = request(
        &fixture.app,
        "POST",
        "/api/v1/auth/initialize",
        Some(json!({"email": OWNER_EMAIL, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(
        initialized.status(),
        StatusCode::OK,
        "initializing the owner"
    );
    let registered = request(
        &fixture.app,
        "POST",
        "/api/v1/auth/register",
        Some(json!({"email": VIEWER_EMAIL, "password": PASSWORD})),
        None,
    )
    .await;
    assert_eq!(
        registered.status(),
        StatusCode::OK,
        "registering the viewer"
    );

    let owner = login(&fixture.app, OWNER_EMAIL).await;
    let viewer = login(&fixture.app, VIEWER_EMAIL).await;
    assert_eq!(roles(&fixture.app, &owner).await, json!(["owner"]));
    assert_eq!(roles(&fixture.app, &viewer).await, json!(["viewer"]));

    // The process starts configured with the seeded backend.
    assert_eq!(
        configured_backend(&fixture.app, &owner).await,
        json!(SEEDED_BACKEND)
    );

    // A viewer holds only read permissions: the settings write is refused
    // before the switch is touched.
    let denied = request(
        &fixture.app,
        "PUT",
        "/api/delegation/backend",
        Some(json!({"backend": INSTALLED_BACKEND})),
        Some(&viewer),
    )
    .await;
    assert_eq!(
        denied.status(),
        StatusCode::FORBIDDEN,
        "a viewer must not write the process-wide delegation switch"
    );
    assert_eq!(
        configured_backend(&fixture.app, &owner).await,
        json!(SEEDED_BACKEND),
        "the refused write did not change the switch"
    );

    // The owner may write it, and the change is visible afterwards.
    let allowed = request(
        &fixture.app,
        "PUT",
        "/api/delegation/backend",
        Some(json!({"backend": INSTALLED_BACKEND})),
        Some(&owner),
    )
    .await;
    assert_eq!(
        allowed.status(),
        StatusCode::OK,
        "the owner may select an installed backend"
    );
    assert_eq!(json(allowed).await["configured"], json!(INSTALLED_BACKEND));
    assert_eq!(
        configured_backend(&fixture.app, &owner).await,
        json!(INSTALLED_BACKEND),
        "the accepted write changed the switch"
    );

    cleanup(fixture).await;
}
