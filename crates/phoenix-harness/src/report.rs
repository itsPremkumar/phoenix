//! Namespacing, the seeded stream order, and the drivers: one task, one domain, a sweep.
//!
//! The scheme is `<bench>-<substrate>-<mode><k>[-s<seed>][-<tag>]`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::library::Library;
use crate::proposer::Proposer;
use crate::recursion::{self, RunIdOf};
use crate::selection;
use crate::spec::{BenchmarkAdapter, RunView};
use crate::tree;

/// The two recursion modes.
pub const MODES: &[&str] = &["agg", "seq"];

/// The on-disk token for a mode name.
pub fn mode_token(name: &str) -> Result<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "agg" | "parallel" => Ok("agg"),
        "seq" | "sequential" => Ok("seq"),
        other => Err(HarnessError::Config(format!(
            "unknown mode {other:?}; expected parallel | sequential (or the on-disk tokens {MODES:?})"
        ))),
    }
}

/// The human name of a mode.
pub fn mode_name(mode: &str) -> String {
    match mode {
        "agg" => "parallel".to_string(),
        "seq" => "sequential".to_string(),
        other => other.to_string(),
    }
}

/// Every name for one `(benchmark, substrate, mode, k, seed, tag)` setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Namespace {
    /// The benchmark.
    pub benchmark: String,
    /// The substrate.
    pub substrate: String,
    /// The recursion mode.
    pub mode: String,
    /// The width or the depth.
    pub k: usize,
    /// The seed, when one was given.
    pub seed: Option<i64>,
    /// The tag, when one was given.
    pub tag: String,
}

impl Namespace {
    /// The namespace string.
    pub fn as_namespace(&self) -> String {
        let mut out = format!(
            "{}-{}-{}{}",
            self.benchmark, self.substrate, self.mode, self.k
        );
        if let Some(seed) = self.seed {
            out.push_str(&format!("-s{seed}"));
        }
        if !self.tag.is_empty() {
            out.push_str(&format!("-{}", self.tag));
        }
        out
    }

    /// The run id of one rollout.
    pub fn run_id(&self, task_id: &str, label: &str) -> String {
        format!("{}/{task_id}/{label}", self.as_namespace())
    }

    /// The working directory of one task under a mode.
    pub fn task_dir(&self, root: &Path, task_id: &str) -> PathBuf {
        root.join(self.as_namespace())
            .join(task_id.replace('/', "__"))
    }
}

impl std::fmt::Display for Namespace {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.as_namespace())
    }
}

/// The outcome of one task over every requested mode.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskResult {
    /// The task.
    pub task_id: String,
    /// The domain the task belongs to.
    pub domain: String,
    /// The width or the depth.
    pub k: usize,
    /// The seed.
    pub seed: Option<i64>,
    /// `running`, `ok`, `partial`, `skipped` or `base-failed`.
    pub status: String,
    /// The per-mode records.
    pub modes: BTreeMap<String, serde_json::Value>,
    /// The per-mode selections.
    pub selections: BTreeMap<String, serde_json::Value>,
    /// The base rollouts.
    pub base: Vec<serde_json::Value>,
    /// The errors.
    pub errors: Vec<String>,
}

impl TaskResult {
    /// The result as a record.
    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "task_id": self.task_id,
            "domain": self.domain,
            "k": self.k,
            "seed": self.seed,
            "status": self.status,
            "base": self.base,
            "modes": self.modes,
            "selections": self.selections,
            "errors": self.errors,
        })
    }
}

/// The resolved task stream, grouped by domain.
pub fn task_stream(
    adapter: &dyn BenchmarkAdapter,
    split: &str,
    seed: Option<i64>,
    only_domains: &[String],
    only_tasks: &[String],
    max_tasks: Option<usize>,
) -> Result<BTreeMap<String, Vec<String>>> {
    let mut by_domain: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for task in adapter.tasks(split) {
        by_domain
            .entry(adapter.domain_of(&task))
            .or_default()
            .push(task);
    }
    if !only_domains.is_empty() {
        let keep: Vec<&String> = only_domains.iter().collect();
        let missing: Vec<String> = keep
            .iter()
            .filter(|domain| !by_domain.contains_key(**domain))
            .map(|domain| (*domain).clone())
            .collect();
        if !missing.is_empty() {
            return Err(HarnessError::Config(format!(
                "only_domains names unknown domain(s) {missing:?}; split {split:?} has {:?}",
                by_domain.keys().collect::<Vec<_>>()
            )));
        }
        by_domain.retain(|domain, _| keep.contains(&domain));
    }
    if !only_tasks.is_empty() {
        let known: Vec<&String> = by_domain.values().flatten().collect();
        let missing: Vec<String> = only_tasks
            .iter()
            .filter(|task| !known.contains(task))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(HarnessError::Config(format!(
                "only_tasks names unknown task id(s) {missing:?} for split {split:?}"
            )));
        }
    }
    if let Some(max) = max_tasks {
        if max < 1 {
            return Err(HarnessError::Config(
                "max_tasks must be positive".to_string(),
            ));
        }
    }

    let order = stream_order(&by_domain, seed, adapter.reference_domain_order());
    let mut ordered: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (domain, task) in order {
        if !only_tasks.is_empty() && !only_tasks.contains(&task) {
            continue;
        }
        let entry = ordered.entry(domain).or_default();
        if let Some(max) = max_tasks {
            if entry.len() >= max {
                continue;
            }
        }
        entry.push(task);
    }
    Ok(ordered)
}

