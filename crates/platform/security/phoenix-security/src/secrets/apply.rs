use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::secrets::plan::{Plan, PlanTarget, TargetType};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    Written,
    Unchanged,
    Skipped(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub outcomes: Vec<ApplyOutcome>,
    pub restored: Vec<PathBuf>,
    pub scrubbed: Vec<PathBuf>,
    pub dry_run: bool,
}

impl ApplyReport {
    #[must_use]
    pub fn written(&self) -> usize {
        self.outcomes
            .iter()
            .filter(|outcome| matches!(outcome, ApplyOutcome::Written))
            .count()
    }
}

struct Snapshot {
    path: PathBuf,
    contents: Option<String>,
}

/// Apply a validated plan to the credential store and dotenv files.
///
/// # Errors
///
/// Returns [`SecretPlanError::Invalid`] when the plan or a reference is
/// invalid, [`SecretPlanError::Store`] when the store cannot be read or
/// serialized, and [`SecretPlanError::Write`] / [`SecretPlanError::RolledBack`]
/// when a write fails (the machine is restored first when it does).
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

    let resolved = resolve_targets(plan)?;

    let mut store_value = read_store(store_path)?;

    let mut dotenvs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for target in plan.dotenv_targets() {
        let file = target.file.clone().unwrap_or_default();
        let entry = dotenvs.entry(file.clone()).or_default();
        if entry.is_empty() {
            for (key, value) in read_dotenv(std::path::Path::new(&file)) {
                entry.insert(key, value);
            }
        }
    }

    if dry_run {
        return dry_run_report(plan, &resolved, &store_value, &dotenvs);
    }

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

    for (target, value) in plan.targets.iter().zip(&resolved) {
        let outcome = match target.target_type {
            TargetType::AuthStoreApiKey => {
                let provider = provider_of(target);
                set_store_value(&mut store_value, &provider, value)
            }
            TargetType::DotenvValue => {
                let name = dotenv_entry_name(target)?;
                let file = target.file.clone().unwrap_or_default();
                let entries = dotenvs.entry(file).or_default();
                let changed = entries.get(&name).is_none_or(|current| current != value);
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

    if let Err(error) = write_store(store_path, &store_value) {
        restore(&snapshots);
        return Err(SecretPlanError::RolledBack(error.to_string()));
    }

    for (file, entries) in &dotenvs {
        let path = PathBuf::from(file);
        let contents = render_dotenv(entries);
        if let Err(error) = write_file(&path, &contents) {
            restore(&snapshots);
            return Err(SecretPlanError::RolledBack(error.to_string()));
        }
    }

    if scrub {
        for target in plan.dotenv_targets() {
            let path = PathBuf::from(target.file.clone().unwrap_or_default());
            if !path.exists() {
                continue;
            }
            let name = dotenv_entry_name(target)?;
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

fn resolve_targets(plan: &Plan) -> Result<Vec<String>, SecretPlanError> {
    let mut resolved = Vec::with_capacity(plan.targets.len());
    for target in &plan.targets {
        let value = target
            .reference
            .resolve()
            .map_err(|error| SecretPlanError::Invalid(error.to_string()))?;
        resolved.push(value);
    }
    Ok(resolved)
}

fn dotenv_entry_name(target: &PlanTarget) -> Result<String, SecretPlanError> {
    target.segments().get(1).cloned().ok_or_else(|| {
        SecretPlanError::Invalid(format!("target `{}` has no value segment", target.path))
    })
}

fn dry_run_report(
    plan: &Plan,
    resolved: &[String],
    store_value: &Value,
    dotenvs: &BTreeMap<String, BTreeMap<String, String>>,
) -> Result<ApplyReport, SecretPlanError> {
    let mut outcomes = Vec::with_capacity(plan.targets.len());
    for (target, value) in plan.targets.iter().zip(resolved) {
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
                let name = dotenv_entry_name(target)?;
                let file = target.file.clone().unwrap_or_default();
                dotenvs
                    .get(&file)
                    .and_then(|entries| entries.get(&name))
                    .is_some_and(|current| current == value)
            }
        };
        outcomes.push(if unchanged {
            ApplyOutcome::Unchanged
        } else {
            ApplyOutcome::Written
        });
    }
    Ok(ApplyReport {
        outcomes,
        restored: Vec::new(),
        scrubbed: Vec::new(),
        dry_run: true,
    })
}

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
        .is_none_or(|current| current != value);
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

fn restore(snapshots: &[Snapshot]) {
    for snapshot in snapshots {
        let restored = match &snapshot.contents {
            Some(contents) => std::fs::write(&snapshot.path, contents),
            None => std::fs::remove_file(&snapshot.path),
        };
        if let Err(error) = restored {
            tracing::warn!(
                path = %snapshot.path.display(),
                %error,
                "could not restore a credential file after a failed plan"
            );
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
