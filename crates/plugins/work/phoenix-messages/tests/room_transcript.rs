//! A system ACK is a compact notice, not a transcript chat message.
//!
//! DB-backed: runs against the isolated external SurrealDB test store.

use std::sync::Arc;

use phoenix_messages::{
    ChatMessage, GroupRoom, MessagesPluginRepository, MessagesService, SurrealMessagesStore,
};

#[tokio::test]
async fn a_system_ack_is_a_notice_and_not_a_transcript_message() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let store: Arc<dyn MessagesPluginRepository> = Arc::new(SurrealMessagesStore::new(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
    ));
    let service = MessagesService::new(store.clone());
    let room = format!("notice-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, vec!["architect".into()]))
        .await
        .expect("create the room");
    let chat = ChatMessage::new("gmsg_chat", "operator", "hello room", "note").in_room(&room);
    let ack = ChatMessage::new(
        "gmsg_ack",
        "system",
        "@operator Acknowledged by @architect. Inspecting group context in the room and standing by.",
        "system_ack",
    )
    .in_room(&room);
    store.save_message(&chat).await.expect("save the chat row");
    store.save_message(&ack).await.expect("save the ack row");

    let messages = service
        .list_messages(&room, 50)
        .await
        .expect("list the transcript");
    assert_eq!(
        messages.len(),
        1,
        "the ACK must not enter the transcript as a chat message: {messages:?}"
    );
    assert_eq!(messages[0].id, "gmsg_chat");

    // The ACK row itself is kept: it is a notice, never deleted or lost.
    let rows = store
        .list_room_messages(&room, 50)
        .await
        .expect("list the stored rows");
    assert!(
        rows.iter().any(|row| row.id == "gmsg_ack"),
        "the ACK row must still exist as a notice: {rows:?}"
    );
    let notices = service
        .list_notices(&room, 50)
        .await
        .expect("list the notices");
    assert_eq!(
        notices.len(),
        1,
        "the ACK must remain a notice: {notices:?}"
    );
    assert_eq!(notices[0].id, "gmsg_ack");
    assert_eq!(notices[0].kind, "system_ack");
}
