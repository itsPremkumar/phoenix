//! Measurement of the run the selection chose, after it chose it.
//!
//! Nothing in the method imports this module for a decision. A judge failure is `None`, never
//! a zero, and a `None` is excluded from the denominator.

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::spec::{BenchmarkAdapter, Score};

/// One judged run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scored {
    /// The task.
    pub task_id: String,
    /// The recursion mode.
    pub mode: String,
    /// The width or the depth.
    pub k: usize,
    /// The label of the chosen run.
    pub label: String,
    /// The run id.
    pub run_id: String,
    /// Whether the chosen run was a base rollout.
    pub chosen_is_base: bool,
    /// The criteria that passed.
    pub n_passed: Option<u64>,
    /// The criteria that were checked.
    pub n_criteria: Option<u64>,
    /// Whether every criterion passed.
    pub all_pass: bool,
    /// The judge's own record.
    pub raw: serde_json::Value,
    /// Why the judge failed, when it did.
    pub error: String,
}

impl Scored {
    /// Whether the judge succeeded, not whether the run did well.
    pub fn graded(&self) -> bool {
        self.n_criteria.map(|count| count > 0).unwrap_or(false)
    }

    /// The fraction of criteria that passed, when the judge succeeded.
    pub fn frac(&self) -> Option<f64> {
        match (self.n_passed, self.n_criteria) {
            (Some(passed), Some(total)) if total > 0 => Some(passed as f64 / total as f64),
            _ => None,
        }
    }

    /// The record of one scored run.
    pub fn to_record(&self) -> serde_json::Value {
        serde_json::json!({
            "task_id": self.task_id,
            "mode": self.mode,
            "k": self.k,
            "label": self.label,
            "run_id": self.run_id,
            "chosen_is_base": self.chosen_is_base,
            "n_passed": self.n_passed,
            "n_criteria": self.n_criteria,
            "all_pass": self.all_pass,
            "frac": self.frac(),
            "graded": self.graded(),
            "raw": self.raw,
            "error": self.error,
        })
    }
}

/// Judge one run.
pub fn judge_one(
    adapter: &dyn BenchmarkAdapter,
    task_id: &str,
    mode: &str,
    k: usize,
    label: &str,
    run_id: &str,
    run_dir: &Path,
    chosen_is_base: bool,
) -> Scored {
    let mut scored = Scored {
        task_id: task_id.to_string(),
        mode: mode.to_string(),
        k,
        label: label.to_string(),
        run_id: run_id.to_string(),
        chosen_is_base,
        ..Default::default()
    };
    let Some(score) = adapter.score(run_dir, task_id) else {
        scored.error = "the judge returned nothing".to_string();
        return scored;
    };
    scored.raw = score.raw.clone();
    scored.n_passed = score.n_passed;
    scored.n_criteria = score.n_criteria;
    scored.all_pass = score.all_pass || (scored.graded() && scored.n_passed == scored.n_criteria);
    scored
}

/// Judge each selection's chosen run, given the selection records.
pub fn judge_selections(
    adapter: Arc<dyn BenchmarkAdapter>,
    selections: &[serde_json::Value],
) -> Vec<Scored> {
    let mut out = Vec::new();
    for selection in selections {
        let task_id = selection
            .get("task_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let mode = selection
            .get("mode")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let k = selection
            .get("k")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let label = selection
            .get("chosen_label")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let run_id = selection
            .get("chosen_run_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let chosen_is_base = selection
            .get("chosen_is_base")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let run_dir = selection
            .get("chosen_run_dir")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let ok = selection
            .get("ok")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if !ok || label.is_empty() || run_dir.is_empty() {
            out.push(Scored {
                task_id: task_id.to_string(),
                mode: mode.to_string(),
                k,
                label: label.to_string(),
                run_id: run_id.to_string(),
                chosen_is_base,
                error: "the selection did not complete successfully".to_string(),
                ..Default::default()
            });
            continue;
        }
        out.push(judge_one(
            adapter.as_ref(),
            task_id,
            mode,
            k,
            label,
            run_id,
            Path::new(run_dir),
            chosen_is_base,
        ));
    }
    out
}

/// The score of a [`Score`] record, for a caller that already has one.
pub fn score_of(score: Score) -> Scored {
    Scored {
        n_passed: score.n_passed,
        n_criteria: score.n_criteria,
        all_pass: score.all_pass,
        raw: score.raw,
        ..Default::default()
    }
}

/// Merge freshly judged rows into the rows already on disk.
///
/// For the same `(task, mode, k)`: a row whose run id changed is re-judged data and replaces
/// the old one; a row for the same run replaces an ungraded one; and a failed re-judge of the
/// same run never erases an existing score. A judge that broke this session must not destroy
/// the grades a previous session already paid for.
pub fn merge_rows(existing: Vec<Scored>, fresh: Vec<Scored>) -> Vec<Scored> {
    let mut out = existing;
    for row in fresh {
        let key = (row.task_id.clone(), row.mode.clone(), row.k);
        let position = out
            .iter()
            .position(|prior| (prior.task_id.clone(), prior.mode.clone(), prior.k) == key);
        match position {
            None => out.push(row),
            Some(index) => {
                let prior_graded = out[index].graded();
                let same_run = out[index].run_id == row.run_id;
                if row.graded() || !prior_graded || !same_run {
                    out[index] = row;
                }
            }
        }
    }
    out
}

/// The rows already judged under a namespace, when the file is there and readable.
pub fn read_rows(path: &Path) -> Vec<Scored> {
    let Ok(body) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&body).unwrap_or_default()
}

/// Write the judged rows atomically.
pub fn write_rows(path: &Path, rows: &[Scored]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(rows).unwrap_or_else(|_| "[]".to_string());
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, body)?;
    std::fs::rename(&temporary, path)
}

/// Judge the base rollouts every summary records, so a sweep's reference executions can be
/// compared with its adapted finals.
///
/// Base rows carry `mode = "base"` and are judged with the same rule as the finals: a judge
/// failure is an ungraded row, never a zero.
pub fn judge_bases(adapter: &dyn BenchmarkAdapter, summaries: &[serde_json::Value]) -> Vec<Scored> {
    let mut out = Vec::new();
    for summary in summaries {
        let task_id = summary
            .get("task_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let k = summary
            .get("k")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0) as usize;
        let Some(bases) = summary.get("base").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for base in bases {
            let label = base
                .get("label")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let run_id = base
                .get("run_id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let run_dir = base
                .get("run_dir")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let mut scored = Scored {
                task_id: task_id.to_string(),
                mode: "base".to_string(),
                k,
                label: label.to_string(),
                run_id: run_id.to_string(),
                chosen_is_base: true,
                ..Default::default()
            };
            if task_id.is_empty() || run_dir.is_empty() {
                scored.error = "the summary does not name the base run's directory".to_string();
                out.push(scored);
                continue;
            }
            let dir = Path::new(run_dir);
            if !dir.is_dir() {
                scored.error = format!("the base run directory {} is gone", run_dir);
                out.push(scored);
                continue;
            }
            scored = judge_one(adapter, task_id, "base", k, label, run_id, dir, true);
            out.push(scored);
        }
    }
    out
}
