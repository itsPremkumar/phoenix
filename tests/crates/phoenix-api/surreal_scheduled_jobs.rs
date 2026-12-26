use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn scheduled_job_api_uses_the_injected_surreal_repository() {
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
            scheduled_job_repository: Some(repositories.scheduled_jobs.clone()),
            ..Default::default()
        },
    );
    let response = app
        .clone()
        .oneshot(
            Request::post("/api/scheduled-jobs")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"name":"surreal-job","prompt":"remember the task","schedule":"every 60 seconds"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let created: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(created["data"]["name"], "surreal-job");

    let response = app
        .oneshot(
            Request::get("/api/scheduled-jobs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let listed: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(listed["data"].as_array().unwrap().len(), 1);
    assert!(sqlite.list_scheduled_jobs(100, 0).await.unwrap().is_empty());
}
