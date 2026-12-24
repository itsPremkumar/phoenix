//! Mention dispatch only spends work on real room members, a retried mention
//! runs once, and a paused room takes no work while saying so honestly.
//!
//! DB-backed: runs against the isolated external SurrealDB test store.

use std::sync::{Arc, Mutex};

use phoenix_messages::{
    ChatMessage, GroupRoom, MentionHandler, MessagesPluginRepository, MessagesService,
    PostMessageParams, RoomStatus, SurrealMessagesStore,
};
use phoenix_storage_surrealdb::GroupGraphRepository;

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

fn seen_bots(dispatched: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    dispatched
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

fn params(content: &str) -> PostMessageParams {
    PostMessageParams {
        sender: "operator".into(),
        content: content.into(),
        intent: None,
        reply_to: None,
        idempotency_key: None,
    }
}

fn retried(content: &str, key: &str) -> PostMessageParams {
    PostMessageParams {
        idempotency_key: Some(key.into()),
        ..params(content)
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
        seen_bots(&dispatched).is_empty(),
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
    store
        .create_room(&room_view)
        .await
        .expect("create the room");

    service
        .post_message(&room, params("@alice please answer"))
        .await
        .expect("post the message");

    assert!(
        seen_bots(&dispatched).is_empty(),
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

#[tokio::test]
async fn a_retried_mention_runs_once_and_replies_once() {
    let store = store().await;
    let (handler, dispatched) = counting_handler();
    let service = MessagesService::new(store.clone()).with_mention_handler(handler);
    let room = format!("retry-room-{}", uuid::Uuid::now_v7().simple());
    store
        .create_room(&GroupRoom::new(&room, vec!["alice".into()]))
        .await
        .expect("create the room");

    let first = service
        .post_message(&room, retried("@alice answer", "retry-1"))
        .await
        .expect("post the message");
    assert_eq!(seen_bots(&dispatched), vec!["alice"]);

    // The first run admits its reply.
    let reply = ChatMessage::new("pending", "alice", "the answer", "bot_reply").in_room(&room);
    let admitted = store
        .admit_room_bot_reply(&room, &first.id, "alice", reply)
        .await
        .expect("admit the reply");
    assert!(admitted.is_some(), "the first reply must be admitted");

    // A retry or a reconnected stream delivers the same mention again.
    let replayed = service
        .post_message(&room, retried("@alice answer", "retry-1"))
        .await
        .expect("post the retried message");
    assert_eq!(
        replayed.id, first.id,
        "a retry must address the same source message"
    );
    assert_eq!(
        seen_bots(&dispatched),
        vec!["alice"],
        "a retried mention must not start a second run"
    );
    let rows = store
        .list_room_messages(&room, 50)
        .await
        .expect("list the room rows");
    assert_eq!(
        rows.iter().filter(|row| row.kind == "bot_reply").count(),
        1,
        "exactly one reply may exist per mention: {rows:?}"
    );
}

#[tokio::test]
async fn a_role_mention_dispatches_its_holders_and_previews() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let handle = repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE);
    let store: Arc<dyn MessagesPluginRepository> =
        Arc::new(SurrealMessagesStore::new(handle.clone()));
    let (handler, dispatched) = counting_handler();
    let service = MessagesService::new(store.clone()).with_mention_handler(handler);
    let room = format!("role-room-{}", uuid::Uuid::now_v7().simple());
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
        .add_group_member(&group.id, "bob", Some("reviewer"))
        .await
        .expect("add bob as a reviewer");

    let preview = service
        .preview_mentions(&room, "operator", "@role:reviewer @everyone @ghost")
        .await
        .expect("preview the mentions");
    assert!(preview.share_all);
    assert_eq!(preview.roles["reviewer"], vec!["bob"]);
    assert_eq!(preview.unresolved, vec!["ghost"]);
    assert!(preview.targets.contains(&"bob".to_string()));

    service
        .post_message(&room, params("@role:reviewer please review"))
        .await
        .expect("post the message");
    assert_eq!(
        seen_bots(&dispatched),
        vec!["bob"],
        "a role mention must reach exactly its holders"
    );
}
