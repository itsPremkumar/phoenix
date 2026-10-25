//! Task discovery for the three benchmarks the upstream method ships adapters for.
//!
//! The upstream bundles no task lists: they live in three separate dataset repositories,
//! each with its own layout and its own licence. What is portable -- and what this module
//! carries -- is the **discovery**: how a task id and its domain are derived from each
//! dataset's layout, and how a train/test split is applied.
//!
//! The *runners* -- the code that executes a task and extracts its deliverable -- live in
//! those same third-party repositories, and they are not copied here. An adapter that
//! implements [`BenchmarkAdapter`](crate::spec::BenchmarkAdapter) can use this discovery and
//! supply its own execution.

use std::collections::BTreeMap;
use std::path::Path;

use crate::error::{HarnessError, Result};

/// The benchmarks the discovery understands.
pub const BENCHMARKS: &[&str] = &["jb", "lab", "wb"];

/// The WorkBuddy subsets.
pub const WB_SUBSETS: &[&str] = &["office", "web", "code"];

/// The task ids of one benchmark, mapped to their domain.
///
/// The order is the sorted order, so the library state is reproducible.
pub fn discover(
    bench: &str,
    subset: Option<&str>,
    roots: &DatasetRoots,
) -> Result<BTreeMap<String, String>> {
    match bench {
        "jb" => discover_jobbench(roots.jobbench.clone()),
        "lab" => discover_lab(roots.lab.clone()),
        "wb" => {
            let subset = subset.ok_or_else(|| {
                HarnessError::Config(
                    "the workbuddy benchmark needs a subset: office | web | code".to_string(),
                )
            })?;
            if !WB_SUBSETS.contains(&subset) {
                return Err(HarnessError::Config(format!(
                    "unknown workbuddy subset {subset:?}; expected one of {WB_SUBSETS:?}"
                )));
            }
            discover_workbuddy(roots.workbuddy.clone(), subset)
        }
        other => Err(HarnessError::Config(format!(
            "unknown benchmark {other:?}; expected one of {BENCHMARKS:?}"
        ))),
    }
}

/// Where each dataset lives.
#[derive(Debug, Clone, Default)]
pub struct DatasetRoots {
    /// The JobBench dataset root: the `dataset/main` directory.
    pub jobbench: std::path::PathBuf,
    /// The LAB dataset root: the `tasks` directory.
    pub lab: std::path::PathBuf,
    /// The WorkBuddy dataset root: the repository root.
    pub workbuddy: std::path::PathBuf,
}

/// Discover the JobBench tasks.
///
/// A task is a `*/*/task_folder/TASK_INSTRUCTIONS.txt` under the dataset root. The task id is
/// the path from the root, and the domain is its first segment.
pub fn discover_jobbench(root: std::path::PathBuf) -> Result<BTreeMap<String, String>> {
    let mut tasks = BTreeMap::new();
    if !root.is_dir() {
        return Err(HarnessError::Config(format!(
            "the JobBench dataset is not at {}",
            root.display()
        )));
    }
    for entry in glob_files(&root, "*/*/task_folder/TASK_INSTRUCTIONS.txt") {
        let Ok(rel) = entry.strip_prefix(&root) else {
            continue;
        };
        let parts: Vec<String> = rel
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        // The task id is the directory above `task_folder`.
        if parts.len() < 3 {
            continue;
        }
        let id = parts[..parts.len() - 2].join("/");
        let domain = parts[0].clone();
        tasks.insert(id, domain);
    }
    if tasks.is_empty() {
        return Err(HarnessError::Config(format!(
            "no JobBench tasks found at {}",
            root.display()
        )));
    }
    Ok(tasks)
}

/// Discover the LAB tasks.
///
/// A task is a `*/*/task.json` under the tasks root. The task id is the directory above the
/// file, and the domain is its first segment.
pub fn discover_lab(root: std::path::PathBuf) -> Result<BTreeMap<String, String>> {
    let mut tasks = BTreeMap::new();
    if !root.is_dir() {
        return Err(HarnessError::Config(format!(
            "the LAB dataset is not at {}",
            root.display()
        )));
    }
    for entry in glob_files(&root, "*/*/task.json") {
        let Ok(rel) = entry.strip_prefix(&root) else {
            continue;
        };
        let parts: Vec<String> = rel
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        if parts.len() < 2 {
            continue;
        }
        let id = parts[..parts.len() - 1].join("/");
        let domain = parts[0].clone();
        tasks.insert(id, domain);
    }
    if tasks.is_empty() {
        return Err(HarnessError::Config(format!(
            "no LAB tasks found at {}",
            root.display()
        )));
    }
    Ok(tasks)
}

