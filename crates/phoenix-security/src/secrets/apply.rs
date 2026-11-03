//! Applying a plan: snapshot, write, roll back on failure, scrub the source.
//!
//! The order matters. Every target is validated and every reference is resolved *before* the
//! first write. Then the targets that will change are snapshotted. Only then is anything
//! written. If a later write fails, the snapshots are restored, so a failed migration leaves
//! the machine exactly as it was.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::secrets::plan::{Plan, PlanTarget, TargetType};

/// Errors raised while applying a plan.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretPlanError {
    #[error("the plan is invalid: {0}")]
    Invalid(String),
    #[error("the credential store could not be read: {0}")]
    Store(String),
    #[error("`{0}` could not be written: {1}")]
    Write(String, String),
    #[error("the plan failed and the machine was restored: {0}")]
    RolledBack(String),
}

/// What happened to one target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// The target was written.
    Written,
    /// The target already held the value, so nothing changed.
    Unchanged,
    /// The target was skipped.
    Skipped(String),
}

/// The report of an applied plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// What happened to each target, in plan order.
    pub outcomes: Vec<ApplyOutcome>,
    /// The files that were snapshotted, and therefore can be restored.
    pub restored: Vec<PathBuf>,
    /// The source files that were scrubbed.
    pub scrubbed: Vec<PathBuf>,
    /// Whether the plan was a dry run.
    pub dry_run: bool,
}

impl ApplyReport {
    /// How many targets were written.
    pub fn written(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| matches!(outcome, ApplyOutcome::Written))
            .count()
    }
}

/// A snapshot of one file, taken before it is changed.
struct Snapshot {
    path: PathBuf,
    /// The file's contents before the change, or `None` when the file did not exist.
    contents: Option<String>,
}