/// The full `(domain, task_id)` stream: the one constructor of continual-learning order.
///
/// A seed shuffles the domains and then the tasks of each domain. Each shuffle starts from the
/// sorted order, so the result depends only on `(seed, domain, task set)` -- never on which
/// other domains are present.
pub fn stream_order(
    tasks_by_domain: &BTreeMap<String, Vec<String>>,
    seed: Option<i64>,
    reference_domain_order: Option<Vec<String>>,
) -> Vec<(String, String)> {
    let mut domains: Vec<String> = tasks_by_domain.keys().cloned().collect();
    domains.sort();
    let ordered_domains: Vec<String> = match seed {
        None => match reference_domain_order {
            Some(reference) => reference
                .into_iter()
                .filter(|domain| tasks_by_domain.contains_key(domain))
                .collect(),
            None => {
                let mut by_count: Vec<String> = domains.clone();
                by_count.sort_by(|left, right| {
                    let left_len = tasks_by_domain[left].len();
                    let right_len = tasks_by_domain[right].len();
                    right_len.cmp(&left_len).then_with(|| left.cmp(right))
                });
                by_count
            }
        },
        Some(seed) => {
            let mut shuffled = domains.clone();
            shuffle_with_seed(&mut shuffled, &format!("{seed}:__domains__"));
            shuffled
        }
    };
    let mut out = Vec::new();
    for domain in ordered_domains {
        let Some(tasks) = tasks_by_domain.get(&domain) else {
            continue;
        };
        let mut sorted = tasks.clone();
        sorted.sort();
        if let Some(seed) = seed {
            shuffle_with_seed(&mut sorted, &format!("{seed}:{domain}"));
        }
        out.extend(sorted.into_iter().map(|task| (domain.clone(), task)));
    }
    out
}

/// A deterministic shuffle, seeded by a string.
fn shuffle_with_seed<T>(items: &mut [T], key: &str) {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(key.as_bytes());
    let mut state = u64::from_le_bytes(digest[..8].try_into().unwrap_or([0u8; 8])) | 1;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    for index in (1..items.len()).rev() {
        let other = (next() % (index as u64 + 1)) as usize;
        items.swap(index, other);
    }
}

