//! Migration-upgrade acceptance.
//!
//! A database that Phoenix has already written to must survive an upgrade. This is
//! the test the issues list names as missing: every migration is applied to a
//! database that an older Phoenix would have left behind, and the data in it must
//! still be there afterwards.
//!
//! The test walks the *whole* migration history rather than picking one version. A
//! migration that is only ever tested against the version before it can still break
//! a database that skipped a release.

use phoenix_core::ThreadId;
use phoenix_identity::UserId;
use phoenix_storage::{OwnedResource, Store};
use tempfile::tempdir;

/// The schema version at which identity was introduced.
const IDENTITY_VERSION: i64 = 13;
/// The schema version at which the typed memory store was introduced.
const TYPED_MEMORY_VERSION: i64 = 28;

#[tokio::test]
async fn a_database_created_before_identity_upgrades_and_keeps_its_threads() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy.db");

    // A database as an older Phoenix would have left it: identity does not exist yet.
    let legacy = Store::new_at_version(&path, IDENTITY_VERSION).unwrap();
    let thread = ThreadId::new();
    legacy
        .create_thread(thread, Some("an old thread"), None)
        .await
        .unwrap();
    legacy
        .insert_message(&phoenix_storage::MessageRow {
            id: phoenix_core::MessageId::new().to_string(),
            thread_id: thread.to_string(),
            run_id: None,
            role: "user".into(),
            parts: "an old message".into(),
            name: None,
            tool_call_id: None,
            tool_calls: None,
            created_at: chrono::Utc::now().to_rfc3339(),
        })
        .await
        .unwrap();
    drop(legacy);

    // The upgrade.
    let upgraded = Store::new(&path).unwrap();
    assert!(
        upgraded.schema_version().await.unwrap() > IDENTITY_VERSION,
        "the upgrade did not apply the later migrations"
    );

    // The thread and its message survived.
    let found = upgraded.get_thread(thread).await.unwrap().unwrap();
    assert_eq!(found.title.as_deref(), Some("an old thread"));
    let messages = upgraded.list_messages(thread, 10).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].parts, "an old message");

    // The pre-identity rows are marked for the first owner to claim, not lost.
    let owner = upgraded
        .resource_owner(OwnedResource::Threads, &thread.to_string())
        .await
        .unwrap();
    assert_eq!(
        owner.as_deref(),
        Some(phoenix_storage::LEGACY_OWNER),
        "a pre-identity row should be claimable, not orphaned"
    );
}

#[tokio::test]
async fn the_typed_memory_columns_appear_on_an_upgraded_database() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy-memory.db");

    // A database from before the typed memory store existed.
    let legacy = Store::new_at_version(&path, TYPED_MEMORY_VERSION - 1).unwrap();
    let now = chrono::Utc::now().to_rfc3339();
    // The write uses the *old* schema, because that is what the old build would have
    // written. The current build's insert would name a column the old table lacks.
    legacy
        .execute_statement(&format!(
            "INSERT INTO memory_items
                 (id, kind, scope, workspace, agent_id, content, summary, source_kind,
                  source_ref, confidence, salience, tags, created_at, updated_at, expires_at,
                  content_hash, superseded_by, metadata)
             VALUES ('mem_legacy', 'semantic', 'workspace', 'main', NULL,
                     'a memory from before the typed store', NULL, 'agent', NULL,
                     0.5, 0.5, '', '{now}', '{now}', NULL, NULL, NULL, NULL)"
        ))
        .await
        .unwrap();
    drop(legacy);

    // The upgrade adds the typed columns and the affect and reinforcement columns.
    let upgraded = Store::new(&path).unwrap();
    let row = upgraded.get_memory("mem_legacy").await.unwrap().unwrap();
    assert_eq!(row.content, "a memory from before the typed store");
    // The columns the upgrade added carry their neutral defaults.
    assert_eq!(row.state.as_deref(), Some("active"));
    assert_eq!(row.affect_valence, 0.0);
    assert_eq!(row.affect_arousal, 0.0);
    assert_eq!(row.access_count, 0);
    assert_eq!(row.importance, 0.5);
}

#[tokio::test]
async fn a_run_created_before_the_owner_scope_upgrades_with_an_owner() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("legacy-runs.db");

    // A database from before the runs carried an owner.
    let legacy = Store::new_at_version(&path, 29).unwrap();
    let thread = ThreadId::new();
    legacy
        .create_thread(thread, Some("an old thread"), None)
        .await
        .unwrap();
    let owner = UserId::new();
    legacy
        .set_resource_owner(
            OwnedResource::Threads,
            &thread.to_string(),
            &owner.to_string(),
        )
        .await
        .unwrap();
    // The run is written with the old schema: no owner column yet.
    let run = phoenix_core::RunId::new();
    legacy
        .execute_statement(&format!(
            "INSERT INTO runs (id, thread_id, parent_run_id, state, input, created_at)
             VALUES ('{run}', '{thread}', NULL, 'created', 'do the thing', datetime('now'))"
        ))
        .await
        .unwrap();
    drop(legacy);

    // The upgrade gives the run the owner of its thread.
    let upgraded = Store::new(&path).unwrap();
    let run_owner = upgraded
        .resource_owner(OwnedResource::Runs, &run.to_string())
        .await
        .unwrap();
    assert_eq!(run_owner.as_deref(), Some(owner.to_string().as_str()));
}

#[tokio::test]
async fn an_upgraded_database_is_readable_by_the_current_build() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("full.db");

    // Upgrade from the very beginning.
    let legacy = Store::new_at_version(&path, 1).unwrap();
    drop(legacy);
    let upgraded = Store::new(&path).unwrap();
    let version = upgraded.schema_version().await.unwrap();
    assert!(version >= 31, "the schema is only at version {version}");
    // And the build still works against it.
    let thread = ThreadId::new();
    upgraded
        .create_thread(thread, Some("a fresh thread"), None)
        .await
        .unwrap();
    assert!(upgraded.get_thread(thread).await.unwrap().is_some());
}
