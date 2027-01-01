// Shared external-SurrealDB host router bootstrap for integration tests that
// configure an isolated database via `DatabaseSettings` + `endpoints.json`.
//
// Keeps a single entry point (`external_app_with`) so every binary including
// this file uses it without triggering `dead_code` warnings under `-D warnings`.

include!("app_builder.rs");

pub async fn external_app_with(
    db_prefix: &str,
    configure: impl FnOnce(
        &phoenix_storage_surrealdb::SurrealRepositories,
        &mut phoenix_config::Config,
        &mut phoenix_api::Extras,
    ),
) -> (
    axum::Router,
    phoenix_storage_surrealdb::SurrealRepositories,
    String,
) {
    use phoenix_storage_surrealdb::config::DatabaseSettings;

    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("{db_prefix}_{}", uuid::Uuid::new_v4().simple()),
        ..Default::default()
    };
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../config/endpoints.json");
            if let Ok(content) = std::fs::read_to_string(endpoints) {
                let value: serde_json::Value =
                    serde_json::from_str(&content).expect("endpoints config is valid JSON");
                let host = value["host"].as_str().expect("endpoint host is configured");
                let port = value["surreal"]
                    .as_u64()
                    .expect("SurrealDB port is configured");
                settings.endpoint = Some(format!("ws://{host}:{port}"));
            }
        }
    }
    settings
        .apply_env_overrides()
        .expect("resolve external database settings");
    settings
        .resolve_credentials()
        .expect("resolve database credentials");
    let database = settings.database.clone();
    let surreal = phoenix_storage_surrealdb::SurrealConfig::from_settings(&settings)
        .expect("configured external SurrealDB");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "{db_prefix} tests require the configured external SurrealDB service"
    );
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open isolated external database");
    let mut config = phoenix_config::Config::default();
    let mut extras = phoenix_api::Extras::default();
    configure(&repositories, &mut config, &mut extras);
    let app = build_app(&repositories, config, extras);
    (app, repositories, database)
}