/// Apply a plan.
///
/// With `dry_run` the plan is validated and the report describes what *would* change, but
/// nothing is written. With `scrub` the plaintext is removed from the file the credential
/// came from, so the credential exists in one place after the migration.
pub fn apply(
    plan: &Plan,
    store_path: &std::path::Path,
    dry_run: bool,
    scrub: bool,
) -> Result<ApplyReport, SecretPlanError> {
    plan.validate()
        .map_err(|error| SecretPlanError::Invalid(error.to_string()))?;

    let mut outcomes = Vec::with_capacity(plan.targets.len());
    let mut snapshots: Vec<Snapshot> = Vec::new();
    let mut scrubbed: Vec<PathBuf> = Vec::new();

    // Resolve every reference up front. A plan that cannot be resolved writes nothing.
    let mut resolved: Vec<(usize, String)> = Vec::with_capacity(plan.targets.len());
    for (index, target) in plan.targets.iter().enumerate() {
        let value = target
            .reference
            .resolve()
            .map_err(|error| SecretPlanError::Invalid(error.to_string()))?;
        resolved.push((index, value));
    }

    // The credential store is read once.
    let store = read_store(store_path)?;
    let mut store_value = store;

    // The dotenv files are read once, grouped by file.
    let mut dotenvs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for target in plan.dotenv_targets() {
        let file = target.file.clone().unwrap_or_default();
        let name = target.segments()[1].clone();
        let entry = dotenvs.entry(file.clone()).or_default();
        if entry.is_empty() {
            // The file's existing entries are preserved, so writing one key does not drop
            // the others.
            for (key, value) in read_dotenv(std::path::Path::new(&file)) {
                entry.insert(key, value);
            }
        }
    }

    if dry_run {
        for (index, target) in plan.targets.iter().enumerate() {
            let value = &resolved[index].1;
            let unchanged = match target.target_type {
                TargetType::AuthStoreApiKey => {
                    let provider = provider_of(target);
                    store_value
                        .get("providers")
                        .and_then(Value::as_object)
                        .and_then(|providers| providers.get(&provider))
                        .and_then(Value::as_str)
                        == Some(value.as_str())
                }
                TargetType::DotenvValue => {
                    let name = target.segments()[1].clone();
                    let file = target.file.clone().unwrap_or_default();
                    dotenvs
                        .get(&file)
                        .and_then(|entries| entries.get(&name))
                        .map(|current| current == value)
                        .unwrap_or(false)
                }
            };
            outcomes.push(if unchanged {
                ApplyOutcome::Unchanged
            } else {
                ApplyOutcome::Written
            });
        }
        return Ok(ApplyReport {
            outcomes,
            restored: Vec::new(),
            scrubbed: Vec::new(),
            dry_run: true,
        });
    }

    // Snapshot everything that will change before the first write.
    for target in &plan.targets {
        match target.target_type {
            TargetType::AuthStoreApiKey => {
                if !snapshots.iter().any(|snapshot| snapshot.path == store_path) {
                    snapshots.push(Snapshot {
                        path: store_path.to_path_buf(),
                        contents: std::fs::read_to_string(store_path).ok(),
                    });
                }
            }
            TargetType::DotenvValue => {
                let file = target.file.clone().unwrap_or_default();
                let path = PathBuf::from(&file);
                if !snapshots.iter().any(|snapshot| snapshot.path == path) {
                    snapshots.push(Snapshot {
                        path,
                        contents: std::fs::read_to_string(&file).ok(),
                    });
                }
            }
        }
    }

    // Write.
    for (index, target) in plan.targets.iter().enumerate() {
        let value = &resolved[index].1;
        let outcome = match target.target_type {
            TargetType::AuthStoreApiKey => {
                let provider = provider_of(target);
                let changed = set_store_value(&mut store_value, &provider, value);
                changed
            }
            TargetType::DotenvValue => {
                let name = target.segments()[1].clone();
                let file = target.file.clone().unwrap_or_default();
                let entries = dotenvs.entry(file).or_default();
                let changed = entries
                    .get(&name)
                    .map(|current| current != value)
                    .unwrap_or(true);
                entries.insert(name, value.clone());
                changed
            }
        };
        outcomes.push(if outcome {
            ApplyOutcome::Written
        } else {
            ApplyOutcome::Unchanged
        });
    }

    // Write the credential store.
    if let Some(snapshot) = snapshots
        .iter()
        .find(|snapshot| snapshot.path == store_path)
    {
        if let Some(previous) = &snapshot.contents {
            if std::fs::read_to_string(store_path).ok().as_ref() != Some(previous) {
                // The store is written below with the new value.
            }
        }
    }
    if let Err(error) = write_store(store_path, &store_value) {
        restore(&snapshots);
        return Err(SecretPlanError::RolledBack(error.to_string()));
    }

    // Write the dotenv files.
    for (file, entries) in &dotenvs {
        let path = PathBuf::from(file);
        let contents = render_dotenv(entries);
        if let Err(error) = write_file(&path, &contents) {
            restore(&snapshots);
            return Err(SecretPlanError::RolledBack(error.to_string()));
        }
    }

    // Scrub the plaintext from the source file, when asked.
    if scrub {
        for target in plan.dotenv_targets() {
            let path = PathBuf::from(target.file.clone().unwrap_or_default());
            if !path.exists() {
                continue;
            }
            let name = &target.segments()[1];
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            let mut kept: Vec<String> = Vec::new();
            let mut removed = false;
            for line in contents.lines() {
                let key = line.split('=').next().unwrap_or("").trim();
                if key == name {
                    removed = true;
                    continue;
                }
                kept.push(line.to_string());
            }
            if removed {
                if let Err(error) = write_file(&path, &kept.join("\n")) {
                    restore(&snapshots);
                    return Err(SecretPlanError::RolledBack(error.to_string()));
                }
                if !scrubbed.contains(&path) {
                    scrubbed.push(path);
                }
            }
        }
    }

    Ok(ApplyReport {
        outcomes,
        restored: snapshots
            .iter()
            .map(|snapshot| snapshot.path.clone())
            .collect(),
        scrubbed,
        dry_run: false,
    })
}

/// The provider a credential-store target names.
fn provider_of(target: &PlanTarget) -> String {
    target
        .provider_id
        .clone()
        .unwrap_or_else(|| target.segments().get(1).cloned().unwrap_or_default())
}

fn read_store(path: &std::path::Path) -> Result<Value, SecretPlanError> {
    let value = match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| json!({"providers": {}})),
        Err(_) => json!({"providers": {}}),
    };
    if !value.is_object() {
        return Err(SecretPlanError::Store(
            "the credential store is not a JSON object".into(),
        ));
    }
    Ok(value)
}

fn set_store_value(store: &mut Value, provider: &str, value: &str) -> bool {
    let Some(root) = store.as_object_mut() else {
        return false;
    };
    let providers = root
        .entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut();
    let Some(providers) = providers else {
        return false;
    };
    let changed = providers
        .get(provider)
        .and_then(Value::as_str)
        .map(|current| current != value)
        .unwrap_or(true);
    providers.insert(provider.to_string(), Value::String(value.to_string()));
    changed
}

fn write_store(path: &std::path::Path, store: &Value) -> Result<(), SecretPlanError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| {
                SecretPlanError::Write(parent.display().to_string(), error.to_string())
            })?;
        }
    }
    let serialized = serde_json::to_string_pretty(store)
        .map_err(|error| SecretPlanError::Store(error.to_string()))?;
    write_file(path, &serialized)
}

