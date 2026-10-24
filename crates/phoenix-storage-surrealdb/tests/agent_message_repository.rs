use phoenix_core::AgentMessageKind;
use phoenix_storage::AgentMessageRepository;
use phoenix_storage_surrealdb::runtime::SurrealRepositories;

#[tokio::test]
async fn direct_messages_are_owner_scoped_and_acknowledged_atomically() {
    let repositories = SurrealRepositories::open_in_memory("message-owner-a")
        .await
        .unwrap();
    let store = repositories.core.clone();
    let sender = repositories
        .bots
        .create_bot(
            "sender",
            None,
            "general",
            None,
            None,
            None,
            &[],
            &[],
            &[],
            None,
            1,
            None,
            "test",
        )
        .await
        .unwrap();
    let recipient = repositories
        .bots
        .create_bot(
            "recipient",
            None,
            "general",
            None,
            None,
            None,
            &[],
            &[],
            &[],
            None,
            1,
            None,
            "test",
        )
        .await
        .unwrap();

    let message = repositories
        .agent_messages
        .send_agent_message(
            None,
            None,
            &sender.id,
            Some(&recipient.id),
            None,
            "hello",
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(message.kind, AgentMessageKind::Note.as_str());
    assert_eq!(message.status, "unread");
    assert_eq!(
        repositories
            .agent_messages
            .bot_inbox(&recipient.id, true, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        repositories
            .agent_messages
            .bot_inbox(&sender.id, true, 10)
            .await
            .unwrap()
            .is_empty()
    );

    let other_owner =
        phoenix_storage_surrealdb::SurrealAgentMessageRepository::new(store, "message-owner-b");
    assert!(
        other_owner
            .bot_inbox(&recipient.id, true, 10)
            .await
            .is_err()
    );
    assert!(
        other_owner
            .ack_agent_message(&message.id, &recipient.id)
            .await
            .is_err()
    );

    let acked = repositories
        .agent_messages
        .ack_agent_message(&message.id, &recipient.id)
        .await
        .unwrap();
    assert_eq!(acked.status, "acked");
    assert!(acked.read_at.is_some());
    assert!(acked.acked_at.is_some());
    assert!(
        repositories
            .agent_messages
            .bot_inbox(&recipient.id, true, 10)
            .await
            .unwrap()
            .is_empty()
    );
}
