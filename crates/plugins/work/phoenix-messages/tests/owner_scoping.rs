//! Messages namespace tenant isolation against the isolated SurrealDB store.

use phoenix_messages::{ChatMessage, GroupRoom, MessagesPluginRepository, SurrealMessagesStore};

#[tokio::test]
async fn a_tenant_cannot_read_or_write_another_owners_room() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let base = SurrealMessagesStore::new(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
    );
    let alice = base.scoped_to("usr_alice");
    let bob = base.scoped_to("usr_bob");

    let room = format!("owner-room-{}", uuid::Uuid::now_v7().simple());
    alice
        .create_room(&GroupRoom::new(&room, Vec::new()))
        .await
        .expect("alice creates the room");
    let message = ChatMessage::new("msg-1", "alice", "alice-only", "note").in_room(&room);
    alice
        .save_message(&message)
        .await
        .expect("alice posts a message");

    assert!(
        bob.get_room(&room).await.expect("lookup").is_none(),
        "bob must not resolve alice's room by name"
    );
    assert!(
        bob.list_room_messages(&room, 10)
            .await
            .expect("list")
            .is_empty(),
        "bob must not read alice's room messages"
    );
    assert_eq!(
        alice
            .list_room_messages(&room, 10)
            .await
            .expect("list")
            .len(),
        1,
        "alice still reads her own message"
    );
}
