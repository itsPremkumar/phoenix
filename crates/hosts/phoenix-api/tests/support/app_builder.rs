pub fn build_app(
    repositories: &phoenix_storage_surrealdb::SurrealRepositories,
    config: phoenix_config::Config,
    extras: phoenix_api::Extras,
) -> axum::Router {
    let store = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let models = phoenix_models::build_router(&config, None, None).expect("build the model router");
    let tools = phoenix_tools::ToolRegistry::new(&[], true, &[]).expect("empty tool registry");
    phoenix_api::router_with_extras(store, config, models, tools, Vec::new(), extras)
}
