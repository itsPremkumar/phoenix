use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::{json, Value};
use tower::ServiceExt;

#[tokio::test]
async fn cron_api_crud_and_history_use_injected_surreal_repository() {
    let sqlite = phoenix_storage_surrealdb::SurrealRepositories::open_isolated("compat-sentinel")
        .await
        .unwrap()
        .store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_isolated("local-user")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            cron_repository: Some(repositories.cron.clone()),
            ..Default::default()
        },
    );

    let response = app.clone().oneshot(Request::post("/api/cron/jobs")
        .header("content-type", "application/json")
        .body(Body::from(json!({"name":"test-cron","expression":"* * * * *","timezone":"UTC","prompt":"run the task"}).to_string())).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let created: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    let id = created["job"]["id"].as_str().unwrap();
    assert_eq!(created["job"]["owner_id"], "local-user");
    assert!(sqlite.get_cron_job(id).await.unwrap().is_none());

    let response = app
        .clone()
        .oneshot(Request::get("/api/cron/jobs").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let listed: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(listed["count"], 1);

    let response = app
        .clone()
        .oneshot(
            Request::post(format!("/api/cron/jobs/{id}/run"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(
            Request::get(format!("/api/cron/jobs/{id}/runs"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let history: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    // `run` requests the next scheduler tick; it does not execute or write a run ledger row.
    assert_eq!(history["count"], 0);

    let response = app
        .clone()
        .oneshot(
            Request::patch(format!("/api/cron/jobs/{id}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({"enabled":false}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .oneshot(
            Request::delete(format!("/api/cron/jobs/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}
