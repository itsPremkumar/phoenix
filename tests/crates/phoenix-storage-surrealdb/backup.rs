//! Backup and restore using the configured external SurrealDB service.

use phoenix_storage_surrealdb::{
    backup::{
        restore_backup, restore_backup_with_attestation, verify_backup, write_backup,
        BackupManifest, RowCountAttestation, MANIFEST_NAME, SNAPSHOT_NAME,
    },
    SurrealConfig, SurrealCoreStore, SurrealEngine, ThreadRecord,
};
use phoenix_surreal_engine::config::DatabaseSettings;
use surrealdb::types::{Datetime, RecordId, SurrealValue};
use uuid::Uuid;

#[tokio::test]
async fn a_surreal_kv_backup_restores_records_into_a_new_store() {
    let directory = tempfile::tempdir().expect("temporary backup directory");
    let backup_path = directory.path().join("backup");
    let settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.to_string(),
        database: format!("backup_{}", Uuid::new_v4().simple()),
        ..DatabaseSettings::default()
    };
    let source_config = SurrealConfig::from_settings(&settings).expect("test SurrealDB config");
    let source_engine = SurrealEngine::open(&source_config)
        .await
        .expect("open persistent source store");
    let source_core = SurrealCoreStore::new(source_engine.clone());
    source_core
        .create_thread(&ThreadRecord {
            id: RecordId::new("thread", "thread-restore-check"),
            record_id: "thread-restore-check".to_string(),
            owner_id: "local-user".to_string(),
            title: Some("restore verification".to_string()),
            workspace: Some("default".to_string()),
            mode: "chat".to_string(),
            session_name: None,
            forked_from: None,
            forked_at_message_id: None,
            created_at: Datetime::now(),
            updated_at: Datetime::now(),
            history_seq: 0,
        })
        .await
        .expect("write a source record");

    let backup = write_backup(&source_engine, &backup_path)
        .await
        .expect("export SurrealDB snapshot");
    assert!(backup.bytes > 0);
    let manifest: phoenix_storage_surrealdb::backup::BackupManifest =
        serde_json::from_slice(&std::fs::read(&backup.manifest).expect("read backup manifest"))
            .expect("parse versioned backup manifest");
    assert_eq!(
        manifest.namespace,
        phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE
    );
    assert_eq!(manifest.database, settings.database);
    assert_eq!(manifest.snapshot, "phoenix.surreal.dump");
    assert_eq!(
        manifest.schema_revision,
        phoenix_storage_surrealdb::schema::SCHEMA_REVISION
    );
    assert_eq!(manifest.bytes, backup.bytes);
    assert_eq!(manifest.checksum, backup.digest);

    // Restore validation binds a backup to its namespace/database/owner. Drop
    // the isolated source database, then recreate that same identity as the
    // empty restore target on the external service.
    source_engine
        .remove_database(&settings.database)
        .await
        .expect("remove isolated source database before restore");
    let restore_settings = DatabaseSettings {
        namespace: phoenix_surreal_engine::config::TEST_SURREAL_NAMESPACE.to_string(),
        database: settings.database.clone(),
        ..DatabaseSettings::default()
    };
    let restore_config =
        SurrealConfig::from_settings(&restore_settings).expect("restore SurrealDB config");
    let restored_engine = restore_backup(&backup_path, &restore_config)
        .await
        .expect("import snapshot into the isolated external test database");
    let restored_database = restore_settings.database.clone();
    let restored_engine_for_cleanup = restored_engine.clone();
    let restored = SurrealCoreStore::new(restored_engine)
        .get_thread("thread-restore-check")
        .await
        .expect("read restored record")
        .expect("restored thread exists");

    assert_eq!(restored.owner_id, "local-user");
    assert_eq!(restored.title.as_deref(), Some("restore verification"));

    restored_engine_for_cleanup
        .remove_database(&restored_database)
        .await
        .expect("remove isolated restore database");
}

#[derive(Debug, SurrealValue)]
struct CountRow {
    total: i64,
}

async fn table_count(engine: &SurrealEngine, table: &str) -> u64 {
    let statement = format!("SELECT count() AS total FROM `{table}` GROUP ALL;");
    let rows: Vec<CountRow> = engine.query(&statement).await.expect("count table rows");
    rows.first()
        .and_then(|row| u64::try_from(row.total).ok())
        .unwrap_or(0)
}

