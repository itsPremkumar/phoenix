//! Backup and restore of the whole local database.

use phoenix_core::ThreadId;
use phoenix_storage::backup;
use phoenix_storage::Store;
use tempfile::tempdir;

#[tokio::test]
async fn a_backup_round_trips_the_database() {
    let dir = tempdir().unwrap();
    let database = dir.path().join("phoenix.db");
    let store = Store::new(&database).unwrap();
    let thread = ThreadId::new();
    store
        .create_thread(thread, Some("a thread worth keeping"), None)
        .await
        .unwrap();

    // The backup.
    let target = dir.path().join("backup");
    let manifest = backup::backup_database(&database, &target).await.unwrap();
    assert_eq!(manifest.version, backup::MANIFEST_VERSION);
    assert!(manifest.bytes > 0);
    assert_eq!(manifest.checksum.len(), 64);
    assert!(backup::snapshot_path(&target).exists());
    assert!(backup::manifest_path(&target).exists());
    drop(store);

    // The database is gone, and the backup is all that is left.
    std::fs::remove_file(&database).unwrap();
    assert!(!database.exists());

    // The restore puts it back.
    let restored = backup::restore_database(&target, &database).unwrap();
    assert_eq!(restored.checksum, manifest.checksum);
    assert!(database.exists());

    // And the data is there.
    let store = Store::new(&database).unwrap();
    let found = store.get_thread(thread).await.unwrap().unwrap();
    assert_eq!(found.title.as_deref(), Some("a thread worth keeping"));
}

#[tokio::test]
async fn a_backup_of_a_missing_database_is_refused() {
    let dir = tempdir().unwrap();
    let error = backup::backup_database(
        &dir.path().join("nothing.db"),
        &dir.path().join("backup"),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("does not exist"));
}

#[tokio::test]
async fn an_edited_backup_is_refused_rather_than_restored() {
    let dir = tempdir().unwrap();
    let database = dir.path().join("phoenix.db");
    let store = Store::new(&database).unwrap();
    let thread = ThreadId::new();
    store.create_thread(thread, Some("a thread"), None).await.unwrap();
    let target = dir.path().join("backup");
    let manifest = backup::backup_database(&database, &target).await.unwrap();
    drop(store);

    // The snapshot is edited after the fact.
    let snapshot = backup::snapshot_path(&target);
    let mut bytes = std::fs::read(&snapshot).unwrap();
    bytes.extend_from_slice(b"tampered");
    std::fs::write(&snapshot, &bytes).unwrap();

    let error = backup::restore_database(&target, &database).unwrap_err();
    assert!(error.to_string().contains("checksum"));
}

#[tokio::test]
async fn a_backup_without_a_manifest_is_refused() {
    let dir = tempdir().unwrap();
    let database = dir.path().join("phoenix.db");
    Store::new(&database).unwrap();
    let target = dir.path().join("backup");
    // The snapshot is there but the manifest is not.
    std::fs::write(backup::snapshot_path(&target), b"not a database").unwrap();
    let error = backup::restore_database(&target, &database).unwrap_err();
    assert!(error.to_string().contains("manifest"));
}