/// Discover the WorkBuddy tasks.
///
/// A task is a `*/task.toml` under the subset's tasks directory, and it must carry its
/// instructions. The domain is the task's `category` -- or its `role` for the code subset.
pub fn discover_workbuddy(
    root: std::path::PathBuf,
    subset: &str,
) -> Result<BTreeMap<String, String>> {
    let tasks_root = root
        .join("datasets")
        .join(format!("wb-bench-{subset}-v1.0"))
        .join("tasks");
    if !tasks_root.is_dir() {
        return Err(HarnessError::Config(format!(
            "the WorkBuddy {subset} tasks are not at {}",
            tasks_root.display()
        )));
    }
    let field = if subset == "code" { "role" } else { "category" };
    let mut tasks = BTreeMap::new();
    for entry in glob_files(&tasks_root, "*/task.toml") {
        let Some(dir) = entry.parent() else { continue };
        let Ok(body) = std::fs::read_to_string(&entry) else {
            continue;
        };
        let Some(domain) = toml_metadata_field(&body, field) else {
            return Err(HarnessError::Config(format!(
                "{}: metadata.{field} must be a nonempty string",
                entry.display()
            )));
        };
        let instructions = dir.join("instruction.md");
        if !instructions.is_file() {
            return Err(HarnessError::Config(format!(
                "missing task instructions: {}",
                instructions.display()
            )));
        }
        let name = dir
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        tasks.insert(name, domain.trim().to_string());
    }
    if tasks.is_empty() {
        return Err(HarnessError::Config(format!(
            "no WorkBuddy {subset} tasks found at {}",
            tasks_root.display()
        )));
    }
    Ok(tasks)
}

/// Read one field out of a TOML document's `[metadata]` table.
///
/// A small reader rather than a TOML dependency: the file is read for one string, and the
/// upstream's contract is that the field is a nonempty string.
fn toml_metadata_field(body: &str, field: &str) -> Option<String> {
    let mut in_metadata = false;
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_metadata = line == "[metadata]";
            continue;
        }
        if !in_metadata {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != field {
            continue;
        }
        let value = value
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .to_string();
        if value.is_empty() {
            return None;
        }
        return Some(value);
    }
    None
}

/// The task set of a benchmark, ready to run.
///
/// The discovery gives the ids and the domains; this reads each task's instructions and
/// points at its source material, so a discovered benchmark can be handed straight to the
/// file-based adapter and run.
pub fn to_task_set(
    bench: &str,
    subset: Option<&str>,
    roots: &DatasetRoots,
) -> Result<crate::benchmark::FileTaskSet> {
    let discovered = discover(bench, subset, roots)?;
    let mut tasks = Vec::new();
    for (task_id, domain) in &discovered {
        let (prompt, source) = read_task(bench, subset, roots, task_id)?;
        tasks.push(crate::benchmark::FileTask {
            id: task_id.clone(),
            domain: domain.clone(),
            prompt,
            source,
            criteria: Vec::new(),
        });
    }
    Ok(crate::benchmark::FileTaskSet { tasks })
}

