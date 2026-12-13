// Composed host router for the auth-enabled route tests.
//
// Included next to `origin.rs` and `request.rs`. The workspace route test
// keeps its own variant because it also configures `security.workspace_roots`.

pub async fn application() -> axum::Router {
    let repositories =
        phoenix_storage_surrealdb::SurrealRepositories::open_isolated(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
            .await
            .unwrap();
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let mut config = phoenix_config::Config::default();
    config.auth.enabled = true;
    config.auth.allow_registration = true;
    config.auth.secure_cookies = false;
    config.server.cors_origins = vec![ORIGIN.into()];
    let models = phoenix_models::build_router(&config, None, None).unwrap();
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).unwrap();
    phoenix_api::router_with_extras(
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
    )
}
