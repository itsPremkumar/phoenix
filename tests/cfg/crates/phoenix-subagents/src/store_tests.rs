// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\store.rs
// original inline module name: tests

    use super::*;
    use crate::state::SubagentState;

    fn record(run_id: &str, owner: &str) -> SubagentRunRecord {
        SubagentRunRecord {
            run_id: run_id.to_string(),
            parent_run_id: None,
            thread_id: None,
            owner: owner.to_string(),
            goal: "test the store".into(),
            context: String::new(),
            preset: None,
            role: None,
            strategy: "delegate".into(),
            state: SubagentState::Created,
            budget: Budget::default(),
            lineage: crate::lineage::Lineage::root(&RunId::new()),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            result: None,
            error: None,
            verdict: None,
            metadata: BTreeMap::new(),
            attempts: 1,
            spawn_request: None,
        }
    }

    #[tokio::test]
    async fn records_are_created_transitioned_and_completed() {
        let store = InMemorySubagentStore::new();
        store.create(record("r1", "owner-a")).await.unwrap();

        store
            .transition("r1", SubagentState::Routed, None)
            .await
            .unwrap();
        for state in [
            SubagentState::Authorized,
            SubagentState::Ready,
            SubagentState::Running,
        ] {
            store.transition("r1", state, None).await.unwrap();
        }

        let result = store
            .complete(
                "r1",
                StoredResult {
                    answer: "done".into(),
                    structured: None,
                    route_report: None,
                    worktree: None,
                    group: None,
                    usage: Default::default(),
                    truncated: false,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(result.state, SubagentState::Completed);
        assert_eq!(result.result.as_ref().unwrap().answer, "done");

        // An illegal transition is refused by the store itself.
        let error = store
            .transition("r1", SubagentState::Running, None)
            .await
            .expect_err("completed refuses running");
        assert!(matches!(error, SubagentError::IllegalTransition { .. }), "{error}");
    }

    #[tokio::test]
    async fn duplicate_ids_and_missing_runs_are_named_errors() {
        let store = InMemorySubagentStore::new();
        store.create(record("r1", "owner-a")).await.unwrap();
        let error = store
            .create(record("r1", "owner-a"))
            .await
            .expect_err("duplicates are refused");
        assert!(error.to_string().contains("already exists"), "{error}");
        let error = store
            .transition("missing", SubagentState::Running, None)
            .await
            .expect_err("missing runs are refused");
        assert!(error.to_string().contains("was not found"), "{error}");
    }

    #[tokio::test]
    async fn scoping_hides_other_owners() {
        let store = InMemorySubagentStore::new();
        store.create(record("mine", "owner-a")).await.unwrap();
        store.create(record("theirs", "owner-b")).await.unwrap();

        let scoped = store.scoped_to("owner-a");
        assert!(scoped.get("mine").await.unwrap().is_some());
        assert!(scoped.get("theirs").await.unwrap().is_none());
        assert_eq!(scoped.list_by_owner("owner-a", 10).await.unwrap().len(), 1);

        // The wide store still sees both; both records hold budget slots
        // because a created run reserves one before it executes.
        assert_eq!(store.list_by_owner("owner-a", 10).await.unwrap().len(), 1);
        assert_eq!(store.count_live().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn listings_answer_children_live_and_resumable() {
        let store = InMemorySubagentStore::new();
        store.create(record("parent", "owner-a")).await.unwrap();
        let mut child = record("child", "owner-a");
        child.parent_run_id = Some("parent".into());
        child.lineage.parent_run_id = Some("parent".into());
        child.state = SubagentState::Running;
        store.create(child).await.unwrap();

        assert_eq!(store.list_children("parent", 10).await.unwrap().len(), 1);
        // Both records hold budget slots: the created parent and the running child.
        assert_eq!(store.count_live().await.unwrap(), 2);
        assert!(store
            .list_live(10)
            .await
            .unwrap()
            .iter()
            .any(|record| record.run_id == "child"));

        store
            .transition("child", SubagentState::Failed, Some("boom"))
            .await
            .unwrap();
        let resumed = store.record_resume("child").await.unwrap();
        assert_eq!(resumed.attempts, 2);
        assert!(store.list_resumable(10).await.unwrap()[0].run_id == "child");

        let merged = store
            .merge_metadata("child", BTreeMap::from([("k".into(), serde_json::json!(1))]))
            .await
            .unwrap();
        assert_eq!(merged.metadata["k"], serde_json::json!(1));
    }