/// Read one task's instructions and its source material.
fn read_task(
    bench: &str,
    subset: Option<&str>,
    roots: &DatasetRoots,
    task_id: &str,
) -> Result<(String, Option<std::path::PathBuf>)> {
    match bench {
        "jb" => {
            let dir = roots.jobbench.join(task_id).join("task_folder");
            let instructions = dir.join("TASK_INSTRUCTIONS.txt");
            let prompt = std::fs::read_to_string(&instructions).map_err(|error| {
                HarnessError::Config(format!(
                    "could not read the JobBench instructions {}: {error}",
                    instructions.display()
                ))
            })?;
            Ok((prompt, Some(dir)))
        }
        "lab" => {
            let dir = roots.lab.join(task_id);
            let task_json = dir.join("task.json");
            let body = std::fs::read_to_string(&task_json).map_err(|error| {
                HarnessError::Config(format!(
                    "could not read the LAB task {}: {error}",
                    task_json.display()
                ))
            })?;
            let document: serde_json::Value = serde_json::from_str(&body).map_err(|error| {
                HarnessError::Config(format!("{}: {error}", task_json.display()))
            })?;
            let prompt = document
                .get("prompt")
                .or_else(|| document.get("instruction"))
                .or_else(|| document.get("instructions"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| body.clone());
            Ok((prompt, Some(dir)))
        }
        "wb" => {
            let subset = subset.ok_or_else(|| {
                HarnessError::Config(
                    "the workbuddy benchmark needs a subset: office | web | code".to_string(),
                )
            })?;
            let dir = roots
                .workbuddy
                .join("datasets")
                .join(format!("wb-bench-{subset}-v1.0"))
                .join("tasks")
                .join(task_id);
            let instructions = dir.join("instruction.md");
            let prompt = std::fs::read_to_string(&instructions).map_err(|error| {
                HarnessError::Config(format!(
                    "could not read the WorkBuddy instructions {}: {error}",
                    instructions.display()
                ))
            })?;
            Ok((prompt, Some(dir)))
        }
        other => Err(HarnessError::Config(format!(
            "unknown benchmark {other:?}; expected one of {BENCHMARKS:?}"
        ))),
    }
}

/// Apply a train/test split to a discovered task set.
///
/// With no split file, only `all` is available: a split the caller has not provided is not
/// invented. A split file is a JSON object with a `benchmark` key and a `train` and a `test`
/// list; the two halves must not overlap, and every id must exist in the dataset.
pub fn select(
    tasks: &BTreeMap<String, String>,
    split: &str,
    path: Option<&Path>,
    benchmark: &str,
) -> Result<Vec<String>> {
    if !matches!(split, "all" | "train" | "test") {
        return Err(HarnessError::Config(format!(
            "unknown split {split:?}; use all, train, or test"
        )));
    }
    let Some(path) = path else {
        if split != "all" {
            return Err(HarnessError::Config(
                "a train/test split needs a split file; use --split all".to_string(),
            ));
        }
        return Ok(tasks.keys().cloned().collect());
    };
    let body = std::fs::read_to_string(path).map_err(|error| {
        HarnessError::Config(format!(
            "could not read the split file {}: {error}",
            path.display()
        ))
    })?;
    let document: serde_json::Value = serde_json::from_str(&body)
        .map_err(|error| HarnessError::Config(format!("{}: {error}", path.display())))?;
    if document
        .get("benchmark")
        .and_then(serde_json::Value::as_str)
        != Some(benchmark)
    {
        return Err(HarnessError::Config(format!(
            "{}: expected a split for {benchmark}",
            path.display()
        )));
    }
    let mut halves: Vec<std::collections::BTreeSet<String>> = Vec::new();
    for name in ["train", "test"] {
        let Some(list) = document.get(name).and_then(serde_json::Value::as_array) else {
            return Err(HarnessError::Config(format!(
                "{}: {name} must be a list of task IDs",
                path.display()
            )));
        };
        let mut set = std::collections::BTreeSet::new();
        for value in list {
            let Some(id) = value.as_str() else {
                return Err(HarnessError::Config(format!(
                    "{}: {name} must be a list of task IDs",
                    path.display()
                )));
            };
            if !set.insert(id.to_string()) {
                return Err(HarnessError::Config(format!(
                    "{}: duplicate task IDs in {name}",
                    path.display()
                )));
            }
        }
        halves.push(set);
    }
    if halves[0].intersection(&halves[1]).next().is_some() {
        return Err(HarnessError::Config(format!(
            "{}: train and test overlap",
            path.display()
        )));
    }
    let unknown: Vec<String> = halves[0]
        .union(&halves[1])
        .filter(|id| !tasks.contains_key(*id))
        .take(5)
        .cloned()
        .collect();
    if !unknown.is_empty() {
        return Err(HarnessError::Config(format!(
            "{}: task IDs absent from the dataset: {unknown:?}",
            path.display()
        )));
    }
    if split == "all" {
        let mut all: Vec<String> = halves[0].union(&halves[1]).cloned().collect();
        all.sort();
        Ok(all)
    } else {
        let mut chosen: Vec<String> = halves[if split == "train" { 0 } else { 1 }]
            .iter()
            .cloned()
            .collect();
        chosen.sort();
        Ok(chosen)
    }
}

/// The files under a root whose relative path matches a glob.
fn glob_files(root: &Path, pattern: &str) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    for entry in walkdir::WalkDir::new(root).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(root) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if crate::context::glob_matches(&rel, pattern) {
            found.push(entry.path().to_path_buf());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jobbench_tasks_are_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("dataset").join("main");
        let task = root.join("office").join("writer").join("task_folder");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("TASK_INSTRUCTIONS.txt"), "do the thing").unwrap();
        let tasks = discover_jobbench(root).unwrap();
        assert_eq!(
            tasks.get("office/writer").map(String::as_str),
            Some("office")
        );
    }

    #[test]
    fn the_lab_tasks_are_discovered() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tasks");
        let task = root.join("practice").join("case-1");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("task.json"), "{}").unwrap();
        let tasks = discover_lab(root).unwrap();
        assert_eq!(
            tasks.get("practice/case-1").map(String::as_str),
            Some("practice")
        );
    }

    #[test]
    fn the_workbuddy_tasks_need_their_category_and_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let tasks_root = dir
            .path()
            .join("datasets")
            .join("wb-bench-office-v1.0")
            .join("tasks")
            .join("case-1");
        std::fs::create_dir_all(&tasks_root).unwrap();
        std::fs::write(
            tasks_root.join("task.toml"),
            "[metadata]\ncategory = \"writer\"\n",
        )
        .unwrap();
        // The instructions are missing, so the task is refused.
        assert!(discover_workbuddy(dir.path().to_path_buf(), "office").is_err());
        std::fs::write(tasks_root.join("instruction.md"), "do the thing").unwrap();
        let tasks = discover_workbuddy(dir.path().to_path_buf(), "office").unwrap();
        assert_eq!(tasks.get("case-1").map(String::as_str), Some("writer"));
    }

    #[test]
    fn a_split_is_applied_and_checked() {
        let mut tasks = BTreeMap::new();
        tasks.insert("a/1".to_string(), "a".to_string());
        tasks.insert("a/2".to_string(), "a".to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.json");
        std::fs::write(
            &path,
            r#"{"benchmark":"jb","train":["a/1"],"test":["a/2"]}"#,
        )
        .unwrap();
        assert_eq!(
            select(&tasks, "train", Some(&path), "jb").unwrap(),
            vec!["a/1".to_string()]
        );
        assert_eq!(
            select(&tasks, "all", Some(&path), "jb").unwrap(),
            vec!["a/1".to_string(), "a/2".to_string()]
        );
        // The wrong benchmark is refused.
        assert!(select(&tasks, "all", Some(&path), "lab").is_err());
        // An unknown split without a file is refused.
        assert!(select(&tasks, "train", None, "jb").is_err());
    }

    #[test]
    fn an_overlapping_split_is_refused() {
        let mut tasks = BTreeMap::new();
        tasks.insert("a/1".to_string(), "a".to_string());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.json");
        std::fs::write(
            &path,
            r#"{"benchmark":"jb","train":["a/1"],"test":["a/1"]}"#,
        )
        .unwrap();
        assert!(select(&tasks, "all", Some(&path), "jb").is_err());
    }

    #[test]
    fn an_unknown_benchmark_is_refused() {
        let roots = DatasetRoots::default();
        assert!(discover("nope", None, &roots).is_err());
    }

    #[test]
    fn a_discovered_benchmark_becomes_a_runnable_task_set() {
        let dir = tempfile::tempdir().unwrap();
        let roots = DatasetRoots {
            jobbench: dir.path().join("jb").join("dataset").join("main"),
            lab: dir.path().join("lab").join("tasks"),
            workbuddy: dir.path().join("wb"),
        };
        let task = roots
            .jobbench
            .join("office")
            .join("writer")
            .join("task_folder");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(task.join("TASK_INSTRUCTIONS.txt"), "review the contract").unwrap();

        let set = to_task_set("jb", None, &roots).unwrap();
        assert_eq!(set.tasks.len(), 1);
        assert_eq!(set.tasks[0].id, "office/writer");
        assert_eq!(set.tasks[0].domain, "office");
        assert_eq!(set.tasks[0].prompt, "review the contract");
        assert!(set.tasks[0].source.is_some());
    }

    #[test]
    fn a_lab_task_becomes_a_runnable_task_set() {
        let dir = tempfile::tempdir().unwrap();
        let roots = DatasetRoots {
            jobbench: dir.path().join("jb"),
            lab: dir.path().join("lab").join("tasks"),
            workbuddy: dir.path().join("wb"),
        };
        let task = roots.lab.join("practice").join("case-1");
        std::fs::create_dir_all(&task).unwrap();
        std::fs::write(
            task.join("task.json"),
            r#"{"prompt":"write the memo","other":"ignored"}"#,
        )
        .unwrap();
        let set = to_task_set("lab", None, &roots).unwrap();
        assert_eq!(set.tasks.len(), 1);
        assert_eq!(set.tasks[0].prompt, "write the memo");
    }
}
