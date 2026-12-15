use phoenix_core::AgentMessageKind;
use phoenix_storage_surrealdb::AgentMessageRepository;
use phoenix_storage_surrealdb::runtime::SurrealRepositories;

#[tokio::test]
async fn direct_messages_are_owner_scoped_and_acknowledged_atomically() {
    let repositories = SurrealRepositories::open_isolated("message-owner-a")
        .await
        .unwrap();
    let store = repositories.core.clone();
    let sender = repositories
        .bots
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "sender",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "test",
        })
        .await
        .unwrap();
    let recipient = repositories
        .bots
        .create_bot(phoenix_storage_surrealdb::BotSpec {
            name: "recipient",
            display_name: None,
            role: "general",
            soul: None,
            model: None,
            department: None,
            capabilities: &[],
            toolsets: &[],
            skills: &[],
            budget: None,
            max_concurrency: 1,
            metadata: None,
            actor: "test",
        })
        .await
        .unwrap();

    let message = repositories
        .agent_messages
        .send_agent_message(phoenix_storage_surrealdb::AgentMessageDraft {
            swarm_id: None,
            topic: None,
            from_bot: &sender.id,
            to_bot: Some(&recipient.id),
            kind: None,
            content: "hello",
            payload: None,
            correlation_id: None,
        })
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
    assert!(repositories
        .agent_messages
        .bot_inbox(&sender.id, true, 10)
        .await
        .unwrap()
        .is_empty());

    let other_owner =
        phoenix_storage_surrealdb::SurrealAgentMessageRepository::new(store, "message-owner-b");
    assert!(other_owner
        .bot_inbox(&recipient.id, true, 10)
        .await
        .is_err());
    assert!(other_owner
        .ack_agent_message(&message.id, &recipient.id)
        .await
        .is_err());

    let acked = repositories
        .agent_messages
        .ack_agent_message(&message.id, &recipient.id)
        .await
        .unwrap();
    assert_eq!(acked.status, "acked");
    assert!(acked.read_at.is_some());
    assert!(acked.acked_at.is_some());
    assert!(repositories
        .agent_messages
        .bot_inbox(&recipient.id, true, 10)
        .await
        .unwrap()
        .is_empty());
}
