//! End-to-end tests for the identity and authorization surface.
//!
//! These drive the real router over HTTP, so they cover the middleware, the extractors and the
//! route handlers together.

use axum::body::{to_bytes, Body};
use axum::http::header;
use axum::http::StatusCode;
use http::Request;
use phoenix_config::Config;
use phoenix_identity::Role;
use phoenix_models::build_router;
use phoenix_storage::Store;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tempfile::tempdir;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery staple";

/// Build an application with authentication enabled and no accounts.
async fn app_with_auth() -> (axum::Router, Store, tempfile::TempDir) {
    let directory = tempdir().unwrap();
    let store = Store::new(&directory.path().join("phoenix.db")).unwrap();
    let mut config = Config::default();
    config.auth.enabled = true;
    config.auth.secure_cookies = false;
    let models = build_router(&config, None, None).unwrap();
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    (
        phoenix_api::router(store.clone(), config, models, tools),
        store,
        directory,
    )
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get(path: &str) -> Request<Body> {
    Request::get(path).body(Body::empty()).unwrap()
}

/// Sign in and return the session cookie.
async fn login(app: &axum::Router, email: &str) -> String {
    let response = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/login/local",
            json!({"email": email, "password": PASSWORD}),
        ))
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "login for {email} failed"
    );
    response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn setup_status_reports_that_setup_is_required() {
    let (app, _store, _dir) = app_with_auth().await;
    let response = app.oneshot(get("/api/v1/auth/setup-status")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["needs_setup"], json!(true));
    assert_eq!(body["auth_enabled"], json!(true));
    assert_eq!(body["registration_enabled"], json!(false));
}

