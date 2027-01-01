// Shared external-SurrealDB host router bootstrap for integration tests that
// open an isolated database via `SurrealConfig::isolated_for_tests()`.
//
// Keeps a single entry point (`isolated_external_app_with`) so every binary
// including this file uses it without triggering `dead_code` warnings under
// `-D warnings`.

include!("app_builder.rs");

pub async fn isolated_external_app_with(
    suite_label: &str,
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
    let surreal = phoenix_storage_surrealdb::SurrealConfig::isolated_for_tests()
        .expect("the isolated external SurrealDB test store is configured");
    assert!(
        matches!(
            surreal.endpoint,
            phoenix_storage_surrealdb::config::SurrealEndpoint::Remote { .. }
        ),
        "{suite_label} runs only against the external SurrealDB service"
    );
    let database = surreal.database.clone();
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open(
        &surreal,
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated external database");
    let mut config = phoenix_config::Config::default();
    let mut extras = phoenix_api::Extras::default();
    configure(&repositories, &mut config, &mut extras);
    let app = build_app(&repositories, config, extras);
    (app, repositories, database)
}
