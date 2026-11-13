//! Durability: a fresh repository instance rehydrates rooms and messages.
//!
//! The plugin used to write its rooms and transcripts to key/value blobs. Those
//! blobs are the fixture: a fresh store reads them through the tables, so this
//! test covers both the migration and the restart path.

use phoenix_messages::{
    ChatMessage, GroupRoom, MessagesPluginRepository, RoomActivity, SurrealMessagesStore,
};
use phoenix_storage_surrealdb::Store;

#[tokio::test]
async fn rooms_and_messages_are_read_back_from_the_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(&directory.path().join("messages.db")).unwrap();

    // 1. A store written by the previous version: one room and one message in
    //    the key/value area, with the features a message can carry.
    let legacy_room = GroupRoom::new("legacy-room", vec!["coder".into(), "reviewer".into()]);
    let mut legacy_message =
        ChatMessage::new("legacy-1", "coder", "hello before the tables", "text")
            .in_room("legacy-room")
            .with_reply_to("legacy-0");
    legacy_message.pinned = true;
    legacy_message.toggle_reaction("reviewer", "+1");
    store
        .kv_set(
            "plugin.messages.rooms.v1",
            &serde_json::to_string(&vec![legacy_room]).unwrap(),
        )
        .await
        .unwrap();
    store
        .kv_set(
            "plugin.messages.messages.v1",
            &serde_json::to_string(&vec![legacy_message]).unwrap(),
        )
        .await
        .unwrap();

    // 2. The plugin reads through the tables; the first read migrates.
    let writer = SurrealMessagesStore::new(store.clone());
    let rooms = writer.list_rooms().await.unwrap();
    assert!(rooms.iter().any(|room| room.name == "legacy-room"));
    assert_eq!(rooms.iter().filter(|room| room.name == "legacy-room").count(), 1);
    let migrated = writer.list_room_messages("legacy-room", 10).await.unwrap();
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].id, "legacy-1");
    assert!(migrated[0].pinned);
    assert_eq!(
        migrated[0].reactions.get("+1"),
        Some(&vec!["reviewer".to_owned()])
    );

    // 3. New writes go to the same tables.
    writer
        .save_room(&GroupRoom::new(
            "durable-room",
            vec!["coder".into(), "reviewer".into()],
        ))
        .await
        .unwrap();
    let mut message = ChatMessage::new("msg-1", "coder", "hello", "text")
        .in_room("durable-room")
        .with_reply_to("msg-0");
    message.pinned = true;
    message.toggle_reaction("reviewer", "ack");
    writer.save_message(&message).await.unwrap();
    writer
        .save_dm_message(
            &ChatMessage::new("dm-1", "coder", "direct hello", "text").to_recipient("reviewer"),
        )
        .await
        .unwrap();
    writer
        .log_activity(&RoomActivity::new(
            "durable-room",
            "message.posted",
            "coder",
            "posted a message",
        ))
        .await
        .unwrap();
    drop(writer);

    // 4. A fresh repository instance sees exactly the same conversation.
    let reader = SurrealMessagesStore::new(store);
    let rooms = reader.list_rooms().await.unwrap();
    assert!(rooms.iter().any(|room| room.name == "durable-room"));
    let messages = reader.list_room_messages("durable-room", 10).await.unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, "msg-1");
    assert_eq!(messages[0].reply_to.as_deref(), Some("msg-0"));
    assert!(messages[0].pinned);
    assert_eq!(
        messages[0].reactions.get("ack"),
        Some(&vec!["reviewer".to_owned()])
    );
    let legacy = reader.list_room_messages("legacy-room", 10).await.unwrap();
    assert_eq!(legacy.len(), 1, "the migration did not copy twice");

    let threads = reader.list_dm_threads("reviewer").await.unwrap();
    let thread = threads
        .iter()
        .find(|thread| thread.peer == "coder")
        .expect("the direct thread is read back");
    assert_eq!(thread.messages.len(), 1);
    assert_eq!(thread.messages[0].id, "dm-1");
    assert_eq!(thread.messages[0].content, "direct hello");

    let activity = reader.list_activity("durable-room", 10).await.unwrap();
    assert_eq!(activity.len(), 1);
    assert_eq!(activity[0].summary, "posted a message");
    assert_eq!(activity[0].actor, "coder");
}
