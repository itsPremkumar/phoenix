//! Room messages live in `agent_message`, and the old documents move once.
//!
//! The group graph used to keep a room's transcript in `phoenix_group_document`
//! rows with `domain = 'message'`, outside the owner-scoped message table. The
//! repository now reads and writes `agent_message`; this test proves that a
//! datastore written by the old code is migrated on open and is not migrated
//! twice.

use std::path::Path;

use phoenix_storage_surrealdb::{
    engine::value, GroupGraphRepository, GroupMessageRow, GroupRow, SurrealConfig, SurrealEngine,
    SurrealEndpoint, SurrealRepositories,
};

const OWNER: &str = "owner-group-messages";

fn configuration(path: &Path) -> SurrealConfig {
    SurrealConfig {
        endpoint: SurrealEndpoint::Local {
            path: path.to_path_buf(),
        },
        namespace: "group_messages".into(),
        database: "migration".into(),
        ..SurrealConfig::default()
    }
}

fn legacy_message() -> GroupMessageRow {
    GroupMessageRow {
        id: "legacy-message-1".into(),
        group_id: "legacy-room".into(),
        from_bot: "archivist".into(),
        to_bot: None,
        kind: "chat".into(),
        content: "before the table existed".into(),
        payload: "{}".into(),
        correlation_id: None,
        reply_to: None,
        status: "read".into(),
        pinned: false,
        read_at: Some("2026-01-02T03:04:05Z".into()),
        acked_at: None,
        created_at: "2026-01-02T03:04:05Z".into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_group_message_is_migrated_once_and_read_from_agent_message() {
    let directory = tempfile::tempdir().unwrap();
    let config = configuration(directory.path());
    let legacy = legacy_message();

    {
        let engine = SurrealEngine::open(&config).await.unwrap();
        let repositories = SurrealRepositories::from_engine(engine.clone(), OWNER);
        repositories
            .group_graph
            .insert_group(&GroupRow {
                id: "legacy-room".into(),
                name: "legacy-room".into(),
                parent_id: None,
                project_id: None,
                description: None,
                state: "active".into(),
                policy: "{}".into(),
                owner_id: Some(OWNER.into()),
                created_at: "2026-01-02T03:04:05Z".into(),
                updated_at: None,
                archived_at: None,
            })
            .await
            .unwrap();

        // Exactly what the old repository wrote: a document whose payload is
        // the serialized `GroupMessageRow`.
        engine
            .execute_with(
                "CREATE $id SET record_id = $record_id, domain = 'message', group_id = $group, key1 = $from, key2 = NONE, key3 = NONE, status = $status, order_num = NONE, created_at = $created, payload = $payload;",
                vec![
                    (
                        "id",
                        value(phoenix_storage_surrealdb::engine::record_id(
                            "phoenix_group_document",
                            "message-legacy-message-1",
                        )),
                    ),
                    ("record_id", value(legacy.id.clone())),
                    ("group", value(legacy.group_id.clone())),
                    ("from", value(legacy.from_bot.clone())),
                    ("status", value(legacy.status.clone())),
                    ("created", value(legacy.created_at.clone())),
                    ("payload", value(serde_json::to_string(&legacy).unwrap())),
                ],
            )
            .await
            .unwrap();
        engine.shutdown().await.unwrap();
    }

    // Opening the datastore again applies the schema: the message moves.
    let engine = SurrealEngine::open(&config).await.unwrap();
    let repositories = SurrealRepositories::from_engine(engine.clone(), OWNER);
    let messages = repositories
        .group_graph
        .list_group_messages("legacy-room", 10)
        .await
        .unwrap();
    assert_eq!(messages.len(), 1, "the legacy message is readable");
    assert_eq!(messages[0].id, legacy.id);
    assert_eq!(messages[0].content, legacy.content);
    assert_eq!(messages[0].from_bot, legacy.from_bot);
    assert_eq!(messages[0].group_id, legacy.group_id);

    // A new message goes to the same table, and a second open moves nothing.
    let mut echo = legacy_message();
    echo.id = "new-message-2".into();
    echo.content = "after the table existed".into();
    repositories
        .group_graph
        .insert_group_message(&echo)
        .await
        .unwrap();
    let moved = phoenix_storage_surrealdb::SurrealGroupGraphRepository::new(engine.clone())
        .migrate_legacy_messages()
        .await
        .unwrap();
    assert_eq!(moved, 0, "a migrated message is not copied twice");

    let messages = repositories
        .group_graph
        .list_group_messages("legacy-room", 10)
        .await
        .unwrap();
    assert_eq!(messages.len(), 2, "both messages are one transcript");
    assert_eq!(messages[1].content, "after the table existed");

    // Reopen once more: the new message survives, still only once.
    engine.shutdown().await.unwrap();
    let engine = SurrealEngine::open(&config).await.unwrap();
    let repositories = SurrealRepositories::from_engine(engine.clone(), OWNER);
    let messages = repositories
        .group_graph
        .list_group_messages("legacy-room", 10)
        .await
        .unwrap();
    assert_eq!(messages.len(), 2);
    engine.shutdown().await.unwrap();
}
