use phoenix_storage::{AssistantRepository, Store};
use tempfile::tempdir;

#[tokio::test]
async fn scoped_sqlite_assistant_repository_isolates_mappings() {
    let dir = tempdir().unwrap();
    let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
    let owner_a = AssistantRepository::scoped_to(&store, "owner-a");
    let owner_b = AssistantRepository::scoped_to(&store, "owner-b");

    let assistant = owner_a
        .create_assistant(Some("local-model"), Some("Private"), None)
        .await
        .unwrap();
    assert!(
        owner_a
            .get_assistant(&assistant.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        owner_b
            .get_assistant(&assistant.id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(owner_b.list_assistants(10).await.unwrap().is_empty());

    let thread = owner_a
        .open_compat_thread(Some(&assistant.id))
        .await
        .unwrap();
    assert!(
        owner_b
            .get_compat_thread(&thread.compat_id)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        owner_b
            .add_compat_message(&thread.thread_id, "user", "foreign write")
            .await
            .is_err()
    );
    assert!(
        owner_b
            .open_compat_run(&thread.thread_id, Some(&assistant.id), "foreign run")
            .await
            .is_err()
    );
}
