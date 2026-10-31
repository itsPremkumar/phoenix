// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\parallel.rs
// original inline module name: tests

    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn the_probes_run_and_their_workspaces_are_removed() {
        let dir = tempdir().unwrap();
        let labels = vec!["a".to_string(), "b".to_string(), "c".to_string()];
        let settings = ParallelSettings {
            max_concurrency: 2,
            workspace_root: dir.path().to_path_buf(),
            max_probes: 32,
        };
        let outcomes = run_probes(&labels, &settings, |label, path| async move {
            assert!(path.exists());
            Ok(label.to_uppercase())
        })
        .await;
        assert_eq!(outcomes.len(), 3);
        for outcome in &outcomes {
            assert!(outcome.succeeded());
            assert!(!outcome.workspace.exists());
        }
    }

    #[tokio::test]
    async fn the_results_follow_the_order_of_the_probes() {
        let dir = tempdir().unwrap();
        let labels = vec!["a".to_string(), "b".to_string()];
        let settings = ParallelSettings {
            max_concurrency: 2,
            workspace_root: dir.path().to_path_buf(),
            max_probes: 32,
        };
        let outcomes = run_probes(&labels, &settings, |label, _| async move {
            // The first probe is slow, so a run that did not keep the order would show it.
            if label == "a" {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Ok(label)
        })
        .await;
        let labels: Vec<&str> = outcomes.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["a", "b"]);
