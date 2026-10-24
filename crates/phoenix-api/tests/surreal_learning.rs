use axum::body::{Body, to_bytes};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{LearningRepository, Store};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

#[tokio::test]
async fn learning_routes_use_the_injected_surreal_repository() {
    let directory = tempdir().unwrap();
    let sqlite = Store::new(&directory.path().join("sqlite-sentinel.db")).unwrap();
    let config = Config::default();
    let models = ModelRouter::new(
        Vec::new(),
        ModelRegistry::build(&config.models, &config.providers),
        None,
        None,
    );
    let tools = ToolRegistry::new(&[], true, &[]).unwrap();
    let repositories = SurrealRepositories::open_in_memory("learning-api-test")
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            learning_repository: Some(repositories.learning.clone()),
            ..Default::default()
        },
    );

    let recorded = app.clone().oneshot(
        Request::post("/api/feedback")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"kind":"tool_exec","tool":"file_read","success":false,"error_kind":"not_found"}"#))
            .unwrap(),
    ).await.unwrap();
    assert_eq!(recorded.status(), StatusCode::CREATED);

    let response = app
        .oneshot(
            Request::get("/api/feedback?kind=tool_exec")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["count"], 1);
    assert_eq!(body["events"][0]["tool"], "file_read");
    assert!(sqlite.list_feedback(None, 10).await.unwrap().is_empty());

    let stats = repositories.learning.feedback_stats(30).await.unwrap();
    assert_eq!(stats.tool_executions, 1);
    assert_eq!(stats.tool_failures, 1);
}
