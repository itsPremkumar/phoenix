// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-swarm\src\storage\mod.rs
// original inline module name: event_scope_tests

    use super::{MemorySwarmStore, SwarmStore};
    use crate::types::{SwarmEvent, SwarmEventKind};

    #[tokio::test]
    async fn scoped_replay_filters_before_limit_and_keeps_global_cursor() {
        let store = MemorySwarmStore::default();
        for (id, swarm) in [("a1", Some("alpha")), ("b1", Some("beta")), ("a2", Some("alpha"))] {
            store.append_event(&SwarmEvent::new(
                id, swarm.map(str::to_owned), None, None, SwarmEventKind::MessageSent,
                serde_json::json!({}), "2026-01-01T00:00:00Z",
            )).await.unwrap();
        }

        let page = store.replay_events_for_swarm("alpha", 0, 2).await.unwrap();
        assert_eq!(page.iter().map(|event| event.seq).collect::<Vec<_>>(), vec![1, 3]);
        let resumed = store.replay_events_for_swarm("alpha", 1, 2).await.unwrap();
        assert_eq!(resumed.iter().map(|event| event.seq).collect::<Vec<_>>(), vec![3]);
