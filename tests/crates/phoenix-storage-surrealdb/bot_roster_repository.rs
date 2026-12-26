//! DB-backed tests for the bot roster and section repository.
//!
//! Runs against an isolated namespace/database on the external SurrealDB
//! service (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an
//! embedded datastore.

use phoenix_storage_contracts::{BotRosterRepository, BotRosterRow, BotSectionRow};
use phoenix_storage_misc_repos::repositories::bot_roster_repository::SurrealBotRosterRepository;
use phoenix_storage_surrealdb::SurrealCoreStore;
use phoenix_surreal_engine::config::DatabaseSettings;
use phoenix_surreal_engine::SurrealConfig;
use std::path::Path;

async fn isolated_repository() -> (
    SurrealBotRosterRepository,
    phoenix_surreal_engine::SurrealEngine,
    String,
) {
    let mut settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.into(),
        database: format!("bot_roster_{}", uuid::Uuid::new_v4().simple()),
        ..DatabaseSettings::default()
    };
    if settings.endpoint.is_none() && settings.path.is_none() {
        settings.endpoint = std::env::var("PHOENIX_SURREAL_ENDPOINT").ok();
        if settings.endpoint.is_none() {
            let endpoints =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../config/endpoints.json");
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
    let config = SurrealConfig::from_settings(&settings).expect("configured external SurrealDB");
    assert!(
        matches!(
            config.endpoint,
            phoenix_surreal_engine::config::SurrealEndpoint::Remote { .. }
        ),
        "bot roster storage tests require the configured external SurrealDB service"
    );
    let database = settings.database.clone();
    let engine = phoenix_surreal_engine::SurrealEngine::open(&config)
        .await
        .expect("open isolated external database");
    let repository =
        SurrealBotRosterRepository::new(SurrealCoreStore::new(engine.clone()), "owner-a");
    (repository, engine, database)
}

fn section(name: &str, sort_order: i64) -> BotSectionRow {
    BotSectionRow {
        id: format!("section-{name}"),
        name: name.into(),
        sort_order,
        created_at: "2026-10-23T00:00:00Z".into(),
        updated_at: "2026-10-24T00:00:00Z".into(),
    }
}

fn roster(bot_name: &str) -> BotRosterRow {
    BotRosterRow {
        bot_name: bot_name.into(),
        section_id: Some("section-Ops".into()),
        hidden: true,
        pinned: true,
        sort_order: 7,
        is_default: false,
        title: Some("Operations".into()),
        description: Some("Runs the operations desk".into()),
        updated_at: "2026-10-24T00:00:00Z".into(),
    }
}

#[tokio::test]
async fn roster_and_sections_round_trip_with_owner_isolation() {
    let (repository, engine, database) = isolated_repository().await;

    // 1. `upsert_roster` then `get_roster` round-trips every field.
    let row = roster("a");
    repository.upsert_roster(&row).await.expect("upsert roster");
    assert_eq!(
        repository.get_roster("a").await.expect("get roster"),
        Some(row.clone())
    );

    // 2. `list_roster` returns only this owner's rows.
    let other = repository.scoped_to("owner-b");
    other
        .upsert_roster(&roster("other-bot"))
        .await
        .expect("upsert other owner roster");
    let listed = repository.list_roster().await.expect("list roster");
    assert_eq!(listed, vec![row.clone()]);
    assert!(listed.iter().all(|entry| entry.bot_name != "other-bot"));

    // 3. `upsert_section` twice with the same name updates instead of
    //    duplicating.
    repository
        .upsert_section(&section("Ops", 1))
        .await
        .expect("first section upsert");
    repository
        .upsert_section(&section("Ops", 9))
        .await
        .expect("second section upsert");
    let sections = repository.list_sections().await.expect("list sections");
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0].sort_order, 9);

    // 4. `delete_section` returns true, then false, and leaves roster rows
    //    alone.
    assert!(repository
        .delete_section("section-Ops")
        .await
        .expect("first section delete"));
    assert!(!repository
        .delete_section("section-Ops")
        .await
        .expect("second section delete"));
    assert!(repository
        .get_roster("a")
        .await
        .expect("roster survives section delete")
        .is_some());

    // 5. `set_default` leaves exactly one default row, whichever bot it names.
    let mut first_default = roster("a");
    first_default.is_default = true;
    repository
        .upsert_roster(&first_default)
        .await
        .expect("default roster a");
    let mut second_default = roster("b");
    second_default.is_default = true;
    repository
        .upsert_roster(&second_default)
        .await
        .expect("default roster b");
    repository.set_default("a").await.expect("default a");
    let defaults: Vec<String> = repository
        .list_roster()
        .await
        .expect("list after default a")
        .into_iter()
        .filter(|entry| entry.is_default)
        .map(|entry| entry.bot_name)
        .collect();
    assert_eq!(defaults, vec!["a".to_string()]);
    repository.set_default("b").await.expect("default b");
    let defaults: Vec<String> = repository
        .list_roster()
        .await
        .expect("list after default b")
        .into_iter()
        .filter(|entry| entry.is_default)
        .map(|entry| entry.bot_name)
        .collect();
    assert_eq!(defaults, vec!["b".to_string()]);

    // 6. `upsert_roster` twice for the same bot leaves one row.
    let mut updated = roster("a");
    updated.title = Some("Updated".into());
    updated.sort_order = 11;
    repository
        .upsert_roster(&updated)
        .await
        .expect("second roster upsert");
    let rows: Vec<BotRosterRow> = repository
        .list_roster()
        .await
        .expect("list after second upsert")
        .into_iter()
        .filter(|entry| entry.bot_name == "a")
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0], updated);

    engine
        .remove_database(&database)
        .await
        .expect("remove isolated test database");
}
