// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\lib.rs
// original inline module name: tests

    use super::*;
    use async_trait::async_trait;
    use phoenix_apply_patch::AppliedChange;
    use phoenix_config::Config;
    use phoenix_core::{FinishReason, GoalId, GoalState, ProviderKind, TaskState, Usage};
    use phoenix_models::{
        build_router, ChatProvider, ChatRequest, ChatResponse, ChatStream, ModelRegistry,
        UpstreamModel,
    };
    use phoenix_plugins::PhoenixTool;
    use phoenix_storage::{GoalRow, TaskRow};
    use phoenix_tools::ToolPolicyConfig;
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };
    use tempfile::tempdir;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn bot_behavior_modes_accept_the_legacy_key_and_ordered_composition() {
        let legacy = serde_json::json!({"behavior_mode": "review"});
        assert_eq!(
            selected_bot_behavior_modes(&legacy).unwrap(),
            vec!["review".to_string()]
        );

        let composed = serde_json::json!({
            "behavior_mode": "review",
            "behavior_modes": ["planning", "review", "research"]
        });
        assert_eq!(
            selected_bot_behavior_modes(&composed).unwrap(),
            vec![
                "review".to_string(),
                "planning".to_string(),
                "research".to_string()
            ]
        );
    }

    #[test]
    fn bot_behavior_mode_composition_rejects_invalid_and_oversized_values() {
        assert!(selected_bot_behavior_modes(&serde_json::json!({
            "behavior_modes": "review"
        }))
        .is_err());
        assert!(selected_bot_behavior_modes(&serde_json::json!({
            "behavior_modes": ["review", " "]
        }))
        .is_err());
        assert!(selected_bot_behavior_modes(&serde_json::json!({
            "behavior_modes": ["a", "b", "c", "d", "e", "f", "g", "h", "i"]
        }))
        .is_err());
    }

    #[test]
    fn compaction_summary_is_bounded_and_deterministic() {
        let messages: Vec<Message> = (0..100)
            .map(|index| Message::user(format!("message number {index}")))
            .collect();
        let summary = summarize_history(&messages);
        assert!(summary.len() <= 8 * 1024);
        assert!(summary.contains("message number 0"));
        assert!(summary.contains("more messages"));
        // The same input always yields the same summary.
        assert_eq!(summary, summarize_history(&messages));
    }

    #[tokio::test]
    async fn a_delegated_worktree_is_checked_out_at_head_beside_the_workspace() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .expect("git is installed");
            assert!(status.success(), "git {args:?} failed");
        };
        git(&["init", "--quiet"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Phoenix Test"]);
        std::fs::write(repo.join("tracked.txt"), "hello").unwrap();
        git(&["add", "."]);
        git(&["commit", "--quiet", "-m", "initial"]);

        let thread = ThreadId::new();
        let path = create_delegation_worktree(&repo, "Review Bot", &thread).unwrap();
        assert!(path.starts_with(dir.path().join(".phoenix-worktrees")));
        assert_eq!(
            std::fs::read_to_string(path.join("tracked.txt")).unwrap(),
            "hello"
        );
        assert!(path.join(".git").is_file());

        // The registry keeps every capability but resolves files inside the worktree.
        std::fs::write(repo.join("parent-only.txt"), "parent").unwrap();
        let registry = ToolRegistry::new(&[repo.clone()], true, &[]).unwrap();
        let isolated = registry.with_workspace_roots(vec![path.clone()]).unwrap();
        let read = isolated
            .execute("fs_read", &json!({"path":"tracked.txt"}))
            .await;
        assert!(!read.is_error, "{}", read.content);
        let parent = isolated
            .execute("fs_read", &json!({"path":"parent-only.txt"}))
            .await;
        assert!(parent.is_error, "the parent checkout leaked into the child");
        let escape = isolated
            .execute("fs_read", &json!({"path":"../repo/parent-only.txt"}))
            .await;
        assert!(escape.is_error, "a path escaped the child jail");

        let _ = std::process::Command::new("git")
            .args(["worktree", "remove", "--force"])
            .arg(&path)
            .current_dir(&repo)
            .output();
