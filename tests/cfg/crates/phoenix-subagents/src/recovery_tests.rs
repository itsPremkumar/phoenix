// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-subagents\src\recovery.rs
// original inline module name: tests

    use super::*;
    use crate::budget::Budget;
    use crate::lineage::Lineage;
    use crate::store::InMemorySubagentStore;
    use std::sync::Arc;

    fn record(run_id: &str, owner: &str, state: SubagentState) -> crate::store::SubagentRunRecord {
        let mut record = crate::store::SubagentRunRecord::new(
            &RunId::new(),
            Lineage::root(&RunId::new()),
            owner,
            "goal",
            "delegate",
            Budget::default(),
        );
        record.run_id = run_id.to_string();
        record.state = state;
        record
    }

    #[tokio::test]
    async fn interrupted_roots_requeue_before_their_children() {
        let store = Arc::new(InMemorySubagentStore::new());
        let mut root = record("root", "owner", SubagentState::Running);
        store.create(root.clone()).await.unwrap();

        let mut child = record("child", "owner", SubagentState::Ready);
        child.parent_run_id = Some("root".into());
        child.lineage.parent_run_id = Some("root".into());
        child.lineage.depth = 1;
        store.create(child).await.unwrap();

        let mut grandchild = record("grandchild", "owner", SubagentState::Running);
        grandchild.parent_run_id = Some("child".into());
        grandchild.lineage.parent_run_id = Some("child".into());
        grandchild.lineage.depth = 2;
        store.create(grandchild).await.unwrap();

        let recovery = StoreRecovery::new(store.clone());
        let survey = recovery.survey().await.unwrap();
        assert_eq!(survey.len(), 3);

        let root_entry = survey.iter().find(|r| r.run_id == "root").unwrap();
        assert_eq!(root_entry.kind, RecoveredKind::Interrupted);
        assert!(root_entry.requeue, "a root with no pending parent requeues");

        let child_entry = survey.iter().find(|r| r.run_id == "child").unwrap();
        assert!(
            !child_entry.requeue,
            "a child of an interrupted parent waits for the parent"
        );

        let grandchild_entry = survey
            .iter()
            .find(|r| r.run_id == "grandchild")
            .unwrap();
        assert!(!grandchild_entry.requeue);
    }

    #[tokio::test]
    async fn finished_runs_wait_and_closed_runs_are_invisible() {
        let store = Arc::new(InMemorySubagentStore::new());
        let mut finished = record("done", "owner", SubagentState::Completed);
        store.create(finished.clone()).await.unwrap();
        let mut paused = record("parked", "owner", SubagentState::Paused);
        paused.attempts = 2;
        store.create(paused).await.unwrap();
        let mut closed = record("gone", "owner", SubagentState::Completed);
        closed.state = SubagentState::Running;
        store.create(closed).await.unwrap();
        store
            .transition("gone", SubagentState::Closed, None)
            .await
            .unwrap();

        let survey = StoreRecovery::new(store).survey().await.unwrap();
        assert_eq!(survey.len(), 2, "closed runs are not recoverable");
        assert!(survey
            .iter()
            .all(|entry| entry.kind == RecoveredKind::Waiting && !entry.requeue));

        let _ = finished;
    }