/// Run one task: `k` shared reference executions, then every mode, then a blind selection per
/// mode.
///
/// `selector` is the channel that picks and reflects, when it differs from the one that
/// proposes. The reference method separates the two roles in its channel table; passing
/// `None` keeps one channel for both, which is the cheaper configuration.
#[allow(clippy::too_many_arguments)]
pub async fn run_task(
    task_id: &str,
    k: usize,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    selector: Option<Arc<dyn Proposer>>,
    runs_root: &Path,
    modes: &[&str],
    seed: Option<i64>,
    tag: &str,
    libraries: &mut BTreeMap<String, Library>,
    probes: usize,
    max_usd: Option<f64>,
) -> Result<TaskResult> {
    if k < 1 {
        return Err(HarnessError::Config(format!("k must be positive, got {k}")));
    }
    if modes.is_empty() {
        return Err(HarnessError::Config(
            "modes must contain at least one distinct recursion mode".to_string(),
        ));
    }
    let mut seen: Vec<&str> = Vec::new();
    for mode in modes {
        if seen.contains(mode) {
            return Err(HarnessError::Config(
                "modes must contain at least one distinct recursion mode".to_string(),
            ));
        }
        seen.push(mode);
    }

    let domain = adapter.domain_of(task_id);
    let mut result = TaskResult {
        task_id: task_id.to_string(),
        domain: domain.clone(),
        k,
        seed,
        status: "running".to_string(),
        ..Default::default()
    };

    let benchmark = adapter.spec().name.clone();
    let substrate = adapter.substrate().name().to_string();
    let base_namespace = Namespace {
        benchmark: benchmark.clone(),
        substrate: substrate.clone(),
        mode: "agg".to_string(),
        k,
        seed,
        tag: tag.to_string(),
    };
    let work = base_namespace.task_dir(runs_root, task_id);
    std::fs::create_dir_all(&work)?;
    let summary_path = work.join("summary.json");

    // A task that already completed for every requested mode is not run again: a sweep is
    // expensive, and an interrupted sweep must be restartable without paying for the part
    // that already finished.
    if summary_path.is_file() {
        if let Some(cached) = resume(
            &summary_path,
            task_id,
            k,
            adapter.as_ref(),
            runs_root,
            modes,
            seed,
            tag,
            libraries,
        )? {
            return Ok(cached);
        }
    }

    let surface = adapter.substrate().surface().clone();
    let base_tree = tree::read_tree(&surface, adapter.base_harness(), None);

    let labels: Vec<String> = (1..=k).map(|index| format!("base{index}")).collect();
    let run_ids: Vec<String> = labels
        .iter()
        .map(|label| base_namespace.run_id(task_id, label))
        .collect();
    let mut base: Vec<RunView> = Vec::new();
    // The base rollouts are batched when the adapter can batch them. A failed batch is not
    // swallowed: it is recorded, and the per-run fallback still runs, because a silent
    // fallback would make the batch seam untestable from its results alone.
    let rolled: Vec<crate::spec::RunExecution> =
        match adapter.execute_many(task_id, None, &run_ids, None).await {
            Ok(executions) => executions,
            Err(error) => {
                tracing::warn!(
                    task = task_id,
                    "batched base rollouts failed ({error}); falling back to one run at a time"
                );
                Vec::new()
            }
        };
    for (index, label) in labels.iter().enumerate() {
        let run_id = run_ids[index].clone();
        let view = match rolled.get(index) {
            Some(execution) => {
                let exists = execution.run_dir.exists();
                RunView {
                    label: label.clone(),
                    run_id,
                    ok: exists,
                    delivered: exists && adapter.delivered(&execution.run_dir),
                    cost_usd: execution.cost_usd,
                    wall_s: execution.wall_s,
                    error: if exists {
                        String::new()
                    } else {
                        "the adapter returned a missing run directory".to_string()
                    },
                    run_dir: execution.run_dir.clone(),
                }
            }
            None => match adapter.execute(task_id, None, &run_id, None).await {
                Ok(execution) => {
                    let exists = execution.run_dir.exists();
                    RunView {
                        label: label.clone(),
                        run_id,
                        ok: exists,
                        delivered: exists && adapter.delivered(&execution.run_dir),
                        cost_usd: execution.cost_usd,
                        wall_s: execution.wall_s,
                        error: if exists {
                            String::new()
                        } else {
                            "the adapter returned a missing run directory".to_string()
                        },
                        run_dir: execution.run_dir,
                    }
                }
                Err(error) => RunView::dead(
                    label.clone(),
                    run_id,
                    work.join("missing"),
                    error.to_string(),
                ),
            },
        };
        base.push(view);
    }
    result.base = base
        .iter()
        .map(|view| {
            serde_json::json!({
                "label": view.label,
                "run_id": view.run_id,
                "run_dir": view.run_dir.to_string_lossy(),
            })
        })
        .collect();
    if !base.iter().any(|view| view.ok) {
        result.status = "base-failed".to_string();
        result
            .errors
            .push("no base rollout produced anything".to_string());
        write_summary(&summary_path, &result);
        return Ok(result);
    }

    for mode in modes {
        let namespace = Namespace {
            benchmark: benchmark.clone(),
            substrate: substrate.clone(),
            mode: mode.to_string(),
            k,
            seed,
            tag: tag.to_string(),
        };
        let work_dir = namespace.task_dir(runs_root, task_id);
        std::fs::create_dir_all(&work_dir)?;
        let library_dir = libraries
            .get(*mode)
            .and_then(|library| library.context_dir());

        let run_id_of: RunIdOf = {
            let namespace = namespace.clone();
            let task_id = task_id.to_string();
            Arc::new(move |label: &str| namespace.run_id(&task_id, label))
        };

        let mode_result = match recursion::run_mode(
            mode,
            task_id,
            k,
            &base,
            adapter.clone(),
            proposer.clone(),
            &work_dir,
            run_id_of,
            &base_tree,
            library_dir.as_deref(),
            probes,
            max_usd,
        )
        .await
        {
            Ok(mode_result) => mode_result,
            Err(error) => {
                result.modes.insert(
                    mode.to_string(),
                    serde_json::json!({ "ok": false, "error": error.to_string() }),
                );
                result.errors.push(format!("{mode}: {error}"));
                result.status = "partial".to_string();
                write_summary(&summary_path, &result);
                continue;
            }
        };
        result
            .modes
            .insert(mode.to_string(), mode_result.to_record());

        let candidates = selection::selection_pool(mode, k, &mode_result.rollouts);
        let chooser = selector.clone().unwrap_or_else(|| proposer.clone());
        let mut selection = if k == 1 {
            selection::trivial_selection(
                task_id,
                k,
                mode,
                &candidates,
                adapter.as_ref(),
                &work_dir,
            )?
        } else {
            selection::run_selection(
                task_id,
                k,
                mode,
                &candidates,
                adapter.clone(),
                chooser.clone(),
                &work_dir,
                "finals",
            )
            .await?
        };

        let decisions: BTreeMap<String, String> = mode_result
            .stages
            .iter()
            .map(|stage| {
                (
                    stage.label.clone(),
                    if stage.notes.is_empty() {
                        stage.error.clone()
                    } else {
                        stage.notes.clone()
                    },
                )
            })
            .collect();
        let chosen_tree = mode_result
            .trees
            .get(&selection.chosen_label)
            .cloned()
            .unwrap_or_else(|| base_tree.clone());
        if selection.ok {
            let experience = selection::reflect_adoption(
                task_id,
                &mut selection,
                &mode_result.rollouts,
                adapter.clone(),
                chooser,
                &work_dir,
                &decisions,
                &chosen_tree,
            )
            .await?;
            selection.experience = experience;
        }

        let mut record = selection.to_record();
        if let Some(map) = record.as_object_mut() {
            map.insert(
                "chosen_run_dir".to_string(),
                serde_json::Value::String(
                    candidates
                        .get(&selection.chosen_label)
                        .map(|view| view.run_dir.to_string_lossy().to_string())
                        .unwrap_or_default(),
                ),
            );
        }
        let base_diff = tree::diff_summary(&surface, &base_tree, &chosen_tree);
        if let Some(map) = record.as_object_mut() {
            map.insert(
                "chosen_tree_is_base".to_string(),
                serde_json::Value::Bool(base_diff.is_empty()),
            );
        }
        if !selection.chosen_label.is_empty() {
            let fingerprint =
                harness_fingerprint(&work_dir.join("harnesses").join(&selection.chosen_label));
            if let Some(map) = record.as_object_mut() {
                map.insert(
                    "harness_fingerprint".to_string(),
                    serde_json::Value::String(fingerprint),
                );
            }
        }
        result.selections.insert(mode.to_string(), record);

        if !selection.ok {
            result
                .errors
                .push(format!("{mode}: selection failed: {}", selection.error));
        }
        if let Some(chosen) = candidates.get(&selection.chosen_label) {
            if selection.ok && !chosen.delivered {
                result.errors.push(format!(
                    "{mode}: the selected run {} produced no deliverable",
                    chosen.run_id
                ));
            }
        }
        if let Some(library) = libraries.get_mut(*mode) {
            if selection.ok && crate::library::has_experience(&selection.experience) {
                library.add(
                    task_id,
                    &chosen_tree,
                    &selection.why,
                    &selection.chosen_label,
                    &selection.chosen_run_id,
                    &selection.experience,
                )?;
            }
        }
        result.status = "partial".to_string();
        write_summary(&summary_path, &result);
    }

    result.status = merged_status(&result);
    write_summary(&summary_path, &result);
    Ok(result)
}