/// The full backup/restore drill on the isolated external store: export,
/// verify the checksum manifest, restore into a freshly reserved database,
/// and attest that every restored table matches the manifest counts. A
/// snapshot edited after export must fail verification and never be restored.
#[tokio::test]
async fn a_backup_restore_drill_attests_row_counts_and_refuses_a_corrupted_snapshot() {
    let directory = tempfile::tempdir().expect("temporary backup directory");
    let backup_path = directory.path().join("drill backup");
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("open isolated source store");
    let source = SurrealCoreStore::new(engine.clone());
    for suffix in ["drill-one", "drill-two"] {
        source
            .create_thread(&ThreadRecord {
                id: RecordId::new("thread", format!("thread-{suffix}")),
                record_id: format!("thread-{suffix}"),
                owner_id: "local-user".to_string(),
                title: Some(format!("drill {suffix}")),
                workspace: Some("default".to_string()),
                mode: "chat".to_string(),
                session_name: None,
                forked_from: None,
                forked_at_message_id: None,
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
                history_seq: 0,
            })
            .await
            .expect("write a source record");
    }

    let backup = write_backup(&engine, &backup_path)
        .await
        .expect("export the isolated source");
    assert!(backup.bytes > 0);
    let verified = verify_backup(&backup_path).expect("checksum verification");
    assert_eq!(
        (verified.bytes, &verified.digest),
        (backup.bytes, &backup.digest)
    );
    assert_eq!(verified.row_counts, backup.row_counts);
    assert!(verified.row_counts.captured, "row counts must be captured");
    assert_eq!(
        verified.row_counts.tables.get("thread").copied(),
        Some(2),
        "the manifest counts the two seeded threads"
    );
    let manifest: BackupManifest =
        serde_json::from_slice(&std::fs::read(&backup.manifest).expect("read the manifest"))
            .expect("parse the versioned manifest");
    assert_eq!(manifest.checksum, backup.digest);
    assert_eq!(manifest.row_counts, backup.row_counts);

    // An edited snapshot must fail the checksum attestation and the restore
    // must refuse before reserving a target database.
    let corrupt = directory.path().join("corrupt backup");
    std::fs::create_dir(&corrupt).expect("create the corrupt backup directory");
    std::fs::copy(&backup.snapshot, corrupt.join(SNAPSHOT_NAME)).expect("copy the snapshot");
    std::fs::copy(&backup.manifest, corrupt.join(MANIFEST_NAME)).expect("copy the manifest");
    let corrupt_snapshot = corrupt.join(SNAPSHOT_NAME);
    let mut bytes = std::fs::read(&corrupt_snapshot).expect("read the snapshot");
    let last = bytes.last_mut().expect("the snapshot is not empty");
    *last ^= 0xff;
    std::fs::write(&corrupt_snapshot, &bytes).expect("write the edited snapshot");
    let verify_error = verify_backup(&corrupt).expect_err("an edited snapshot must not verify");
    assert!(
        verify_error.to_string().contains("does not match"),
        "{verify_error}"
    );
    let mut target = SurrealConfig::isolated_for_tests().expect("isolated target config");
    target.database = engine.database().to_string();
    let restore_error = restore_backup(&corrupt, &target)
        .await
        .err()
        .expect("an edited snapshot must not restore");
    assert!(
        restore_error.to_string().contains("does not match"),
        "{restore_error}"
    );
    assert_eq!(
        source
            .get_thread("thread-drill-one")
            .await
            .expect("read the source record")
            .expect("the source record still exists")
            .owner_id,
        "local-user"
    );

    // Restore validation binds a backup to its namespace/database/owner, so
    // the isolated source database is dropped first and the same identity is
    // reserved again as the empty restore target on the external service.
    let database = engine.database().to_string();
    engine
        .remove_database(&database)
        .await
        .expect("remove the isolated source database");
    let (restored, attestation) = restore_backup_with_attestation(&backup_path, &target)
        .await
        .expect("restore into the reserved isolated database");
    assert_eq!(attestation, RowCountAttestation::Verified);
    for (table, expected) in &manifest.row_counts.tables {
        assert_eq!(
            table_count(&restored, table).await,
            *expected,
            "restored table `{table}` must match the manifest"
        );
    }

    restored
        .remove_database(&database)
        .await
        .expect("remove the isolated restore database");
}
