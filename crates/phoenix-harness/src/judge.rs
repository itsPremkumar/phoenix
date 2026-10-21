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
