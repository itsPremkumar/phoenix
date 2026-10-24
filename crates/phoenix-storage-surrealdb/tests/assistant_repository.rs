use phoenix_storage::AssistantRepository;
use phoenix_storage_surrealdb::SurrealRepositories;

#[tokio::test]
async fn compat_assistants_threads_messages_and_runs_use_surreal_records() {
    let repositories = SurrealRepositories::open_in_memory("owner-a")
        .await
        .expect("open in-memory SurrealDB");
    let assistant = repositories
        .assistants
        .create_assistant(Some("local-model"), Some("Scribe"), Some("Be concise"))
        .await
        .expect("create assistant");
    assert!(assistant.id.starts_with("asst_"));
    assert_eq!(
        repositories
            .assistants
            .get_assistant(&assistant.id)
            .await
            .unwrap()
            .unwrap()
            .instructions,
        "Be concise"
    );

    let thread = repositories
        .assistants
        .open_compat_thread(Some(&assistant.id))
        .await
        .expect("open mapped thread");
    assert!(
        repositories
            .assistants
            .get_compat_thread(&thread.compat_id)
            .await
            .unwrap()
            .is_some()
    );
    repositories
        .assistants
        .add_compat_message(&thread.thread_id, "user", "hello")
        .await
        .expect("write message through conversation repository");
    let messages = repositories
        .assistants
        .list_compat_messages(&thread.thread_id, 10)
        .await
        .expect("read message window");
    assert_eq!(messages.len(), 1);
    assert_eq!(
        phoenix_storage::assistants::parts_text(&messages[0].2),
        "hello"
    );

    let run = repositories
        .assistants
        .open_compat_run(&thread.thread_id, Some(&assistant.id), "do work")
        .await
        .expect("create native run and compat mapping");
    let (mapped, state) = repositories
        .assistants
        .compat_run_state(&run.compat_id)
        .await
        .expect("read run mapping")
        .expect("run is still present");
    assert_eq!(mapped.run_id, run.run_id);
    assert_eq!(state, "created");

    assert!(
        repositories
            .assistants
            .delete_assistant(&assistant.id)
            .await
            .unwrap()
    );
    assert!(
        repositories
            .assistants
            .get_assistant(&assistant.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn compat_assistant_mappings_are_owner_scoped() {
    let repositories = SurrealRepositories::open_in_memory("owner-a")
        .await
        .expect("open in-memory SurrealDB");
    let assistant = repositories
        .assistants
        .create_assistant(None, Some("Private"), None)
        .await
        .expect("create owner A assistant");
    let owner_b = repositories.scoped_to("owner-b");
    assert!(
        owner_b
            .assistants
            .get_assistant(&assistant.id)
            .await
            .unwrap()
            .is_none()
    );
}
