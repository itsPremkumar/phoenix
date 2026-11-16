use std::path::{Path, PathBuf};

use futures_util::stream::{self, StreamExt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParallelSettings {
    pub max_concurrency: usize,
    pub workspace_root: PathBuf,
    pub max_probes: usize,
}

impl Default for ParallelSettings {
    fn default() -> Self {
        Self {
            max_concurrency: 4,
            workspace_root: std::env::temp_dir(),
            max_probes: 32,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolatedWorkspace {
    pub label: String,
    pub path: PathBuf,
}

pub fn create_workspace(root: &Path, label: &str) -> Result<IsolatedWorkspace, String> {
    let safe: String = label
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || character == '-' || character == '_' {
                character
            } else {
                '-'
            }
        })
        .collect();
    let unique = format!(
        "phoenix-probe-{safe}-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let path = root.join(unique);
    std::fs::create_dir_all(&path)
        .map_err(|error| format!("cannot create the workspace {}: {error}", path.display()))?;
    Ok(IsolatedWorkspace {
        label: label.to_string(),
        path,
    })
}

pub fn cleanup(workspace: &IsolatedWorkspace) -> Result<(), String> {
    match std::fs::remove_dir_all(&workspace.path) {
        Ok(()) => Ok(()),
        Err(error) => Err(format!(
            "cannot remove the workspace {}: {error}",
            workspace.path.display()
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOutcome<T> {
    pub label: String,
    pub workspace: PathBuf,
    pub result: Option<T>,
    pub error: Option<String>,
}

impl<T> ProbeOutcome<T> {
    pub fn succeeded(&self) -> bool {
        self.result.is_some()
    }
}

pub async fn run_probes<T, F, Fut>(
    labels: &[String],
    settings: &ParallelSettings,
    mut probe: F,
) -> Vec<ProbeOutcome<T>>
where
    F: FnMut(String, PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
{
    let selected: Vec<&String> = labels.iter().take(settings.max_probes.max(1)).collect();
    let concurrency = settings.max_concurrency.max(1);
    let root = settings.workspace_root.clone();

    enum Minted<Fut> {
        Ready(String, IsolatedWorkspace, Fut),
        Failed(String, PathBuf, String),
    }

    let mut minted: Vec<Minted<Fut>> = Vec::with_capacity(selected.len());
    for label_ref in selected {
        let label = label_ref.clone();
        let root = root.clone();
        match create_workspace(&root, &label) {
            Err(error) => minted.push(Minted::Failed(label, root, error)),
            Ok(workspace) => {
                let fut = probe(label.clone(), workspace.path.clone());
                minted.push(Minted::Ready(label, workspace, fut));
            }
        }
    }

    stream::iter(minted)
        .map(|item| async move {
            match item {
                Minted::Failed(label, root, error) => ProbeOutcome {
                    label,
                    workspace: root,
                    result: None,
                    error: Some(error),
                },
                Minted::Ready(label, workspace, fut) => {
                    let (result, error) = match fut.await {
                        Ok(value) => (Some(value), None),
                        Err(error) => (None, Some(error)),
                    };
                    let _ = cleanup(&workspace);
                    ProbeOutcome {
                        label,
                        workspace: workspace.path,
                        result,
                        error,
                    }
                }
            }
        })
        .buffered(concurrency)
        .collect()
        .await
}

#[cfg(test)]
mod tests {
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
            if label == "a" {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Ok(label)
        })
        .await;
        let labels: Vec<&str> = outcomes.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["a", "b"]);
    }

    #[tokio::test]
    async fn a_failing_probe_is_reported_and_the_others_still_run() {
        let dir = tempdir().unwrap();
        let labels = vec!["a".to_string(), "b".to_string()];
        let settings = ParallelSettings {
            max_concurrency: 2,
            workspace_root: dir.path().to_path_buf(),
            max_probes: 32,
        };
        let outcomes = run_probes(&labels, &settings, |label, _| async move {
            if label == "a" {
                Err("the probe failed".to_string())
            } else {
                Ok(label)
            }
        })
        .await;
        assert!(!outcomes[0].succeeded());
        assert!(outcomes[1].succeeded());
    }

    #[tokio::test]
    async fn the_number_of_probes_is_bounded() {
        let dir = tempdir().unwrap();
        let labels: Vec<String> = (0..10).map(|index| format!("p{index}")).collect();
        let settings = ParallelSettings {
            max_concurrency: 2,
            workspace_root: dir.path().to_path_buf(),
            max_probes: 3,
        };
        let outcomes = run_probes(&labels, &settings, |label, _| async move { Ok(label) }).await;
        assert_eq!(outcomes.len(), 3);
    }
}
