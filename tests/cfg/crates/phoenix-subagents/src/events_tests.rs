// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\events.rs
// original inline module name: tests

    use super::*;

    fn created(run: &str) -> SubagentEvent {
        SubagentEvent::Created {
            run_id: run.into(),
            preset: Some("deep-research".into()),
            role: Some("researcher".into()),
            strategy: "delegate".into(),
        }
    }

    #[tokio::test]
    async fn the_journal_orders_events_per_run() {
        let sink = InMemoryEventSink::new(100);
        let seq_a = sink.append(created("a")).await.unwrap();
        let seq_b = sink.append(created("b")).await.unwrap();
        let seq_a2 = sink
            .append(SubagentEvent::Started {
                run_id: "a".into(),
            })
            .await
            .unwrap();
        assert!(seq_a2 > seq_a);
        assert!(seq_b > seq_a);

        let journal = sink.list("a").await.unwrap();
        assert_eq!(journal.len(), 2);
        assert_eq!(journal[0].event.kind(), "created");
        assert_eq!(journal[1].event.kind(), "started");

        let after = sink.list_after("a", seq_a).await.unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].event.kind(), "started");
        assert_eq!(sink.len_for("b"), 1);
    }

    #[tokio::test]
    async fn the_journal_is_bounded_per_run() {
        let sink = InMemoryEventSink::new(3);
        for _ in 0..10 {
            sink.append(created("chatty"))
                .await
                .expect("append always works");
        }
        assert_eq!(sink.len_for("chatty"), 3, "the oldest entries fell off");
    }

    #[tokio::test]
    async fn the_null_sink_is_a_silent_shim() {
        let sink = NullEventSink;
        assert_eq!(sink.append(created("x")).await.unwrap(), 0);
        assert!(sink.list("x").await.unwrap().is_empty());
    }
