//! Durability: a fresh repository instance rehydrates projects.

use phoenix_projects::{Project, ProjectPluginRepository, SurrealProjectStore};
use phoenix_storage_surrealdb::Store;

#[tokio::test]
async fn projects_are_read_back_from_the_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(&directory.path().join("projects.db")).unwrap();

    let writer = SurrealProjectStore::new(store.clone());
    writer
        .save_project(&Project::new("proj-durable", "Durable Project", "owner-1"))
        .await
        .unwrap();
    drop(writer);

    let reader = SurrealProjectStore::new(store);
    let found = reader
        .get_project("owner-1", "proj-durable")
        .await
        .unwrap()
        .expect("the project is read back from the store");
    assert_eq!(found.name, "Durable Project");
    assert_eq!(found.owner_id, "owner-1");
}

#[tokio::test]
async fn deletion_is_persisted_too() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(&directory.path().join("projects-delete.db")).unwrap();

    let writer = SurrealProjectStore::new(store.clone());
    writer
        .save_project(&Project::new("proj-gone", "Gone", "owner-1"))
        .await
        .unwrap();
    assert!(writer.delete_project("owner-1", "proj-gone").await.unwrap());
    drop(writer);

    let reader = SurrealProjectStore::new(store);
    assert!(reader
        .get_project("owner-1", "proj-gone")
        .await
        .unwrap()
        .is_none());
}
