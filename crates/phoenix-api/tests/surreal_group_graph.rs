use axum::body::{Body, to_bytes};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{GroupGraphRepository, Store};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

#[tokio::test]
async fn nested_group_routes_use_the_injected_surreal_graph_repository() {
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
    let repositories = SurrealRepositories::open_in_memory("groups-api-test")
        .await
        .unwrap();
    repositories.engine.execute("CREATE phoenix_group:grp_child SET record_id = 'grp_child', name = 'child', state = 'active', policy = '{}', created_at = '2026-01-01T00:00:00Z'; CREATE phoenix_group:grp_parent SET record_id = 'grp_parent', name = 'parent', state = 'active', policy = '{}', created_at = '2026-01-01T00:00:00Z';").await.unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            group_graph_repository: Some(repositories.group_graph.clone()),
            ..Default::default()
        },
    );

    let response = app
        .clone()
        .oneshot(
            Request::post("/api/groups/child/parents")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"parent_id":"grp_parent","kind":"visibility"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .oneshot(
            Request::get("/api/groups/child/parents")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"]["parents"][0]["parent_id"], "grp_parent");
    assert!(
        sqlite
            .list_group_parents("grp_child")
            .await
            .unwrap()
            .is_empty()
    );
    let _: &dyn GroupGraphRepository = repositories.group_graph.as_ref();
}
