//! The room roster reports each bot's busy state and last reply.
//!
//! DB-backed: runs against the isolated external SurrealDB test store.

use phoenix_messages::{ChatMessage, GroupRoom, MessagesPluginRepository, SurrealMessagesStore};

#[tokio::test]
async fn the_roster_reports_busy_state_and_the_last_reply() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let handle = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let store = SurrealMessagesStore::new(handle.clone());
    let room = format!("roster-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, vec!["alice".into()]))
        .await
        .expect("create the room");
    let group = handle
        .get_group_by_name_for_owner(&room, phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE)
        .await
        .expect("read the group")
        .expect("the group exists");
    handle
        .set_group_presence(&group.id, "alice", "busy", Some("reviewing the patch"))
        .await
        .expect("record the heartbeat");
    store
        .save_message(&ChatMessage::new("reply-1", "alice", "the patch is clean", "bot_reply").in_room(&room))
        .await
        .expect("save the reply");

    let presence = store.list_presence(&room).await.expect("list the roster");
    let alice = presence
        .iter()
        .find(|member| member.bot_name == "alice")
        .unwrap_or_else(|| panic!("alice must be on the roster: {presence:?}"));
    let value = serde_json::to_value(alice).expect("serialize the roster member");
    assert_eq!(value["busy"], true, "a busy heartbeat must be reported: {value}");
    assert_eq!(value["current_task"], "reviewing the patch");
    assert_eq!(
        value["last_reply"]["message_id"], "reply-1",
        "the roster must report the last reply: {value}"
    );
}
