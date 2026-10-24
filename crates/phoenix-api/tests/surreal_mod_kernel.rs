use axum::body::{Body, to_bytes};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage::{ModRepository, Store, mods::ACTION_HOLD};
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

#[tokio::test]
async fn mod_console_reads_the_injected_surreal_repository() {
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
    let repositories = SurrealRepositories::open_in_memory("mod-api-test")
        .await
        .unwrap();
    repositories
        .mods
        .upsert_rule(
            "surreal-rule",
            "review writes",
            "local",
            1,
            "fs_write",
            None,
            ACTION_HOLD,
            "writes need review",
        )
        .await
        .unwrap();
    let app = phoenix_api::router_with_extras(
        sqlite.clone(),
        config,
        models,
        tools,
        Vec::new(),
        phoenix_api::Extras {
            mod_repository: Some(repositories.mods.clone()),
            ..Default::default()
        },
    );

    let response = app
        .oneshot(Request::get("/api/mods").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(body["data"]["chain"][0]["id"], "surreal-rule");
    assert!(sqlite.list_mod_rules(false).await.unwrap().is_empty());
}
