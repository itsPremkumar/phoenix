//! `phoenix apply` — apply a task's persisted turn diff to this repository.
//!
//! Codex's `apply` fetches the latest diff produced by a cloud task; Phoenix keeps the
//! equivalent artifact locally: the newest run linked to the task's attempts, and the payload
//! of that run's most recent `turn.diff` event. The diff is applied with `git apply --3way`
//! (see [`phoenix_runtime::apply`]). There is deliberately no local-diff mode — Codex's
//! command always targets a task — and an empty stored diff (nothing changed, or tracking was
//! invalidated by an inexact patch) fails loudly instead of being treated as "nothing to do".

use anyhow::{bail, Context, Result};
use phoenix_config::{Config, ConfigLoadOptions};
use phoenix_core::TaskId;
use phoenix_runtime::apply::apply_git_patch;
use phoenix_storage_surrealdb::Store;
use std::path::Path;

use crate::cli::ApplyArgs;
use crate::exec;

/// Run `phoenix apply`. Returns the process exit code.
pub async fn run(args: ApplyArgs) -> Result<i32> {
    if let Some(dir) = &args.cd {
        let canonical = std::fs::canonicalize(dir)
            .with_context(|| format!("--cd `{}` cannot be resolved", dir.display()))?;
        if !canonical.is_dir() {
            bail!("--cd `{}` is not a directory", canonical.display());
        }
        std::env::set_current_dir(&canonical).with_context(|| {
            format!(
                "cannot change the working directory to `{}`",
                canonical.display()
            )
        })?;
    }

    let config = if args.ignore_user_config {
        Config::default()
    } else {
        Config::load_with_options(ConfigLoadOptions {
            ignore_user_config: false,
            strict: args.strict_config,
            ..ConfigLoadOptions::default()
        })?
    };

    let task_id: TaskId = args
        .task_id
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("`{}` is not a task id", args.task_id))?;

    let (store, _ephemeral) = exec::open_store(&config, false).await?;
    let cwd = std::env::current_dir().context("cannot resolve the current directory")?;
    apply_task_diff(&store, task_id, &cwd).await?;
    println!("Successfully applied diff");
    Ok(0)
}

/// Resolve the turn diff stored for `task_id` and apply it inside `cwd`.
async fn apply_task_diff(store: &Store, task_id: TaskId, cwd: &Path) -> Result<()> {
    if store.get_task(task_id).await?.is_none() {
        bail!("task {task_id} was not found in this database");
    }
    let run_ids = store.list_task_run_ids(task_id).await?;
    if run_ids.is_empty() {
        bail!("no run is linked to task {task_id}; run it under a task worker first");
    }

    let mut stored = None;
    for run_id in &run_ids {
        if let Some(payload) = store.latest_turn_diff(*run_id).await? {
            stored = Some((*run_id, payload));
            break;
        }
    }
    let Some((run_id, payload)) = stored else {
        bail!("no stored turn diff for task {task_id}");
    };
    let unified_diff = serde_json::from_str::<serde_json::Value>(&payload)
        .ok()
        .and_then(|value| {
            value
                .get("unified_diff")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    if unified_diff.trim().is_empty() {
        bail!(
            "no stored turn diff for task {task_id} (run {run_id}): the turn changed nothing or its tracking was invalidated"
        );
    }

    let result = apply_git_patch(cwd, &unified_diff)?;
    if result.exit_code != 0 {
        bail!(
            "Git apply failed (applied={}, skipped={}, conflicts={})\nstdout:\n{}\nstderr:\n{}",
            result.applied_paths.len(),
            result.skipped_paths.len(),
            result.conflicted_paths.len(),
            result.stdout,
            result.stderr
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use phoenix_apply_patch::{AppliedChange, AppliedPatch};
    use phoenix_core::{EventId, GoalId, GoalState, RunId, Severity, TaskState, ThreadId};
    use phoenix_runtime::turn_diff::TurnDiffTracker;
    use phoenix_storage_surrealdb::{EventRow, GoalRow, TaskRow};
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
                ..Default::default()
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
    }

    /// A rendered turn diff that adds `added.txt` and edits one line of `file.txt`.
    fn sample_turn_diff() -> String {
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&AppliedPatch {
            changes: vec![
                AppliedChange::Add {
                    path: "added.txt".to_string(),
                    content: "new file\n".to_string(),
                    overwritten: None,
                },
                AppliedChange::Update {
                    path: "file.txt".to_string(),
                    move_to: None,
                    old_content: "one\ntwo\nthree\n".to_string(),
                    new_content: "one\nTWO\nthree\n".to_string(),
                    overwritten_move: None,
                },
            ],
            added: vec!["added.txt".to_string()],
            modified: vec!["file.txt".to_string()],
            exact: true,
            ..Default::default()
        });
        tracker
            .unified_diff()
            .expect("turn diff renders")
            .to_string()
    }

    fn seeded_repo(root: &Path) {
        std::fs::create_dir_all(root).unwrap();
        init_repo(root);
        std::fs::write(root.join("file.txt"), "one\ntwo\nthree\n").unwrap();
        assert!(git(root, &["add", "."]).status.success());
        assert!(git(root, &["commit", "--quiet", "-m", "base"])
            .status
            .success());
    }

    #[tokio::test]
    async fn applies_the_stored_turn_diff_to_a_repository() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let repo = dir.path().join("repo");
        seeded_repo(&repo);

        let task_id = seed_task_with_diff(&store, Some(&sample_turn_diff())).await;
        apply_task_diff(&store, task_id, &repo)
            .await
            .expect("the stored diff applies");

        assert_eq!(
            std::fs::read_to_string(repo.join("added.txt")).unwrap(),
            "new file\n"
        );
        assert_eq!(
            std::fs::read_to_string(repo.join("file.txt")).unwrap(),
            "one\nTWO\nthree\n"
        );
    }

    #[tokio::test]
    async fn reports_git_apply_failures_with_counts() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let repo = dir.path().join("repo");
        seeded_repo(&repo);
        // A dirty worktree makes `git apply --3way` refuse the preimage mismatch.
        std::fs::write(repo.join("file.txt"), "one\nDIRTY\nthree\n").unwrap();

        let task_id = seed_task_with_diff(&store, Some(&sample_turn_diff())).await;
        let error = apply_task_diff(&store, task_id, &repo)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("Git apply failed (applied="), "{error}");
        assert!(
            error.contains("does not match index") || error.contains("patch does not apply"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn rejects_unknown_tasks_and_tasks_without_a_linked_run() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let repo = dir.path().join("repo");
        seeded_repo(&repo);

        let error = apply_task_diff(&store, TaskId::new(), &repo)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("was not found"), "{error}");

        let task_id = seed_task_with_diff(&store, None).await;
        let error = apply_task_diff(&store, task_id, &repo)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("no run is linked"), "{error}");
    }

    #[tokio::test]
    async fn rejects_an_empty_or_invalidated_stored_diff() {
        let dir = tempdir().unwrap();
        let store = Store::new(&dir.path().join("phoenix.db")).unwrap();
        let repo = dir.path().join("repo");
        seeded_repo(&repo);

        let task_id = seed_task_with_diff(&store, Some("")).await;
        let error = apply_task_diff(&store, task_id, &repo)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("no stored turn diff"), "{error}");
        assert!(!repo.join("added.txt").exists());
    }
}
