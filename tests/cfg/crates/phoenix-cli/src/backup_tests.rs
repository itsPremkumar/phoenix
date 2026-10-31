// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\backup.rs
// original inline module name: tests

    use super::*;
    use phoenix_storage_surrealdb::{SurrealCoreStore, ThreadRecord};
    use surrealdb::types::{Datetime, RecordId};

    fn config_for_surreal_path(path: PathBuf) -> Config {
        let mut config = Config::default();
        config.database.engine = DatabaseEngine::Surreal;
        config.database.surreal.path = Some(path.display().to_string());
        config
    }

    #[tokio::test]
    #[cfg(not(windows))]
    async fn surreal_backup_and_restore_use_the_surreal_dump_and_manifest() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("source").join("phoenix.surrealdb");
        let backup_path = directory.path().join("backup");
        let restore_path = directory.path().join("restored").join("phoenix.surrealdb");
        let source_config = config_for_surreal_path(source_path.clone());
        let restore_config = config_for_surreal_path(restore_path.clone());

        let source_surreal = surreal_config(&source_config).unwrap();
        let source_engine = SurrealEngine::open(&source_surreal).await.unwrap();
        SurrealCoreStore::new(source_engine.clone())
            .create_thread(&ThreadRecord {
                id: RecordId::new("thread", "thread-backup-check"),
                record_id: "thread-backup-check".to_string(),
                owner_id: "local-user".to_string(),
                title: Some("backup verification".to_string()),
                workspace: Some("default".to_string()),
                created_at: Datetime::now(),
                updated_at: Datetime::now(),
            })
            .await
            .unwrap();

        let backup = phoenix_storage_surrealdb::backup::write_backup(&source_engine, &backup_path)
            .await
            .unwrap();

        assert!(backup.bytes > 0);
        assert!(backup_path
            .join(phoenix_storage_surrealdb::backup::SNAPSHOT_NAME)
            .is_file());
        assert!(backup_path
            .join(phoenix_storage_surrealdb::backup::MANIFEST_NAME)
            .is_file());
        assert!(!phoenix_storage::backup::snapshot_path(&backup_path).exists());
        assert!(!phoenix_storage::backup::manifest_path(&backup_path).exists());

        drop(source_engine);
        // On Windows, the file lock isn't released synchronously. The SurrealKV
        // engine holds the directory open until all handles are dropped and the
        // async runtime has a chance to close them.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;

        restore_with_config(&restore_config, &backup_path)
            .await
            .unwrap();

        let restored_surreal = surreal_config(&restore_config).unwrap();
        let restored_engine = SurrealEngine::open(&restored_surreal).await.unwrap();
        let restored = SurrealCoreStore::new(restored_engine)
            .get_thread("thread-backup-check")
            .await
            .unwrap()
            .expect("the restored thread exists");
        assert_eq!(restored.title.as_deref(), Some("backup verification"));
    }
