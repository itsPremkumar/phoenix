//! The room roster reports each bot's busy state and last reply.
//!
//! DB-backed: runs against the isolated external SurrealDB test store.

use phoenix_messages::{
    ChatMessage, GroupRoom, MessagesPluginRepository, SurrealMessagesStore, ROSTER_REPLY_WINDOW,
};
use phoenix_storage_surrealdb::GroupGraphRepository;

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
        .save_message(
            &ChatMessage::new("reply-1", "alice", "the patch is clean", "bot_reply").in_room(&room),
        )
        .await
        .expect("save the reply");

    let presence = store.list_presence(&room).await.expect("list the roster");
    let alice = presence
        .iter()
        .find(|member| member.bot_name == "alice")
        .unwrap_or_else(|| panic!("alice must be on the roster: {presence:?}"));
    let value = serde_json::to_value(alice).expect("serialize the roster member");
    assert_eq!(
        value["busy"], true,
        "a busy heartbeat must be reported: {value}"
    );
    assert_eq!(value["current_task"], "reviewing the patch");
    assert_eq!(
        value["last_reply"]["message_id"], "reply-1",
        "the roster must report the last reply: {value}"
    );
}

/// V-26: a reply outside the newest window must not be reported as last.
///
/// The roster reads the room's newest rows. A reply older than that window is
/// not reported at all (`last_reply = None`) instead of being presented as the
/// member's latest answer.
#[tokio::test]
async fn a_reply_beyond_the_newest_window_is_not_reported_as_last() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let handle = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let store = SurrealMessagesStore::new(handle.clone());
    let room = format!("stale-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, vec!["alice".into()]))
        .await
        .expect("create the room");
    store
        .save_message(
            &ChatMessage::new("reply-old", "alice", "an old answer", "bot_reply").in_room(&room),
        )
        .await
        .expect("save the old reply");
    for index in 0..ROSTER_REPLY_WINDOW {
        store
            .save_message(
                &ChatMessage::new(format!("note-{index}"), "operator", "chatter", "note")
                    .in_room(&room),
            )
            .await
            .expect("save a newer note");
    }

    let presence = store.list_presence(&room).await.expect("list the roster");
    let alice = presence
        .iter()
        .find(|member| member.bot_name == "alice")
        .unwrap_or_else(|| panic!("alice must be on the roster: {presence:?}"));
    assert!(
        alice.last_reply.is_none(),
        "a reply beyond the newest window must be not-reported, not stale: {alice:?}"
    );
}
