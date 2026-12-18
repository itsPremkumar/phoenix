//! Room creation is insert-only against the isolated external SurrealDB store.

use std::sync::Arc;

use phoenix_core::PhoenixError;
use phoenix_messages::{
    GroupRoom, MessagesPluginRepository, MessagesService, RoomStatus, SurrealMessagesStore,
};

#[tokio::test]
async fn a_duplicate_create_conflicts_and_leaves_the_room_untouched() {
    let repositories = phoenix_storage_surrealdb::SurrealRepositories::open_isolated(
        phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE,
    )
    .await
    .expect("open the isolated SurrealDB test store");
    let store: Arc<dyn MessagesPluginRepository> = Arc::new(SurrealMessagesStore::new(
        repositories.store_for_owner(phoenix_storage_surrealdb::LOCAL_OWNER_SCOPE),
    ));
    let service = MessagesService::new(store.clone());
    let room = format!("lifecycle-room-{}", uuid::Uuid::now_v7().simple());

    let mut archived = GroupRoom::new(&room, vec!["alice".into()]);
    archived.status = RoomStatus::Archived;
    store
        .create_room(&archived)
        .await
        .expect("seed the archived room");

    let error = service
        .create_room(&room, vec!["mallory".into()])
        .await
        .expect_err("a duplicate create must conflict");
    assert!(
        matches!(error, PhoenixError::Conflict(_)),
        "a duplicate create must be a conflict, got: {error}"
    );

    let after = store
        .get_room(&room)
        .await
        .expect("read the room back")
        .expect("the room still exists");
    assert_eq!(
        after.status,
        RoomStatus::Archived,
        "a duplicate create must not reactivate an archived room"
    );
    assert_eq!(
        after.members,
        vec!["alice".to_string()],
        "a duplicate create must not rewrite membership"
    );
}
