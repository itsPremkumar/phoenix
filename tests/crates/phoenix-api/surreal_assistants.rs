use axum::body::{to_bytes, Body};
use http::{header, Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_security::identity::{hash_password, UserId};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
}

fn post(path: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn login(app: &axum::Router, email: &str) -> String {
    let response = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/login/local",
            json!({"email":email,"password":"correct horse battery staple"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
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
async fn assistant_compat_routes_use_injected_surreal_repository() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    const ORIGIN: &str = "http://127.0.0.1:3033";
    let mut config = Config::default();
    config.auth.enabled = true;
    config.auth.secure_cookies = false;
    // Cookie-authenticated mutations require a trusted browser Origin.
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("assistants-api-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            assistant_repository: Some(repositories.assistants.clone()),
            ..Default::default()
        },
    );

    let initialized = app
        .clone()
        .oneshot(post(
            "/api/v1/auth/initialize",
            json!({"email":"owner@example.com","password":"correct horse battery staple"}),
        ))
        .await
        .unwrap();
    assert_eq!(initialized.status(), StatusCode::OK);
    let owner_cookie = login(&app, "owner@example.com").await;
    let owner_id = sqlite
        .get_user_by_email("owner@example.com")
        .await
        .unwrap()
        .unwrap()
        .id;
    let owner = repositories.scoped_to(&owner_id.to_string());

    let stranger_id = UserId::new();
    sqlite
        .create_user(
            stranger_id,
            "stranger@example.com",
            None,
            &hash_password("correct horse battery staple").unwrap(),
            &["owner".to_string()],
        )
        .await
        .unwrap();
    let stranger_cookie = login(&app, "stranger@example.com").await;

    let response = app
        .clone()
        .oneshot(
            Request::post("/v1/assistants")
                .header(header::COOKIE, owner_cookie.clone())
                .header(header::ORIGIN, ORIGIN)
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"name":"API assistant","model":"local"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let assistant = body(response).await;
    assert_eq!(status, StatusCode::CREATED, "{assistant}");
    let id = assistant["id"].as_str().unwrap();
    assert!(owner.assistants.get_assistant(id).await.unwrap().is_some());
    assert!(sqlite.get_assistant(id).await.unwrap().is_none());

    let response = app
        .clone()
        .oneshot(
            Request::post("/v1/threads")
                .header(header::COOKIE, owner_cookie)
                .header(header::ORIGIN, ORIGIN)
                .header("content-type", "application/json")
                .body(Body::from(json!({"assistant_id":id}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let thread = body(response).await;
    assert!(owner
        .assistants
        .get_compat_thread(thread["id"].as_str().unwrap())
        .await
        .unwrap()
        .is_some());

    let foreign_assistant = app
        .clone()
        .oneshot(
            Request::get(format!("/v1/assistants/{id}"))
                .header(header::COOKIE, stranger_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(foreign_assistant.status(), StatusCode::NOT_FOUND);

    let foreign_thread = app
        .oneshot(
            Request::get(format!("/v1/threads/{}", thread["id"].as_str().unwrap()))
                .header(header::COOKIE, stranger_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(foreign_thread.status(), StatusCode::NOT_FOUND);
}
