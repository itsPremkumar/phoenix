//! Durability: a fresh repository instance rehydrates rooms and messages.

use phoenix_messages::{ChatMessage, GroupRoom, MessagesPluginRepository, SurrealMessagesStore};
use phoenix_storage_surrealdb::Store;

#[tokio::test]
async fn rooms_and_messages_are_read_back_from_the_store() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(&directory.path().join("messages.db")).unwrap();

    let writer = SurrealMessagesStore::new(store.clone());
    writer
        .save_room(&GroupRoom::new("durable-room", vec!["coder".into()]))
        .await
        .unwrap();
    writer
        .save_message(&ChatMessage::new("msg-1", "coder", "hello", "text").in_room("durable-room"))
        .await
        .unwrap();
    drop(writer);

    let reader = SurrealMessagesStore::new(store);
    let rooms = reader.list_rooms().await.unwrap();
    assert!(rooms.iter().any(|room| room.name == "durable-room"));
    let messages = reader.list_room_messages("durable-room", 10).await.unwrap();
    assert!(messages.iter().any(|message| message.id == "msg-1"));
}
