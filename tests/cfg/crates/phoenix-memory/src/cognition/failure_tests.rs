// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-memory\src\cognition\failure.rs
// original inline module name: tests

    use super::*;
    use std::sync::Arc;

    #[tokio::test]
    async fn records_and_recalls_a_failure_outcome_in_the_shared_store() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            phoenix_storage::Store::new(&directory.path().join("failure-memory.db")).unwrap(),
        );
        let service = FailureRecoveryService::new(MemoryService::new(store));
        let item = service
            .record_outcome(
                "workspace",
                "run-42",
                "git commit",
                "the commit was rejected because the branch was behind",
                Some("fetch and rebase before retrying"),
                true,
            )
            .await
            .unwrap();
        assert_eq!(item.memory_type, MemoryType::Event);
        assert_eq!(item.source_ref.as_deref(), Some("run-42"));
        assert!(item.tags.iter().any(|tag| tag == "recovered"));
        let hits = service.recall("branch behind rebase", "workspace", 5).await.unwrap();
        assert!(hits.iter().any(|hit| hit.item.id == item.id));
    }

    #[test]
    fn rejects_empty_or_unbounded_inputs() {
        assert!(validate_text("operation", "  ", MAX_OPERATION_BYTES).is_err());
        assert!(validate_text("summary", &"x".repeat(MAX_SUMMARY_BYTES + 1), MAX_SUMMARY_BYTES).is_err());
    }
