//! Mention dispatch only spends work on real room members, and a paused room
//! takes no work while saying so honestly.
//!
//! DB-backed: runs against the isolated external SurrealDB test store.

use std::sync::{Arc, Mutex};

use phoenix_messages::{
    GroupRoom, MentionHandler, MessagesPluginRepository, MessagesService, PostMessageParams,
    RoomStatus, SurrealMessagesStore,
};

fn counting_handler() -> (MentionHandler, Arc<Mutex<Vec<String>>>) {
    let dispatched = Arc::new(Mutex::new(Vec::new()));
    let sink = dispatched.clone();
    let handler: MentionHandler = Arc::new(move |dispatch| {
        sink.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(dispatch.bot);
    });
    (handler, dispatched)
}

fn params(content: &str) -> PostMessageParams {
    PostMessageParams {
        sender: "operator".into(),
        content: content.into(),
        intent: None,
        reply_to: None,
    }
}

async fn store() -> Arc<dyn MessagesPluginRepository> {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    Arc::new(SurrealMessagesStore::new(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
    ))
}

#[tokio::test]
async fn a_mention_of_a_non_member_dispatches_nothing() {
    let store = store().await;
    let (handler, dispatched) = counting_handler();
    let service = MessagesService::new(store.clone()).with_mention_handler(handler);
    let room = format!("member-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, vec!["alice".into()]))
        .await
        .expect("create the room");

    service
        .post_message(&room, params("@ghost please answer"))
        .await
        .expect("post the message");

    assert!(
        dispatched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "a handle that names no member must not start a run"
    );
}

#[tokio::test]
async fn a_paused_room_takes_no_work_and_posts_an_honest_notice() {
    let store = store().await;
    let (handler, dispatched) = counting_handler();
    let service = MessagesService::new(store.clone()).with_mention_handler(handler);
    let room = format!("paused-room-{}", uuid::Uuid::now_v7().simple());
    let mut room_view = GroupRoom::new(&room, vec!["alice".into()]);
    room_view.status = RoomStatus::Paused;
    store.create_room(&room_view).await.expect("create the room");

    service
        .post_message(&room, params("@alice please answer"))
        .await
        .expect("post the message");

    assert!(
        dispatched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "a paused room must not start bot work"
    );
    let rows = store
        .list_room_messages(&room, 50)
        .await
        .expect("list the room rows");
    let notice = rows
        .iter()
        .find(|row| row.kind == "system_notice")
        .unwrap_or_else(|| panic!("the pause must be said out loud: {rows:?}"));
    assert!(
        notice.content.to_lowercase().contains("paused"),
        "the notice must state the pause honestly: {}",
        notice.content
    );
    assert!(
        rows.iter().all(|row| row.kind != "bot_reply"),
        "a pause must never fabricate a bot reply: {rows:?}"
    );
}
