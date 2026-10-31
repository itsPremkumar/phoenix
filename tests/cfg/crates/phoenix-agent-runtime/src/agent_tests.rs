// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-runtime\src\agent.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn pending_message_queue_all_mode_flattens() {
        let mut queue = PendingMessageQueue::new(QueueMode::All);
        queue.enqueue(AgentMessageBatch::Single(AgentMessage::user("a")));
        queue.enqueue(AgentMessageBatch::Batch(vec![
            AgentMessage::user("b"),
            AgentMessage::user("c"),
        ]));
        let drained = queue.drain();
        assert_eq!(drained.len(), 3);
        assert!(!queue.has_items());
    }

    #[test]
    fn pending_message_queue_one_at_a_time_keeps_batches() {
        let mut queue = PendingMessageQueue::new(QueueMode::OneAtATime);
        queue.enqueue(AgentMessageBatch::Single(AgentMessage::user("a")));
        queue.enqueue(AgentMessageBatch::Batch(vec![
            AgentMessage::user("b"),
            AgentMessage::user("c"),
        ]));
        let drained = queue.drain();
        assert_eq!(drained.len(), 1);
        assert!(queue.has_items());
        assert_eq!(queue.drain().len(), 2);
    }

    #[test]
    fn remove_where_drops_matching_batches() {
        let mut queue = PendingMessageQueue::new(QueueMode::OneAtATime);
        queue.enqueue(AgentMessageBatch::Single(AgentMessage::user("drop-me")));
        queue.enqueue(AgentMessageBatch::Single(AgentMessage::user("keep-me")));
        let removed = queue.remove_where(&|m| matches!(m, AgentMessage::Standard(crate::types::Message::User(u)) if matches!(&u.content, crate::types::UserContent::Text(t) if t.contains("drop"))));
        assert_eq!(removed.len(), 1);
        assert!(queue.has_items());
    }

    #[tokio::test]
    async fn awaited_listeners_can_read_and_restore_state_before_the_next_listener() {
        let agent = Agent::new(AgentOptions::default());
        let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let callback_agent = agent.clone();
        let callback_entered = entered.clone();
        let first = agent
            .subscribe(move |_event, _signal| {
                let agent = callback_agent.clone();
                let entered = callback_entered.clone();
                Box::pin(async move {
                    entered.store(true, std::sync::atomic::Ordering::SeqCst);
                    let mut model = agent.state().await.model;
                    model.id = "restored-primary".to_string();
                    agent.set_model(model).await;
                    Ok(())
                })
            })
            .await;
        let callback_agent = agent.clone();
        let second = agent
            .subscribe(move |_event, _signal| {
                let agent = callback_agent.clone();
                Box::pin(async move {
                    assert_eq!(agent.state().await.model.id, "restored-primary");
                    Ok(())
                })
            })
            .await;
        let inner = agent.inner.clone();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            agent
                .inner
                .run_with_lifecycle(move |_signal, _override| async move {
                    inner.process_events(AgentEvent::AgentStart).await
                }),
        )
        .await;
        assert!(entered.load(std::sync::atomic::Ordering::SeqCst));
        result
            .expect("awaited listener deadlocked on agent state")
            .unwrap();
        first.unsubscribe().await;
        second.unsubscribe().await;
