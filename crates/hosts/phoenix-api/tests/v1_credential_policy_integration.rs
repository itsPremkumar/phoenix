//! The OpenAI-compatible `/v1` surface must follow the same credential policy
//! as `/api`: a credential is required when auth (or a static API token) is
//! configured, a bogus credential is never trusted, and an auth-disabled
//! instance does not reject a stale cookie/bearer that it would accept as no
//! credential at all.
//!
//! These tests are DB-backed (`SurrealRepositories::open_isolated`); run them
//! through `powershell/tests/Run-IsolatedDbTests.ps1`.

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use axum::Router;
use tower::ServiceExt;

const API_TOKEN: &str = "v1-credential-policy-token";

/// Build the host router with an explicit auth/token configuration and return
/// the session cookie name the auth layer reads.
async fn application(auth_enabled: bool, api_token: Option<&str>) -> (Router, String) {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .unwrap();
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = auth_enabled;
    config.auth.secure_cookies = false;
    config.server.api_token = api_token.map(phoenix_security::Secret::new);
    let cookie_name = config.auth.session_cookie.clone();
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    let app = phoenix_api::router_with_extras(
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
    );
    (app, cookie_name)
}

async fn get(app: &Router, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut request = axum::http::Request::get(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

/// With auth enabled, `/v1` rejects exactly what `/api` rejects and accepts a
/// valid bearer credential (the OpenAI-compatible contract).
#[tokio::test]
async fn v1_requires_the_same_credential_as_api_when_auth_is_enabled() {
    let (app, cookie_name) = application(true, Some(API_TOKEN)).await;
    let bogus_cookie = format!("{cookie_name}=bogus");
    let bogus_bearer = "Bearer bogus".to_owned();
    let valid_bearer = format!("Bearer {API_TOKEN}");

    for path in ["/api/threads", "/v1/threads", "/v1/assistants"] {
        assert_eq!(
            get(&app, path, &[]).await.status(),
            StatusCode::UNAUTHORIZED,
            "no credential must be rejected on {path}"
        );
        assert_eq!(
            get(&app, path, &[("authorization", bogus_bearer.as_str())])
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "a bogus bearer must be rejected on {path}"
        );
        assert_eq!(
            get(&app, path, &[("cookie", bogus_cookie.as_str())])
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "a bogus session cookie must be rejected on {path}"
        );
        assert_eq!(
            get(&app, path, &[("authorization", valid_bearer.as_str())])
                .await
                .status(),
            StatusCode::OK,
            "a valid bearer must still reach {path}"
        );
    }
}

/// A configured static token stays mandatory when auth is disabled: neither a
/// missing nor a bogus credential is accepted on `/api` or `/v1`.
#[tokio::test]
async fn a_static_token_is_enforced_on_both_surfaces_when_auth_is_disabled() {
    let (app, cookie_name) = application(false, Some(API_TOKEN)).await;
    let bogus_cookie = format!("{cookie_name}=bogus");
    let bogus_bearer = "Bearer bogus".to_owned();
    let valid_bearer = format!("Bearer {API_TOKEN}");

    for path in ["/api/threads", "/v1/threads", "/v1/assistants"] {
        assert_eq!(
            get(&app, path, &[]).await.status(),
            StatusCode::UNAUTHORIZED,
            "the static token is mandatory on {path}"
        );
        assert_eq!(
            get(&app, path, &[("authorization", bogus_bearer.as_str())])
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "a bogus bearer must not be trusted on {path}"
        );
        assert_eq!(
            get(&app, path, &[("cookie", bogus_cookie.as_str())])
                .await
                .status(),
            StatusCode::UNAUTHORIZED,
            "a bogus session cookie must not be trusted on {path}"
        );
        assert_eq!(
            get(&app, path, &[("authorization", valid_bearer.as_str())])
                .await
                .status(),
            StatusCode::OK,
            "the static token must reach {path}"
        );
    }
}

/// With auth disabled and no token, an invalid cookie/bearer must behave like
/// no credential at all (BND2-5) instead of locking the caller out with a 401.
#[tokio::test]
async fn with_auth_disabled_a_stale_credential_is_not_worse_than_none() {
    let (app, cookie_name) = application(false, None).await;
    let bogus_cookie = format!("{cookie_name}=bogus");
    let bogus_bearer = "Bearer bogus".to_owned();

    for path in ["/api/threads", "/v1/threads"] {
        let none = get(&app, path, &[]).await.status();
        assert_eq!(none, StatusCode::OK, "no credential works on {path}");
        assert_eq!(
            get(&app, path, &[("cookie", bogus_cookie.as_str())])
                .await
                .status(),
            none,
            "a stale cookie must match the no-credential outcome on {path}"
        );
        assert_eq!(
            get(&app, path, &[("authorization", bogus_bearer.as_str())])
                .await
                .status(),
            none,
            "a stale bearer must match the no-credential outcome on {path}"
        );
    }
}
