//! Durable bot reply admission against the isolated external SurrealDB store.

use phoenix_messages::{ChatMessage, GroupRoom, MessagesPluginRepository, SurrealMessagesStore};

#[tokio::test]
async fn replaying_a_bot_reply_admission_persists_exactly_one_message() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let store = SurrealMessagesStore::new(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
    );
    let room = format!("admission-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, Vec::new()))
        .await
        .expect("create the room");

    let source = format!("gmsg_{}", uuid::Uuid::now_v7().simple());
    let first =
        ChatMessage::new("first-attempt", "architect", "first reply", "bot_reply").in_room(&room);
    let replay =
        ChatMessage::new("second-attempt", "architect", "second reply", "bot_reply").in_room(&room);

    let admitted = store
        .admit_room_bot_reply(&room, &source, "architect", first)
        .await
        .expect("first admission");
    assert!(
        admitted.is_some(),
        "the first admission must persist the reply"
    );

    let replayed = store
        .admit_room_bot_reply(&room, &source, "architect", replay)
        .await
        .expect("replayed admission");
    assert!(replayed.is_none(), "a replay must not be admitted twice");

    let messages = store
        .list_room_messages(&room, 100)
        .await
        .expect("list the room messages");
    assert_eq!(
        messages.len(),
        1,
        "exactly one reply may be persisted per admission: {messages:?}"
    );
    assert_eq!(messages[0].content, "first reply");
}
