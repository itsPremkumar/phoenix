//! Backup and restore against the persistent local SurrealKV engine.

use phoenix_storage_surrealdb::{
    SurrealConfig, SurrealCoreStore, SurrealEndpoint, SurrealEngine, ThreadRecord,
    backup::{restore_backup, write_backup},
};
use surrealdb::types::{Datetime, RecordId};

#[tokio::test]
async fn a_surreal_kv_backup_restores_records_into_a_new_store() {
    let directory = tempfile::tempdir().expect("temporary backup directory");
    let source_path = directory.path().join("source").join("phoenix.surrealdb");
    let backup_path = directory.path().join("backup");
    let restore_path = directory.path().join("restored").join("phoenix.surrealdb");

    let source_config = SurrealConfig {
        endpoint: SurrealEndpoint::Local { path: source_path },
        ..SurrealConfig::default()
    };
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

    let restored_engine = restore_backup(
        &backup_path,
        &SurrealConfig {
            endpoint: SurrealEndpoint::Local { path: restore_path },
            ..source_config
        },
    )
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
