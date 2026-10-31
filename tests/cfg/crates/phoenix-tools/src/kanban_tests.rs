// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\kanban.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{GoalId, GoalState, TaskId, TaskState};
    use phoenix_storage::{GoalRow, TaskRow};

    fn structured(output: &ToolOutput) -> &Value {
        output
            .structured
            .as_ref()
            .expect("the tool output should carry structured data")
    }

    async fn board() -> (phoenix_storage::Store, GoalId) {
        let dir = tempfile::tempdir().unwrap();
        let store = phoenix_storage::Store::new(&dir.path().join("kanban.db")).unwrap();
        let goal = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal.to_string(),
                title: "Board".into(),
                description: None,
                state: GoalState::Active.as_str().into(),
                plan: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                completed_at: None,
                budget: None,
                result: None,
            })
            .await
            .unwrap();
        (store, goal)
    }

    fn tool(store: &phoenix_storage::Store, action: KanbanAction) -> KanbanTool {
        KanbanTool::new(store.clone(), action)
    }

    async fn card(store: &phoenix_storage::Store, goal: GoalId, title: &str) -> TaskId {
        let id = TaskId::new();
        store
            .insert_task(&TaskRow {
                id: id.to_string(),
                goal_id: goal.to_string(),
                parent_id: None,
                title: title.into(),
                description: None,
                role: None,
                state: TaskState::Pending.as_str().into(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 1,
                model: None,
                created_at: chrono::Utc::now().to_rfc3339(),
                updated_at: None,
                started_at: None,
                ended_at: None,
                tokens_in: 0,
                tokens_out: 0,
                cost_micros: 0,
                owner_agent: None,
            })
            .await
            .unwrap();
        id
    }

    #[tokio::test]
    async fn a_card_is_created_listed_and_shown() {
        let (store, goal) = board().await;
        let created = tool(&store, KanbanAction::Create)
            .execute(&json!({"goal_id": goal.to_string(), "title": "Write the report"}))
            .await;
        assert!(!created.is_error, "{}", created.content);
        let id = structured(&created)["card"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let listed = tool(&store, KanbanAction::List).execute(&json!({})).await;
        assert!(!listed.is_error);
        assert_eq!(structured(&listed)["count"], 1);

        let shown = tool(&store, KanbanAction::Show)
            .execute(&json!({"task_id": id}))
            .await;
        assert!(!shown.is_error, "{}", shown.content);
        assert_eq!(structured(&shown)["card"]["title"], "Write the report");
    }

    #[tokio::test]
    async fn a_blocked_card_is_released_with_its_reason() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Blocked work").await;
        let blocked = tool(&store, KanbanAction::Block)
            .execute(&json!({"task_id": id.to_string(), "body": "waiting on the vendor"}))
            .await;
        assert!(!blocked.is_error, "{}", blocked.content);
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Blocked.as_str()
        );

        let released = tool(&store, KanbanAction::Unblock)
            .execute(&json!({"task_id": id.to_string(), "body": "the vendor answered"}))
            .await;
        assert!(!released.is_error, "{}", released.content);
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Ready.as_str()
        );
        let comments = store.list_task_comments(id).await.unwrap();
        assert!(
            comments.iter().any(|comment| comment.kind == "unblock"),
            "the release reason must be recorded"
        );
    }

    #[tokio::test]
    async fn a_comment_and_an_attachment_are_recorded() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Deliver the build").await;
        let commented = tool(&store, KanbanAction::Comment)
            .execute(&json!({"task_id": id.to_string(), "body": "the build is green"}))
            .await;
        assert!(!commented.is_error, "{}", commented.content);

        let attached = tool(&store, KanbanAction::Attach)
            .execute(&json!({"task_id": id.to_string(), "path": "target/phoenix.exe"}))
            .await;
        assert!(!attached.is_error, "{}", attached.content);

        let attachments = tool(&store, KanbanAction::Attachments)
            .execute(&json!({"task_id": id.to_string()}))
            .await;
        assert!(!attachments.is_error);
        assert_eq!(structured(&attachments)["count"], 1);
        assert_eq!(
            structured(&attachments)["attachments"][0]["reference"],
            "target/phoenix.exe"
        );
    }

    #[tokio::test]
    async fn the_board_never_declares_a_card_complete() {
        let (store, goal) = board().await;
        let id = card(&store, goal, "Unverified work").await;
        // A card that is not running cannot be handed to review.
        let review = tool(&store, KanbanAction::RequestReview)
            .execute(&json!({"task_id": id.to_string(), "result": "done"}))
            .await;
        assert!(review.is_error, "a pending card must not reach review");
        assert_eq!(
            store.get_task(id).await.unwrap().unwrap().state,
            TaskState::Pending.as_str()
        );
    }

    #[tokio::test]
    async fn every_board_tool_has_a_spec() {
        let (store, _goal) = board().await;
        let tools = KanbanTool::all(store);
        assert_eq!(tools.len(), 13);
        let names: std::collections::BTreeSet<String> =
            tools.iter().map(|tool| tool.spec().name.clone()).collect();
        assert_eq!(names.len(), tools.len(), "a board tool name is used twice");
        assert!(names.contains("kanban_list"));
        assert!(names.contains("kanban_request_review"));
        assert!(names.contains("kanban_unblock"));
    }
