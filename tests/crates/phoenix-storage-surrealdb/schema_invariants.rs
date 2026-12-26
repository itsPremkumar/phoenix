//! Migration 0110 invariants against the configured external SurrealDB service.
//!
//! These tests need a real SurrealDB service: the embedded engine is
//! deliberately unavailable in this build. Point `PHOENIX_SURREAL_ENDPOINT` at
//! an isolated store, for example through
//! `powershell/tests/Run-IsolatedDbTests.ps1`. Missing configuration is a hard
//! failure, never a skip.

use chrono::Utc;
use phoenix_storage_surrealdb::{
    value, EvolutionRepository, NotificationRepository, NotificationRow, RetentionPolicy,
    SurrealConfig, SurrealCoreStore, SurrealEngine, SurrealEvolutionRepository,
    SurrealNotificationRepository,
};
use phoenix_surreal_engine::config::DatabaseSettings;
use uuid::Uuid;

fn test_config() -> SurrealConfig {
    let settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.to_string(),
        database: format!("schema_invariants_{}", Uuid::new_v4().simple()),
        ..DatabaseSettings::default()
    };
    SurrealConfig::from_settings(&settings).expect("test SurrealDB config")
}

async fn engine() -> SurrealEngine {
    SurrealEngine::open(&test_config())
        .await
        .expect("open the external test store and apply migrations")
}

/// The owner and state invariants 0110 adds reject invalid rows, and the
/// retention prune keeps comparing string timestamps as datetimes.
#[tokio::test]
async fn owner_state_and_prune_invariants_are_enforced() {
    let engine = engine().await;

    for (label, statement) in [
        (
            "a run without an owner",
            "CREATE run CONTENT { record_id: 'inv-1', state: 'running', started_at: time::now(), created_at: time::now() };",
        ),
        (
            "a run with an empty owner",
            "CREATE run CONTENT { record_id: 'inv-2', owner_id: '', state: 'running', started_at: time::now(), created_at: time::now() };",
        ),
        (
            "a run with an unknown state",
            "CREATE run CONTENT { record_id: 'inv-3', owner_id: 'local-user', state: 'nonsense', started_at: time::now(), created_at: time::now() };",
        ),
        (
            "a task with an unknown state",
            "CREATE task CONTENT { record_id: 'inv-4', owner_id: 'local-user', title: 't', state: 'nonsense', created_at: time::now(), updated_at: time::now() };",
        ),
        (
            "a goal with an unknown state",
            "CREATE goal CONTENT { record_id: 'inv-5', owner_id: 'local-user', title: 't', state: 'nonsense', created_at: time::now(), updated_at: time::now() };",
        ),
        (
            "an evolution experiment with an unknown stage",
            "CREATE evolution_experiment CONTENT { record_id: 'inv-6', target_kind: 'k', target_name: 'n', status: 'running', stage: 'nonsense', iteration: 0, config_json: '{}', owner_id: 'local-user', created_at: time::now(), updated_at: time::now() };",
        ),
    ] {
        let result = engine.execute_with(statement, vec![]).await;
        assert!(result.is_err(), "{label} must be rejected, got {result:?}");
    }

    engine
        .execute_with(
            "CREATE run CONTENT { record_id: 'inv-ok', owner_id: 'local-user', state: 'running', started_at: time::now(), created_at: time::now() };",
            vec![],
        )
        .await
        .expect("a valid run is accepted");

    // Retention: ops_notification.created_at is a string field, but the prune
    // predicate must still compare it as a datetime.
    let owner = format!("prune-{}", Uuid::new_v4().simple());
    let seed = format!(
        "CREATE ops_notification CONTENT {{ record_id: 'old', owner_id: '{owner}', kind: 'k', title: 't', state: 'unread', created_at: '2020-01-01T00:00:00Z' }}; \
         CREATE ops_notification CONTENT {{ record_id: 'new', owner_id: '{owner}', kind: 'k', title: 't', state: 'unread', created_at: '{}' }};",
        Utc::now().to_rfc3339()
    );
    engine
        .execute_with(&seed, vec![])
        .await
        .expect("seed notifications");

    let policy = RetentionPolicy {
        event_days: 30,
        message_days: 30,
    };
    let report = engine
        .prune_expired(&owner, policy, 100)
        .await
        .expect("prune expired rows");
    let pruned = report
        .deleted
        .iter()
        .find(|(table, _)| table == "ops_notification")
        .map(|(_, count)| *count);
    assert_eq!(pruned, Some(1), "only the expired notification is pruned");

    let remaining: Vec<serde_json::Value> = engine
        .query_with(
            "SELECT record_id FROM ops_notification WHERE owner_id = $owner;",
            vec![("owner", value(owner.clone()))],
        )
        .await
        .expect("read remaining notifications");
    assert_eq!(remaining.len(), 1, "the recent notification survives");
}

/// The evolution and notification repositories round-trip the rows 0110 types.
#[tokio::test]
async fn evolution_and_notification_repositories_round_trip() {
    let engine = engine().await;
    let owner = format!("owner-{}", Uuid::new_v4().simple());

    let evolution = SurrealEvolutionRepository::new(engine.clone()).scoped_to(&owner);
    // The service passes None; the repository must still store a real owner.
    let created = evolution
        .create_evolution_experiment("exp-1", "prompt", "main", "{}", None, None)
        .await
        .expect("create experiment");
    assert_eq!(
        created.owner_id.as_deref(),
        Some(owner.as_str()),
        "the repository resolves a real owner"
    );
    let loaded = evolution
        .get_evolution_experiment("exp-1")
        .await
        .expect("load experiment")
        .expect("experiment exists");
    assert_eq!(loaded.owner_id.as_deref(), Some(owner.as_str()));
    assert_eq!(loaded.created_at, created.created_at);
    assert_eq!(loaded.status, "running");

    evolution
        .set_evolution_experiment_stage("exp-1", "generating", 2)
        .await
        .expect("stage update");
    evolution
        .finish_evolution_experiment(
            "exp-1",
            "completed",
            "completed",
            Some(0.5),
            Some(0.7),
            None,
        )
        .await
        .expect("finish experiment");
    let finished = evolution
        .get_evolution_experiment("exp-1")
        .await
        .expect("reload experiment")
        .expect("experiment exists");
    assert_eq!(finished.status, "completed");
    assert_eq!(finished.stage, "completed");

    let notifications = SurrealNotificationRepository::new(SurrealCoreStore::new(engine), owner);
    let row = NotificationRow {
        id: "n1".to_string(),
        kind: "test".to_string(),
        title: "t".to_string(),
        body: None,
        subject: "{}".to_string(),
        state: "unread".to_string(),
        read_at: None,
        created_at: Utc::now().to_rfc3339(),
    };
    notifications
        .insert_notification(&row)
        .await
        .expect("insert notification");
    let listed = notifications
        .list_notifications(None, 10)
        .await
        .expect("list notifications");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "n1");
    assert_eq!(listed[0].created_at, row.created_at);
}