/// `ok` when every mode record succeeded and no error is recorded.
fn merged_status(result: &TaskResult) -> String {
    let ok = !result.modes.is_empty()
        && result.errors.is_empty()
        && result.modes.iter().all(|(mode, value)| {
            let mode_ok = value
                .get("ok")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let selection = result.selections.get(mode);
            let selection_ok = selection
                .and_then(|record| record.get("ok"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let label = selection
                .and_then(|record| record.get("chosen_label"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            mode_ok && selection_ok && !label.is_empty()
        });
    if ok {
        "ok".to_string()
    } else {
        "partial".to_string()
    }
}

/// Write the merged summary of one task.
fn write_summary(path: &Path, result: &TaskResult) {
    let mut merged = result.to_record();
    if path.is_file() {
        if let Ok(old) = std::fs::read_to_string(path) {
            if let Ok(old) = serde_json::from_str::<serde_json::Value>(&old) {
                for key in ["modes", "selections"] {
                    let previous = old.get(key).and_then(serde_json::Value::as_object).cloned();
                    let current = merged
                        .get(key)
                        .and_then(serde_json::Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let mut merged_map = previous.unwrap_or_default();
                    for (name, value) in current {
                        merged_map.insert(name, value);
                    }
                    merged[key] = serde_json::Value::Object(merged_map);
                }
                let mut errors: Vec<String> = merged
                    .get("errors")
                    .and_then(serde_json::Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter_map(|value| value.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if let Some(old_errors) = old.get("errors").and_then(serde_json::Value::as_array) {
                    for value in old_errors {
                        let Some(message) = value.as_str() else {
                            continue;
                        };
                        if message == "no base rollout produced anything"
                            && matches!(result.status.as_str(), "ok" | "partial")
                        {
                            continue;
                        }
                        if !errors.iter().any(|seen| seen == message) {
                            errors.push(message.to_string());
                        }
                    }
                }
                merged["errors"] = serde_json::Value::Array(
                    errors.into_iter().map(serde_json::Value::String).collect(),
                );
                if matches!(
                    merged.get("status").and_then(serde_json::Value::as_str),
                    Some("ok" | "partial")
                ) {
                    merged["status"] = serde_json::Value::String(merged_status(result));
                }
            }
        }
    }
    let temporary = path.with_extension("json.tmp");
    if let Ok(body) = serde_json::to_string_pretty(&merged) {
        let _ = std::fs::write(&temporary, body);
        let _ = std::fs::rename(&temporary, path);
    }
}

/// Fill a result from a cached summary that covers every requested mode.
///
/// `None` means the cached summary cannot be reused and the task must run again. The
/// checks are the ones that matter: the run directory must still exist, the deliverable must
/// still be there, the artefacts must not have changed, the adopted harness must still be
/// on disk, and its fingerprint must still match. A selection that cannot be verified is
/// not reused -- it is re-made.
#[allow(clippy::too_many_arguments)]
fn resume(
    summary_path: &Path,
    task_id: &str,
    k: usize,
    adapter: &dyn BenchmarkAdapter,
    runs_root: &Path,
    modes: &[&str],
    seed: Option<i64>,
    tag: &str,
    libraries: &mut BTreeMap<String, Library>,
) -> Result<Option<TaskResult>> {
    let Ok(body) = std::fs::read_to_string(summary_path) else {
        return Ok(None);
    };
    let Ok(cached) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Ok(None);
    };
    if cached.get("status").and_then(serde_json::Value::as_str) != Some("ok") {
        return Ok(None);
    }
    let cached_modes = cached
        .get("modes")
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default();
    let cached_selections = cached
        .get("selections")
        .and_then(serde_json::Value::as_object)
        .cloned()
        .unwrap_or_default();

    for mode in modes {
        let mode_ok = cached_modes
            .get(*mode)
            .and_then(|value| value.get("ok"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let selection = cached_selections.get(*mode);
        let selection_ok = selection
            .and_then(|record| record.get("ok"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let label = selection
            .and_then(|record| record.get("chosen_label"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if !(mode_ok && selection_ok && !label.is_empty()) {
            return Ok(None);
        }

        let namespace = Namespace {
            benchmark: adapter.spec().name.clone(),
            substrate: adapter.substrate().name().to_string(),
            mode: mode.to_string(),
            k,
            seed,
            tag: tag.to_string(),
        };
        let task_dir = namespace.task_dir(runs_root, task_id);
        let harness_dir = task_dir.join("harnesses").join(label);
        let run_dir = selection
            .and_then(|record| record.get("chosen_run_dir"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let run_dir = Path::new(run_dir);

        if run_dir.as_os_str().is_empty() || !run_dir.is_dir() {
            return Ok(None);
        }
        if !adapter.artifacts_intact(run_dir) {
            return Ok(None);
        }
        let artefact = if adapter.spec().state_deliverable {
            adapter.trajectory(run_dir, adapter.spec().obs_trunc)
        } else {
            adapter.deliverable_text(run_dir)
        };
        if artefact.trim().is_empty() || artefact.starts_with("(no trajectory") {
            return Ok(None);
        }
        if !tree::is_tree(adapter.substrate().surface(), &harness_dir) {
            return Ok(None);
        }
        let expected = selection
            .and_then(|record| record.get("harness_fingerprint"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if !expected.is_empty() && harness_fingerprint(&harness_dir) != expected {
            return Ok(None);
        }
    }

    // The cached task is reusable. Restore it, and replay it into the libraries so the next
    // task in this domain still sees it.
    let mut result = TaskResult {
        task_id: task_id.to_string(),
        domain: adapter.domain_of(task_id),
        k,
        seed,
        status: "skipped".to_string(),
        base: cached
            .get("base")
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default(),
        modes: cached_modes
            .into_iter()
            .map(|(name, value)| (name, value))
            .collect(),
        selections: cached_selections
            .into_iter()
            .map(|(name, value)| (name, value))
            .collect(),
        errors: cached
            .get("errors")
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|value| value.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    };
    result.status = "skipped".to_string();

    for mode in modes {
        let Some(selection) = result.selections.get(*mode) else {
            continue;
        };
        let label = selection
            .get("chosen_label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let Some(library) = libraries.get_mut(*mode) else {
            continue;
        };
        let experience = selection
            .get("experience")
            .cloned()
            .map(|value| {
                serde_json::from_value::<crate::library::Experience>(value).unwrap_or_default()
            })
            .unwrap_or_default();
        if !crate::library::has_experience(&experience) {
            continue;
        }
        let namespace = Namespace {
            benchmark: adapter.spec().name.clone(),
            substrate: adapter.substrate().name().to_string(),
            mode: mode.to_string(),
            k,
            seed,
            tag: tag.to_string(),
        };
        let harness_dir = namespace
            .task_dir(runs_root, task_id)
            .join("harnesses")
            .join(label);
        let tree = tree::read_tree(adapter.substrate().surface(), &harness_dir, None);
        if tree.is_empty() {
            continue;
        }
        library.add(
            task_id,
            &tree,
            selection
                .get("why")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default(),
            label,
            selection
                .get("chosen_run_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default(),
            &experience,
        )?;
    }
    Ok(Some(result))
}

/// Run every task in one domain, in stream order, threading the library forward.
#[allow(clippy::too_many_arguments)]
pub async fn run_domain(
    domain: &str,
    task_ids: &[String],
    k: usize,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    selector: Option<Arc<dyn Proposer>>,
    runs_root: &Path,
    library_root: &Path,
    modes: &[&str],
    seed: Option<i64>,
    tag: &str,
    probes: usize,
    max_usd: Option<f64>,
) -> Result<serde_json::Value> {
    let surface = adapter.substrate().surface().clone();
    let mut libraries: BTreeMap<String, Library> = modes
        .iter()
        .map(|mode| {
            (
                mode.to_string(),
                Library::new(library_root.join(mode), domain, surface.clone()),
            )
        })
        .collect();
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut done = 0usize;
    let mut failed = 0usize;

    for (index, task_id) in task_ids.iter().enumerate() {
        for library in libraries.values_mut() {
            library.retain(&task_ids[..index]);
        }
        let before: BTreeMap<String, usize> = libraries
            .iter()
            .map(|(mode, library)| (mode.clone(), library.entries().len()))
            .collect();
        match run_task(
            task_id,
            k,
            adapter.clone(),
            proposer.clone(),
            selector.clone(),
            runs_root,
            modes,
            seed,
            tag,
            &mut libraries,
            probes,
            max_usd,
        )
        .await
        {
            Ok(result) => {
                if matches!(result.status.as_str(), "ok" | "skipped") {
                    done += 1;
                    rows.push(serde_json::json!({
                        "task": task_id,
                        "status": result.status,
                        "library_entries_before": before,
                    }));
                } else {
                    failed += 1;
                    rows.push(serde_json::json!({
                        "task": task_id,
                        "status": result.status,
                        "error": result.errors.join("; "),
                        "library_entries_before": before,
                    }));
                }
            }
            Err(error) => {
                failed += 1;
                rows.push(serde_json::json!({
                    "task": task_id,
                    "status": "exception",
                    "error": error.to_string(),
                    "library_entries_before": before,
                }));
            }
        }
    }
    Ok(serde_json::json!({
        "domain": domain,
        "n_tasks": task_ids.len(),
        "seed": seed,
        "done": done,
        "failed": failed,
        "tasks": rows,
    }))
}

/// Run a whole sweep, domain by domain.
#[allow(clippy::too_many_arguments)]
pub async fn run_sweep(
    k: usize,
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    selector: Option<Arc<dyn Proposer>>,
    runs_root: &Path,
    library_root: &Path,
    split: &str,
    modes: &[&str],
    seed: Option<i64>,
    tag: &str,
    only_domains: &[String],
    only_tasks: &[String],
    max_tasks: Option<usize>,
    probes: usize,
    max_usd: Option<f64>,
) -> Result<serde_json::Value> {
    let ordered = task_stream(
        adapter.as_ref(),
        split,
        seed,
        only_domains,
        only_tasks,
        max_tasks,
    )?;
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for (domain, task_ids) in &ordered {
        let row = run_domain(
            domain,
            task_ids,
            k,
            adapter.clone(),
            proposer.clone(),
            selector.clone(),
            runs_root,
            library_root,
            modes,
            seed,
            tag,
            probes,
            max_usd,
        )
        .await?;
        rows.push(row);
    }
    Ok(serde_json::json!({
        "benchmark": adapter.spec().name,
        "substrate": adapter.substrate().name(),
        "k": k,
        "probes": probes,
        "modes": modes,
        "seed": seed,
        "tag": tag,
        "domain_order": ordered.keys().cloned().collect::<Vec<_>>(),
        "n_domains": ordered.len(),
        "domains": rows,
    }))
}

/// A stable digest of a harness tree. A missing tree digests to `absent`.
pub fn harness_fingerprint(dir: &Path) -> String {
    if !dir.is_dir() {
        return "absent".to_string();
    }
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .sort_by_file_name()
        .into_iter()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.path().to_path_buf())
        .collect();
    files.sort();
    for path in files {
        let Ok(rel) = path.strip_prefix(dir) else {
            continue;
        };
        hasher.update(rel.to_string_lossy().as_bytes());
        hasher.update([0u8]);
        match std::fs::read(&path) {
            Ok(bytes) => hasher.update(&bytes),
            Err(_) => hasher.update(b"<unreadable>"),
        }
        hasher.update([0u8]);
    }
    hex::encode(&hasher.finalize()[..8])
}

/// The summary of one `(mode, k)` pair.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    /// The mode.
    pub mode: String,
    /// The width or the depth.
    pub k: usize,
    /// How many tasks were graded.
    pub n: usize,
    /// How many tasks were not graded.
    pub n_ungraded: usize,
    /// The mean score, as a percentage.
    pub score: Option<f64>,
    /// The share of tasks that passed every criterion, as a percentage.
    pub all_pass: Option<f64>,
    /// How many selections chose a base rollout.
    pub kept_base: usize,
    /// How many selections chose a composed final.
    pub chose_final: usize,
    /// How many selections chose a candidate.
    pub chose_candidate: usize,
    /// How many stages fell back.
    pub fell_back: usize,
    /// What the mode cost.
    pub usd: f64,
}

impl Summary {
    /// The printable name.
    pub fn name(&self) -> String {
        format!("{} k={}", mode_name(&self.mode), self.k)
    }

    /// The printable line.
    pub fn line(&self) -> String {
        if self.n == 0 {
            return format!("  {}: no graded task", self.name());
        }
        let figures = match self.score {
            Some(score) => format!("score {score:6.2}%"),
            None => "score   n/a ".to_string(),
        };
        let pick = format!(
            " | picked output: final {} / candidate {} / base {}",
            self.chose_final, self.chose_candidate, self.kept_base
        );
        let fell_back = if self.fell_back > 0 {
            format!(" | fell back {}", self.fell_back)
        } else {
            String::new()
        };
        let ungraded = if self.n_ungraded > 0 {
            format!(" | ungraded {}", self.n_ungraded)
        } else {
            String::new()
        };
        format!(
            "  {}: n={:>3} | {}{pick}{fell_back}{ungraded}",
            self.name(),
            self.n,
            figures
        )
    }
}

/// One summary per `(mode, k)`. Ungraded rows are counted, then excluded.
pub fn summarise(rows: &[crate::judge::Scored]) -> Vec<Summary> {
    let mut keys: Vec<(String, usize)> = rows.iter().map(|row| (row.mode.clone(), row.k)).collect();
    keys.sort();
    keys.dedup();
    let mut out = Vec::new();
    for (mode, k) in keys {
        let group: Vec<&crate::judge::Scored> = rows
            .iter()
            .filter(|row| row.mode == mode && row.k == k)
            .collect();
        let good: Vec<&crate::judge::Scored> =
            group.iter().copied().filter(|row| row.graded()).collect();
        let mut summary = Summary {
            mode: mode.clone(),
            k,
            n: good.len(),
            n_ungraded: group.len() - good.len(),
            kept_base: good.iter().filter(|row| row.chosen_is_base).count(),
            ..Default::default()
        };
        for row in &good {
            match kind_of(row) {
                "final" => summary.chose_final += 1,
                "candidate" => summary.chose_candidate += 1,
                _ => {}
            }
        }
        if !good.is_empty() {
            let mean: f64 =
                good.iter().filter_map(|row| row.frac()).sum::<f64>() / good.len() as f64;
            summary.score = Some((100.0 * mean * 100.0).round() / 100.0);
            let all_pass = good.iter().filter(|row| row.all_pass).count();
            summary.all_pass =
                Some((100.0 * all_pass as f64 / good.len() as f64 * 100.0).round() / 100.0);
        }
        out.push(summary);
    }
    out
}

/// Classify the selected output. Each sequential checkpoint is a composed final.
fn kind_of(row: &crate::judge::Scored) -> &'static str {
    if row.label.starts_with("base") {
        return "base";
    }
    if row.mode == "agg" {
        return if row.label.starts_with("agg") {
            "final"
        } else {
            "candidate"
        };
    }
    if row.mode == "seq" {
        let finals: Vec<String> = (1..=row.k).map(|index| format!("c{index}")).collect();
        return if finals.contains(&row.label) {
            "final"
        } else {
            "candidate"
        };
    }
    "candidate"
}

/// The printable summary block.
pub fn render(summaries: &[Summary], title: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    if !title.is_empty() {
        lines.push(title.to_string());
        lines.push("=".repeat(title.len().max(40)));
    }
    let mut ordered: Vec<&Summary> = summaries.iter().collect();
    ordered.sort_by_key(|summary| (summary.k, summary.mode.clone()));
    for summary in ordered {
        lines.push(summary.line());
    }
    let at_one: Vec<&Summary> = summaries
        .iter()
        .filter(|summary| summary.k == 1 && summary.score.is_some())
        .collect();
    if at_one.len() == 2 {
        let gap = (at_one[0].score.unwrap() - at_one[1].score.unwrap()).abs();
        lines.push(String::new());
        lines.push(
            "  NOTE  at k=1 the parallel and sequential modes are the same procedure (one \
             INVARIANT draw, one DOMAIN draw, one composition)."
                .to_string(),
        );
        lines.push(format!(
            "        The {gap:.2} pt between them is therefore a NOISE FLOOR, not a result -- an \
             effect at k>=2 has to clear it."
        ));
    }
    for summary in summaries {
        if summary.n > 0 && summary.chose_final as f64 <= 0.25 * summary.n as f64 {
            lines.push(String::new());
            lines.push(format!(
                "  WARNING  {}: the mode's own final was chosen on only {}/{} tasks.",
                summary.name(),
                summary.chose_final,
                summary.n
            ));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_namespace_carries_the_setting() {
        let namespace = Namespace {
            benchmark: "demo".to_string(),
            substrate: "phoenix".to_string(),
            mode: "agg".to_string(),
            k: 2,
            seed: Some(7),
            tag: "run".to_string(),
        };
        assert_eq!(namespace.as_namespace(), "demo-phoenix-agg2-s7-run");
        assert_eq!(
            namespace.run_id("task-1", "base1"),
            "demo-phoenix-agg2-s7-run/task-1/base1"
        );
    }

    #[test]
    fn the_mode_token_accepts_both_spellings() {
        assert_eq!(mode_token("parallel").unwrap(), "agg");
        assert_eq!(mode_token("SEQUENTIAL").unwrap(), "seq");
        assert!(mode_token("sideways").is_err());
    }

    #[test]
    fn the_stream_order_is_stable_for_a_seed() {
        let by_domain: BTreeMap<String, Vec<String>> = BTreeMap::from([
            ("a".to_string(), vec!["a1".to_string(), "a2".to_string()]),
            ("b".to_string(), vec!["b1".to_string()]),
        ]);
        let first = stream_order(&by_domain, Some(3), None);
        let second = stream_order(&by_domain, Some(3), None);
        assert_eq!(first, second);
        assert_eq!(first.len(), 3);
    }

    #[test]
    fn the_unseeded_stream_is_the_sorted_one() {
        let by_domain: BTreeMap<String, Vec<String>> =
            BTreeMap::from([("a".to_string(), vec!["a2".to_string(), "a1".to_string()])]);
        let order = stream_order(&by_domain, None, None);
        assert_eq!(
            order,
            vec![
                ("a".to_string(), "a1".to_string()),
                ("a".to_string(), "a2".to_string())
            ]
        );
    }
}