#[tokio::test]
async fn initialize_login_and_me_round_trip() {
    let (app, _store, _dir) = app_with_auth().await;

    let response = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created = body_json(response).await;
    assert_eq!(created["created"], json!(true));

    // A second initialize is refused.
    let again = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "other@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    assert_eq!(again.status(), StatusCode::BAD_REQUEST);

    // An unauthenticated API call is rejected.
    let anonymous = app.clone().oneshot(get("/api/v1/auth/me")).await.unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    // Wrong credentials are rejected.
    let bad = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/login/local",
            json!({"email": "owner@example.com", "password": "wrong password entirely"}),
        ))
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::FORBIDDEN);

    // A correct login sets a session cookie.
    let cookie = login(&app, "owner@example.com").await;
    assert!(cookie.starts_with("phoenix_session="));

    // The cookie authenticates the session.
    let me = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/me")
                .header(header::COOKIE, cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
    let body = body_json(me).await;
    assert_eq!(body["email"], json!("owner@example.com"));
    assert_eq!(body["authenticated"], json!(true));
    assert!(body["roles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|role| role == "owner"));

    // Logging out revokes the session.
    let logout = app
        .clone()
        .oneshot(
            Request::post("/api/v1/auth/logout")
                .header(header::COOKIE, cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);

    let after = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/me")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn personal_access_token_authenticates_and_can_be_revoked() {
    let (app, _store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();

    let cookie = login(&app, "owner@example.com").await;

    let created = app
        .clone()
        .oneshot(
            Request::post("/api/v1/auth/pats")
                .header(header::COOKIE, cookie.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"name": "ci", "scopes": ["threads:read"]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    let body = body_json(created).await;
    let token = body["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("phx1."));

    // The token authenticates as a bearer credential.
    let me = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
    let body = body_json(me).await;
    assert_eq!(body["kind"], json!("personal_access_token"));
    assert_eq!(body["scopes"], json!(["threads:read"]));

    // It is listed for its owner.
    let listed = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/pats")
                .header(header::COOKIE, cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 1);

    // Revoking it invalidates it.
    let token_id = body["data"][0]["id"].as_str().unwrap().to_string();
    let revoked = app
        .clone()
        .oneshot(
            Request::delete(format!("/api/v1/auth/pats/{token_id}"))
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::OK);

    let after = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/me")
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn registration_is_refused_when_it_is_closed() {
    let (app, _store, _dir) = app_with_auth().await;
    let response = app
        .oneshot(post(
            "/api/v1/auth/register",
            json!({"email": "new@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn weak_passwords_are_refused() {
    let (app, _store, _dir) = app_with_auth().await;
    let response = app
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": "short"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn ownership_is_enforced_between_users() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();

    // A second account, created directly in the store.
    let stranger_id = phoenix_identity::UserId::new();
    store
        .create_user(
            stranger_id,
            "stranger@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["owner".to_string()],
        )
        .await
        .unwrap();

    // The owner creates a thread.
    let owner_cookie = login(&app, "owner@example.com").await;
    let thread = app
        .clone()
        .oneshot(
            Request::post("/api/threads")
                .header(header::COOKIE, owner_cookie.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"title": "owner thread"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(thread.status(), StatusCode::CREATED);
    let thread_body = body_json(thread).await;
    let thread_id = thread_body["id"].as_str().unwrap().to_string();

    // The thread is owned by the creator.
    let owner_id = store
        .get_user_by_email("owner@example.com")
        .await
        .unwrap()
        .unwrap()
        .id;
    let owner = store
        .resource_owner(phoenix_storage::OwnedResource::Threads, &thread_id)
        .await
        .unwrap();
    assert_eq!(owner.as_deref(), Some(owner_id.to_string().as_str()));

    // A second account cannot read the owner's thread.
    let stranger_cookie = login(&app, "stranger@example.com").await;
    let read = app
        .clone()
        .oneshot(
            Request::get(format!("/api/threads/{thread_id}"))
                .header(header::COOKIE, stranger_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::FORBIDDEN);

    // The owner can.
    let read = app
        .clone()
        .oneshot(
            Request::get(format!("/api/threads/{thread_id}"))
                .header(header::COOKIE, owner_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_run_and_its_approvals_belong_to_the_thread_owner() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();

    // A second account, created directly in the store.
    let stranger_id = phoenix_identity::UserId::new();
    store
        .create_user(
            stranger_id,
            "stranger@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["owner".to_string()],
        )
        .await
        .unwrap();

    let owner_cookie = login(&app, "owner@example.com").await;
    let owner_id = store
        .get_user_by_email("owner@example.com")
        .await
        .unwrap()
        .unwrap()
        .id;

    // The owner creates a thread and a run against it.
    let thread = app
        .clone()
        .oneshot(
            Request::post("/api/threads")
                .header(header::COOKIE, owner_cookie.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"title": "owned thread"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let thread_id = body_json(thread).await["id"].as_str().unwrap().to_string();

    let run_id = phoenix_core::RunId::new();
    let thread_uuid = thread_id.parse::<phoenix_core::ThreadId>().unwrap();
    store
        .create_run(run_id, thread_uuid, "do the thing")
        .await
        .unwrap();

    // The run inherits the thread's owner.
    let owner = store
        .resource_owner(phoenix_storage::OwnedResource::Runs, &run_id.to_string())
        .await
        .unwrap();
    assert_eq!(owner.as_deref(), Some(owner_id.to_string().as_str()));

    // A second account cannot read the run.
    let stranger_cookie = login(&app, "stranger@example.com").await;
    let read = app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run_id}"))
                .header(header::COOKIE, stranger_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::FORBIDDEN);

    // Nor can it cancel it.
    let cancel = app
        .clone()
        .oneshot(
            Request::post(format!("/api/runs/{run_id}/cancel"))
                .header(header::COOKIE, stranger_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cancel.status(), StatusCode::FORBIDDEN);

    // Nor can it see the run in the listing.
    let listed = app
        .clone()
        .oneshot(
            Request::get("/api/runs")
                .header(header::COOKIE, stranger_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    let ids: Vec<&str> = body["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|run| run["id"].as_str())
        .collect();
    assert!(!ids.contains(&run_id.to_string().as_str()), "{ids:?}");

    // The owner can read it.
    let read = app
        .clone()
        .oneshot(
            Request::get(format!("/api/runs/{run_id}"))
                .header(header::COOKIE, owner_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_usage_of_another_accounts_run_is_not_reachable() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    let stranger_id = phoenix_identity::UserId::new();
    store
        .create_user(
            stranger_id,
            "stranger@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["owner".to_string()],
        )
        .await
        .unwrap();

    let owner_cookie = login(&app, "owner@example.com").await;
    let thread = app
        .clone()
        .oneshot(
            Request::post("/api/threads")
                .header(header::COOKIE, owner_cookie.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"title": "owned thread"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let thread_id = body_json(thread).await["id"].as_str().unwrap().to_string();
    let run_id = phoenix_core::RunId::new();
    store
        .create_run(
            run_id,
            thread_id.parse::<phoenix_core::ThreadId>().unwrap(),
            "do the thing",
        )
        .await
        .unwrap();
    store
        .insert_usage(&phoenix_storage::UsageRecord {
            id: "usage_1".into(),
            ts: chrono::Utc::now().to_rfc3339(),
            provider: "mock".into(),
            model: "mock-model".into(),
            run_id: Some(run_id.to_string()),
            input_tokens: 10,
            output_tokens: 5,
            cached: None,
            reasoning: None,
            cost_micros: 1,
            latency_ms: 1,
            ok: true,
            error_kind: None,
        })
        .await
        .unwrap();

    // The stranger cannot ask for that run's usage.
    let stranger_cookie = login(&app, "stranger@example.com").await;
    let usage = app
        .clone()
        .oneshot(
            Request::get(format!("/api/usage?run_id={run_id}"))
                .header(header::COOKIE, stranger_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(usage.status(), StatusCode::FORBIDDEN);

    // And the unfiltered listing does not include it either.
    let usage = app
        .clone()
        .oneshot(
            Request::get("/api/usage")
                .header(header::COOKIE, stranger_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(usage.status(), StatusCode::OK);
    let body = body_json(usage).await;
    assert!(body["data"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn an_owner_can_grant_and_revoke_roles() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    let stranger_id = phoenix_identity::UserId::new();
    store
        .create_user(
            stranger_id,
            "stranger@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["viewer".to_string()],
        )
        .await
        .unwrap();

    let owner_cookie = login(&app, "owner@example.com").await;

    // The owner lists the accounts.
    let listed = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/users")
                .header(header::COOKIE, owner_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::OK);
    let body = body_json(listed).await;
    assert_eq!(body["data"].as_array().unwrap().len(), 2);

    // And promotes the stranger.
    let promoted = app
        .clone()
        .oneshot(
            Request::put(format!("/api/v1/auth/users/{stranger_id}/roles"))
                .header(header::COOKIE, owner_cookie.clone())
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"roles": ["operator"]}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(promoted.status(), StatusCode::OK);
    let roles = store.get_user(stranger_id).await.unwrap().unwrap().roles;
    assert_eq!(roles, vec!["operator".to_string()]);
}

#[tokio::test]
async fn a_non_owner_cannot_administer_accounts() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    // An admin may run everything except user administration.
    let admin_id = phoenix_identity::UserId::new();
    store
        .create_user(
            admin_id,
            "admin@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["admin".to_string()],
        )
        .await
        .unwrap();
    let target_id = phoenix_identity::UserId::new();
    store
        .create_user(
            target_id,
            "target@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["viewer".to_string()],
        )
        .await
        .unwrap();

    let admin_cookie = login(&app, "admin@example.com").await;

    // The admin cannot list the accounts.
    let listed = app
        .clone()
        .oneshot(
            Request::get("/api/v1/auth/users")
                .header(header::COOKIE, admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(listed.status(), StatusCode::FORBIDDEN);

    // Nor promote somebody to owner.
    let promoted = app
        .clone()
        .oneshot(
            Request::put(format!("/api/v1/auth/users/{target_id}/roles"))
                .header(header::COOKIE, admin_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"roles": ["owner"]}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(promoted.status(), StatusCode::FORBIDDEN);
    let roles = store.get_user(target_id).await.unwrap().unwrap().roles;
    assert_eq!(roles, vec!["viewer".to_string()]);
}

#[tokio::test]
async fn the_last_owner_may_not_be_demoted() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    let owner_id = store
        .get_user_by_email("owner@example.com")
        .await
        .unwrap()
        .unwrap()
        .id;
    let owner_cookie = login(&app, "owner@example.com").await;

    // The owner may not strip its own owner role through the roles endpoint.
    let demoted = app
        .clone()
        .oneshot(
            Request::put(format!("/api/v1/auth/users/{owner_id}/roles"))
                .header(header::COOKIE, owner_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"roles": ["viewer"]}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(demoted.status(), StatusCode::BAD_REQUEST);
    let roles = store.get_user(owner_id).await.unwrap().unwrap().roles;
    assert!(roles.contains(&"owner".to_string()));
}

#[tokio::test]
async fn an_unknown_role_is_refused_rather_than_ignored() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    let target_id = phoenix_identity::UserId::new();
    store
        .create_user(
            target_id,
            "target@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["viewer".to_string()],
        )
        .await
        .unwrap();
    let owner_cookie = login(&app, "owner@example.com").await;

    let response = app
        .clone()
        .oneshot(
            Request::put(format!("/api/v1/auth/users/{target_id}/roles"))
                .header(header::COOKIE, owner_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"roles": ["wizard"]}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let roles = store.get_user(target_id).await.unwrap().unwrap().roles;
    assert_eq!(roles, vec!["viewer".to_string()]);
}

#[tokio::test]
async fn ownership_guard_does_not_change_error_codes_for_unknown_resources() {
    let (app, _store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD}),
        ))
        .await
        .unwrap();
    let cookie = login(&app, "owner@example.com").await;

    // A malformed identifier is still a bad request, not a not-found.
    let malformed = app
        .clone()
        .oneshot(
            Request::get("/api/threads/not-a-thread-id")
                .header(header::COOKIE, cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(malformed.status(), StatusCode::BAD_REQUEST);

    // A well-formed identifier that does not exist is a not-found.
    let missing = app
        .clone()
        .oneshot(
            Request::get("/api/threads/thr_00000000-0000-7000-8000-000000000000")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn roles_endpoint_lists_the_compiled_policy() {
    let (app, _store, _dir) = app_with_auth().await;
    let response = app.oneshot(get("/api/v1/auth/roles")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let data = body["data"].as_array().unwrap();
    let roles = data
        .iter()
        .filter_map(|entry| entry["role"].as_str())
        .collect::<Vec<_>>();
    assert!(roles.contains(&Role::Owner.as_str()));
    assert!(roles.contains(&Role::Viewer.as_str()));
}

#[tokio::test]
async fn profile_can_be_read_and_updated() {
    let (app, _store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email": "owner@example.com", "password": PASSWORD, "display_name": "Owner"}),
        ))
        .await
        .unwrap();
    let cookie = login(&app, "owner@example.com").await;

    let profile = app
        .clone()
        .oneshot(
            Request::get("/api/user-profile")
                .header(header::COOKIE, cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(profile.status(), StatusCode::OK);
    let body = body_json(profile).await;
    assert_eq!(body["display_name"], json!("Owner"));

    let updated = app
        .clone()
        .oneshot(
            Request::put("/api/user-profile")
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"display_name": "Renamed Owner"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let body = body_json(updated).await;
    assert_eq!(body["display_name"], json!("Renamed Owner"));
}

#[tokio::test]
async fn browser_inspection_replay_and_approval_calls_are_owner_scoped() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email":"owner@example.com","password":PASSWORD}),
        ))
        .await
        .unwrap();
    let owner = store
        .get_user_by_email("owner@example.com")
        .await
        .unwrap()
        .unwrap();
    let stranger = phoenix_identity::UserId::new();
    store
        .create_user(
            stranger,
            "stranger@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["owner".into()],
        )
        .await
        .unwrap();
    let thread = phoenix_core::ThreadId::new();
    store
        .create_thread(thread, Some("private thread"), None)
        .await
        .unwrap();
    store
        .set_resource_owner(
            phoenix_storage::OwnedResource::Threads,
            &thread.to_string(),
            &owner.id.to_string(),
        )
        .await
        .unwrap();
    let run = phoenix_core::RunId::new();
    store.create_run(run, thread, "private").await.unwrap();
    store
        .transition_run_state(run, phoenix_core::RunState::Ready)
        .await
        .unwrap();
    store
        .transition_run_state(run, phoenix_core::RunState::Running)
        .await
        .unwrap();
    let approval = phoenix_core::ApprovalId::new();
    store.create_tool_approval(phoenix_storage_surrealdb::store::ToolApprovalSpec {
        id: approval,
        run_id: run,
        thread_id: thread,
        call_id: "call",
        tool: "fs_write",
        args_json: r#"{"path":"secret","content":"private"}"#,
        argument_digest: &"a".repeat(64),
        risk: "mutating",
        reason: "review required",
        expires_at: &(chrono::Utc::now()+chrono::Duration::minutes(5)).to_rfc3339(),
        checkpoint_json: r#"{"input_tokens":0,"output_tokens":0,"cost_micros":0,"steps":0,"tool_calls":0,"elapsed_ms":0}"#,
    }).await.unwrap();
    let cookie = login(&app, "stranger@example.com").await;
    for path in [
        format!("/api/threads/{thread}/messages"),
        format!("/api/threads/{thread}/runs"),
        format!("/api/runs/{run}/inspector"),
        format!("/api/runs/{run}/chat/events/stream"),
        format!("/api/approvals/{approval}"),
        format!("/api/usage?run_id={run}"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(path)
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    for path in [
        format!("/api/runs/{run}/cancel"),
        format!("/api/approvals/{approval}/decision"),
        format!("/api/approvals/{approval}/resume/async"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from("{\"allow\":true}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    let response = app
        .clone()
        .oneshot(
            Request::get("/api/approvals")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(body_json(response).await["data"]
        .as_array()
        .unwrap()
        .is_empty());
    let response = app
        .clone()
        .oneshot(
            Request::get("/api/runs")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(body_json(response).await["data"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(
        store.get_approval(approval).await.unwrap().unwrap().state,
        "pending"
    );
    assert!(!store.get_run(run).await.unwrap().unwrap().cancel_requested);
}

#[tokio::test]
async fn viewer_and_read_scoped_pat_cannot_start_browser_runs() {
    let (app, store, _dir) = app_with_auth().await;
    app.clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email":"owner@example.com","password":PASSWORD}),
        ))
        .await
        .unwrap();
    let viewer = phoenix_identity::UserId::new();
    store
        .create_user(
            viewer,
            "viewer@example.com",
            None,
            &phoenix_identity::hash_password(PASSWORD).unwrap(),
            &["viewer".into()],
        )
        .await
        .unwrap();
    let thread = phoenix_core::ThreadId::new();
    store.create_thread(thread, None, None).await.unwrap();
    store
        .set_resource_owner(
            phoenix_storage::OwnedResource::Threads,
            &thread.to_string(),
            &viewer.to_string(),
        )
        .await
        .unwrap();
    let cookie = login(&app, "viewer@example.com").await;
    let run = phoenix_core::RunId::new();
    let response = app
        .clone()
        .oneshot(
            Request::post(format!("/api/threads/{thread}/runs/stream"))
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"run_id":run,"content":"hi"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(store.get_run(run).await.unwrap().is_none());
    let owner_cookie = login(&app, "owner@example.com").await;
    let owner_thread = app
        .clone()
        .oneshot(
            Request::post("/api/threads")
                .header(header::COOKIE, &owner_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    let owner_thread = body_json(owner_thread).await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let token = app
        .clone()
        .oneshot(
            Request::post("/api/v1/auth/pats")
                .header(header::COOKIE, &owner_cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"name":"read only","scopes":["threads:read","runs:read"]}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let token = body_json(token).await["token"]
        .as_str()
        .unwrap()
        .to_string();
    let response = app
        .clone()
        .oneshot(
            Request::post(format!("/api/threads/{owner_thread}/runs/stream"))
                .header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"run_id":run,"content":"hi"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(store.get_run(run).await.unwrap().is_none());
}
