use axum::body::{to_bytes, Body};
use http::{Request, StatusCode};
use phoenix_config::Config;
use phoenix_models::{ModelRegistry, ModelRouter};
use phoenix_storage_surrealdb::mods::ACTION_HOLD;
use phoenix_storage_surrealdb::SurrealRepositories;
use phoenix_tools::ToolRegistry;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn mod_console_reads_the_injected_surreal_repository() {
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
    let repositories = SurrealRepositories::open_isolated("mod-api-test")
        .await
        .unwrap();
    repositories
        .mods
        .upsert_rule(phoenix_storage_surrealdb::ModRuleSpec {
            id: "surreal-rule",
            name: "review writes",
            origin: "local",
            position: 1,
            command_pattern: "fs_write",
            argument_contains: None,
            action: ACTION_HOLD,
            reason: "writes need review",
        })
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