fn write_file(path: &std::path::Path, contents: &str) -> Result<(), SecretPlanError> {
    std::fs::write(path, contents)
        .map_err(|error| SecretPlanError::Write(path.display().to_string(), error.to_string()))
}

/// Read a dotenv file into its entries.
fn read_dotenv(path: &std::path::Path) -> BTreeMap<String, String> {
    let mut entries = BTreeMap::new();
    let Ok(contents) = std::fs::read_to_string(path) else {
        return entries;
    };
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        entries.insert(
            key.trim().to_string(),
            value
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_string(),
        );
    }
    entries
}

fn render_dotenv(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (key, value) in entries {
        out.push_str(key);
        out.push('=');
        out.push_str(value);
        out.push('\n');
    }
    out
}

/// Restore the snapshots, so a failed plan leaves the machine as it was.
fn restore(snapshots: &[Snapshot]) {
    for snapshot in snapshots {
        match &snapshot.contents {
            Some(contents) => {
                let _ = std::fs::write(&snapshot.path, contents);
            }
            None => {
                let _ = std::fs::remove_file(&snapshot.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::plan::{Plan, PlanTarget, SecretRef, TargetType};
    use tempfile::tempdir;

    fn auth_target(provider: &str, value: &str) -> PlanTarget {
        PlanTarget {
            target_type: TargetType::AuthStoreApiKey,
            path: format!("providers.{provider}"),
            path_segments: Some(vec!["providers".into(), provider.into()]),
            provider_id: Some(provider.into()),
            file: None,
            reference: SecretRef::inline(value),
        }
    }

    fn dotenv_target(file: &str, name: &str, value: &str) -> PlanTarget {
        PlanTarget {
            target_type: TargetType::DotenvValue,
            path: format!("dotenv.{name}"),
            path_segments: Some(vec!["dotenv".into(), name.into()]),
            provider_id: None,
            file: Some(file.into()),
            reference: SecretRef::inline(value),
        }
    }

    #[tokio::test]
    async fn a_dry_run_writes_nothing() {
        let dir = tempdir().unwrap();
        let store = dir.path().join("auth.json");
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![auth_target("openai", "sk-test")],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        let report = apply(&plan, &store, true, false).unwrap();
        assert!(report.dry_run);
        assert_eq!(report.written(), 1);
        assert!(!store.exists());
    }

    #[tokio::test]
    async fn a_plan_writes_the_credential_store() {
        let dir = tempdir().unwrap();
        let store = dir.path().join("auth.json");
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![auth_target("openai", "sk-test")],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        let report = apply(&plan, &store, false, false).unwrap();
        assert_eq!(report.written(), 1);
        let written = std::fs::read_to_string(&store).unwrap();
        assert!(written.contains("sk-test"));
    }

    #[tokio::test]
    async fn an_unchanged_target_is_reported_as_unchanged() {
        let dir = tempdir().unwrap();
        let store = dir.path().join("auth.json");
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![auth_target("openai", "sk-test")],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        apply(&plan, &store, false, false).unwrap();
        let report = apply(&plan, &store, false, false).unwrap();
        assert_eq!(report.written(), 0);
        assert_eq!(report.outcomes.len(), 1);
    }

    #[tokio::test]
    async fn an_invalid_plan_writes_nothing() {
        let dir = tempdir().unwrap();
        let store = dir.path().join("auth.json");
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![auth_target("__proto__", "sk-test")],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        assert!(apply(&plan, &store, false, false).is_err());
        assert!(!store.exists());
    }

    #[tokio::test]
    async fn a_dotenv_target_is_written_and_scrubbed() {
        let dir = tempdir().unwrap();
        let store = dir.path().join("auth.json");
        let dotenv = dir.path().join(".env");
        std::fs::write(&dotenv, "OPENAI_API_KEY=sk-plaintext\nOTHER=keep\n").unwrap();
        let plan = Plan {
            version: 1,
            protocol_version: 1,
            targets: vec![dotenv_target(
                dotenv.display().to_string().as_str(),
                "OPENAI_API_KEY",
                "sk-migrated",
            )],
            provider_upserts: BTreeMap::new(),
            provider_deletes: Vec::new(),
        };
        let report = apply(&plan, &store, false, true).unwrap();
        assert_eq!(report.written(), 1);
        assert_eq!(report.scrubbed.len(), 1);
        let contents = std::fs::read_to_string(&dotenv).unwrap();
        assert!(!contents.contains("sk-plaintext"));
        assert!(contents.contains("OTHER=keep"));
    }
}
