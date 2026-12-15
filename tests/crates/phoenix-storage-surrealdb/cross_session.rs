use phoenix_storage_surrealdb::{
    CrossSessionRepository, MessageStatus, PeerResolution, SessionMessageRow, SessionPeerRow,
};
use phoenix_storage_surrealdb::{SurrealCoreStore, SurrealCrossSessionRepository, SurrealEngine};

#[tokio::test]
async fn cross_session_registry_and_inbox_round_trip_in_surreal() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealCrossSessionRepository::new(SurrealCoreStore::new(engine));
    let peer = SessionPeerRow {
        id: "peer-backend".into(),
        session_id: "thread-backend".into(),
        name: "backend".into(),
        working_directory: Some("/workspace".into()),
        machine_id: "machine-a".into(),
        mode: "default".into(),
        status: "idle".into(),
        inbox_bound: true,
        last_seen_at: String::new(),
        created_at: String::new(),
    };
    repository.register_session_peer(&peer).await.unwrap();
    assert!(matches!(
        repository.resolve_session_peer("back").await.unwrap(),
        PeerResolution::Found(_)
    ));
    let original_created_at = repository.list_session_peers(false).await.unwrap()[0]
        .created_at
        .clone();
    let mut refreshed = peer.clone();
    refreshed.status = "busy".into();
    repository.register_session_peer(&refreshed).await.unwrap();
    let refreshed = repository
        .list_session_peers(false)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(refreshed.status, "busy");
    assert_eq!(refreshed.created_at, original_created_at);

    let message = SessionMessageRow {
        id: "message-1".into(),
        from_session_id: "thread-front".into(),
        to_session_id: peer.session_id.clone(),
        from_name: "frontend".into(),
        to_name: peer.name.clone(),
        body: "review this change".into(),
        status: "delivered".into(),
        reason: None,
        sender_machine: "machine-a".into(),
        created_at: String::new(),
        expires_at: None,
        read_at: None,
    };
    repository.insert_session_message(&message).await.unwrap();
    assert_eq!(
        repository
            .list_unread_session_messages(&peer.session_id)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(repository
        .mark_session_message_read(&message.id)
        .await
        .unwrap());
    let inbox = repository
        .list_session_messages(&peer.session_id, 20)
        .await
        .unwrap();
    assert_eq!(inbox[0].status, MessageStatus::Read.as_str());
    assert_eq!(
        repository
            .count_held_session_messages(&peer.session_id)
            .await
            .unwrap(),
        0
    );
    assert!(repository.unregister_session_peer("backend").await.unwrap());
}
