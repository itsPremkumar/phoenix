// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-storage-surrealdb\src\approval_repository.rs
// original inline module name: tests

    use super::*;
    use crate::runtime::SurrealRepositories;

    #[tokio::test]
    async fn in_memory_approval_repository_works() {
        let repositories = SurrealRepositories::open_in_memory("test-owner")
            .await
            .expect("repositories open");

        let approval_repo = repositories.core.clone();

        // The decide path validates that the referenced run exists for the
        // owner, so the referenced rows are created first — with the exact
        // record ids the approval links to.
        repositories
            .engine
            .execute(
                "CREATE type::record('thread', 'test-thread-1') SET record_id = 'test-thread-1', owner_id = 'test-owner', created_at = time::now(), updated_at = time::now();",
            )
            .await
            .expect("thread row");
        repositories
            .engine
            .execute(
                "CREATE type::record('run', 'test-run-1') SET record_id = 'test-run-1', owner_id = 'test-owner', state = 'awaiting_approval', started_at = time::now(), steps = 0, created_at = time::now();",
            )
            .await
            .expect("run row");

        // Test create and get approval
        let approval = ApprovalRecord {
            id: SurrealCoreStore::id("approval", "test-approval-1"),
            record_id: "test-approval-1".to_string(),
            owner_id: "test-owner".to_string(),
            run_id: Some(SurrealCoreStore::id("run", "test-run-1")),
            thread_id: Some(SurrealCoreStore::id("thread", "test-thread-1")),
            call_id: "test-call-1".to_string(),
            tool_name: "test_tool".to_string(),
            arguments: Some(r#"{"arg": "value"}"#.to_string()),
            args_redacted: Some(r#"{"arg": "***"}"#.to_string()),
            argument_digest: Some("abc123".to_string()),
            risk: Some("low".to_string()),
            state: "pending".to_string(),
            decided_by: None,
            decided_at: None,
            expires_at: Some(surrealdb::types::Datetime::from(
                chrono::Utc::now() + chrono::Duration::hours(1),
            )),
            consumed_at: None,
            decision_scope: None,
            note: None,
            reason: Some("Test approval".to_string()),
            created_at: surrealdb::types::Datetime::now(),
        };

        approval_repo
            .create_approval_for_owner(&approval)
            .await
            .expect("create approval");

        let fetched = approval_repo
            .get_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("get approval");
        assert!(fetched.is_some());
        assert_eq!(fetched.unwrap().record_id, "test-approval-1");

        // Test get approval for call
        let by_call = approval_repo
            .get_approval_for_call_for_owner("test-owner", "test-run-1", "test-call-1")
            .await
            .expect("get approval for call");
        assert!(by_call.is_some());
        assert_eq!(by_call.unwrap().call_id, "test-call-1");

        // Test list pending
        let pending = approval_repo
            .list_pending_approvals_for_owner("test-owner", 10)
            .await
            .expect("list pending");
        assert!(!pending.is_empty());

        // Consumption is only valid after an operator has decided the approval.
        approval_repo
            .engine()
            .execute_with(
                "UPDATE $id SET state = 'approved' WHERE owner_id = $owner;",
                vec![
                    (
                        "id",
                        value(SurrealCoreStore::id("approval", "test-approval-1")),
                    ),
                    ("owner", value("test-owner")),
                ],
            )
            .await
            .expect("decide approval for consume fixture");

        // Test consume
        let consumed = approval_repo
            .consume_tool_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("consume approval");
        assert!(consumed);

        // A second consume is refused: the approval is one-time.
        let again = approval_repo
            .consume_tool_approval_for_owner("test-owner", "test-approval-1")
            .await
            .expect("second consume");
        assert!(!again);

        // Test expire on non-existent
        let expired = approval_repo
            .expire_tool_approval_for_owner("test-owner", "non-existent")
            .await
            .expect("expire approval");
        assert!(!expired);
