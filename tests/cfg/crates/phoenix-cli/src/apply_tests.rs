// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\apply.rs
// original inline module name: tests

    use super::*;
    use phoenix_apply_patch::{AppliedChange, AppliedPatch};
    use phoenix_core::{EventId, GoalId, GoalState, RunId, Severity, TaskState, ThreadId};
    use phoenix_runtime::turn_diff::TurnDiffTracker;
    use phoenix_storage::{EventRow, GoalRow, TaskRow};
    use std::process::Command;
    use tempfile::tempdir;

    fn git(root: &Path, args: &[&str]) -> std::process::Output {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("git is required for apply tests")
    }

    fn init_repo(root: &Path) {
        assert!(git(root, &["init", "--quiet"]).status.success());
        for args in [
            ["config", "core.autocrlf", "false"],
            ["config", "user.email", "phoenix@example.invalid"],
            ["config", "user.name", "Phoenix Tests"],
        ] {
            assert!(git(root, &args).status.success());
        }
    }

    /// Insert a goal and task, optionally running it through the real claim/link flow so a
    /// linked run carries a `turn.diff` event (`None` leaves the task without a linked run).
    async fn seed_task_with_diff(store: &Store, unified_diff: Option<&str>) -> TaskId {
        let goal_id = GoalId::new();
        store
            .insert_goal(&GoalRow {
                id: goal_id.to_string(),
                title: "Apply program".into(),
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
        let task_id = TaskId::new();
        store
            .insert_task(&TaskRow {
                id: task_id.to_string(),
                goal_id: goal_id.to_string(),
                parent_id: None,
                title: "Edit the repository".into(),
                description: None,
                role: None,
                state: TaskState::Pending.as_str().into(),
                priority: 0,
                acceptance: None,
                result: None,
                error: None,
                attempts: 0,
                max_attempts: 2,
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
        let Some(unified_diff) = unified_diff else {
            return task_id;
        };

        store
            .claim_next_task("apply-worker", 1, 60)
            .await
            .unwrap()
            .expect("the pending task is claimable");
        let thread_id = ThreadId::new();
        store.create_thread(thread_id, None, None).await.unwrap();
        let run_id = RunId::new();
        store
            .create_run(run_id, thread_id, "apply the stored diff")
            .await
            .unwrap();
        store
            .link_task_run_claim(task_id, "apply-worker", run_id)
            .await
            .unwrap();
        store
            .append_event(&EventRow {
                id: EventId::new().to_string(),
                run_id: run_id.to_string(),
                seq: 0,
                kind: "turn.diff".into(),
                severity: Severity::Info.as_str().into(),
                message: "Turn diff updated".into(),
                payload: serde_json::json!({"unified_diff": unified_diff}).to_string(),
                created_at: chrono::Utc::now().to_rfc3339(),
            })
            .await
            .unwrap();
        task_id
