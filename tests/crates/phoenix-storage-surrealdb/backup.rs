//! Backup and restore using the configured external SurrealDB service.

use phoenix_storage_surrealdb::{
    backup::{restore_backup, write_backup},
    SurrealConfig, SurrealCoreStore, SurrealEndpoint, SurrealEngine, ThreadRecord,
};
use surrealdb::types::{Datetime, RecordId};
use phoenix_surreal_engine::config::DatabaseSettings;
use uuid::Uuid;

#[tokio::test]
async fn a_surreal_kv_backup_restores_records_into_a_new_store() {
    let directory = tempfile::tempdir().expect("temporary backup directory");
    let backup_path = directory.path().join("backup");
    let mut settings = DatabaseSettings::default();
    settings.namespace = "phoenix_test".to_string();
    settings.database = format!("backup_{}", Uuid::new_v4().simple());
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
    assert_eq!(manifest.namespace, "phoenix");
    assert_eq!(manifest.database, "phoenix");
    assert_eq!(manifest.snapshot, "phoenix.surreal.dump");
    assert_eq!(
        manifest.schema_revision,
        phoenix_storage_surrealdb::schema::SCHEMA_REVISION
    );
    assert_eq!(manifest.bytes, backup.bytes);
    assert_eq!(manifest.checksum, backup.digest);

    let mut restore_settings = DatabaseSettings::default();
    restore_settings.namespace = "phoenix_test".to_string();
    restore_settings.database = format!("restored_{}", Uuid::new_v4().simple());
    let restore_config =
        SurrealConfig::from_settings(&restore_settings).expect("restore SurrealDB config");
    let restored_engine = restore_backup(&backup_path, &restore_config)
    .await
    .expect("import snapshot into new local datastore");
    let restored = SurrealCoreStore::new(restored_engine)
        .get_thread("thread-restore-check")
        .await
        .expect("read restored record")
        .expect("restored thread exists");

    assert_eq!(restored.owner_id, "local-user");
    assert_eq!(restored.title.as_deref(), Some("restore verification"));
}
