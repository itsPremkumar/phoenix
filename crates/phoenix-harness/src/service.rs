//! The service both front ends call.
//!
//! The CLI and the HTTP API work through this one surface, so the two cannot disagree about
//! what a run requires, what a selection produced, or what a lesson looked like.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::judge::{judge_selections, Scored};
use crate::library::Library;
use crate::proposer::Proposer;
use crate::report::{self, Namespace, Summary, TaskResult};
use crate::spec::BenchmarkAdapter;
use crate::tree::HarnessTree;

/// The settings one harnessing run uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessRunSettings {
    /// The width or the depth of the recursion.
    pub k: usize,
    /// The modes to run.
    pub modes: Vec<String>,
    /// The seed.
    pub seed: Option<i64>,
    /// The tag.
    pub tag: String,
    /// The split of the benchmark.
    pub split: String,
    /// The only domains to run.
    pub only_domains: Vec<String>,
    /// The only tasks to run.
    pub only_tasks: Vec<String>,
    /// The largest number of tasks per domain.
    pub max_tasks: Option<usize>,
    /// Where the runs live.
    pub runs_root: PathBuf,
    /// Where the libraries live.
    pub library_root: PathBuf,
}

impl Default for HarnessRunSettings {
    fn default() -> Self {
        Self {
            k: 1,
            modes: vec!["agg".to_string()],
            seed: None,
            tag: String::new(),
            split: "all".to_string(),
            only_domains: Vec::new(),
            only_tasks: Vec::new(),
            max_tasks: None,
            runs_root: PathBuf::from("runs/harness"),
            library_root: PathBuf::from("runs/harness/library"),
        }
    }
}

impl HarnessRunSettings {
    /// Validate the settings.
    pub fn validate(&self) -> Result<()> {
        if self.k < 1 {
            return Err(crate::error::HarnessError::Config(
                "k must be positive".to_string(),
            ));
        }
        if self.modes.is_empty() {
            return Err(crate::error::HarnessError::Config(
                "at least one recursion mode is required".to_string(),
            ));
        }
        for mode in &self.modes {
            report::mode_token(mode)?;
        }
        Ok(())
    }

    /// The modes as the on-disk tokens.
    pub fn mode_tokens(&self) -> Result<Vec<&'static str>> {
        self.modes.iter().map(|mode| report::mode_token(mode)).collect()
    }
}

/// The service the CLI and the API share.
pub struct HarnessService {
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    settings: HarnessRunSettings,
}

impl HarnessService {
    /// Build the service.
    pub fn new(
        adapter: Arc<dyn BenchmarkAdapter>,
        proposer: Arc<dyn Proposer>,
        settings: HarnessRunSettings,
    ) -> Self {
        Self {
            adapter,
            proposer,
            settings,
        }
    }

    /// The settings in force.
    pub fn settings(&self) -> &HarnessRunSettings {
        &self.settings
    }

    /// The adapter in force.
    pub fn adapter(&self) -> &Arc<dyn BenchmarkAdapter> {
        &self.adapter
    }

    /// The namespace of one mode.
    pub fn namespace(&self, mode: &str) -> Namespace {
        Namespace {
            benchmark: self.adapter.spec().name.clone(),
            substrate: self.adapter.substrate().name().to_string(),
            mode: mode.to_string(),
            k: self.settings.k,
            seed: self.settings.seed,
            tag: self.settings.tag.clone(),
        }
    }

    /// The library of one mode and one domain.
    pub fn library(&self, mode: &str, domain: &str) -> Library {
        Library::new(
            self.settings.library_root.join(mode),
            domain,
            self.adapter.substrate().surface().clone(),
        )
    }

    /// The base harness tree this benchmark starts from.
    pub fn base_harness(&self) -> HarnessTree {
        crate::tree::read_tree(self.adapter.substrate().surface(), self.adapter.base_harness(), None)
    }

    /// Run one task.
    pub async fn run_task(&self, task_id: &str) -> Result<TaskResult> {
        self.settings.validate()?;
        let modes = self.settings.mode_tokens()?;
        let mut libraries: BTreeMap<String, Library> = modes
            .iter()
            .map(|mode| {
                (
                    mode.to_string(),
                    self.library(mode, &self.adapter.domain_of(task_id)),
                )
            })
            .collect();
        report::run_task(
            task_id,
            self.settings.k,
            self.adapter.clone(),
            self.proposer.clone(),
            &self.settings.runs_root,
            &modes,
            self.settings.seed,
            &self.settings.tag,
            &mut libraries,
        )
        .await
    }

    /// Run a whole sweep.
    pub async fn run_sweep(&self) -> Result<serde_json::Value> {
        self.settings.validate()?;
        let modes = self.settings.mode_tokens()?;
        report::run_sweep(
            self.settings.k,
            self.adapter.clone(),
            self.proposer.clone(),
            &self.settings.runs_root,
            &self.settings.library_root,
            &self.settings.split,
            &modes,
            self.settings.seed,
            &self.settings.tag,
            &self.settings.only_domains,
            &self.settings.only_tasks,
            self.settings.max_tasks,
        )
        .await
    }

    /// The task stream the settings resolve to.
    pub fn task_stream(&self) -> Result<BTreeMap<String, Vec<String>>> {
        report::task_stream(
            self.adapter.as_ref(),
            &self.settings.split,
            self.settings.seed,
            &self.settings.only_domains,
            &self.settings.only_tasks,
            self.settings.max_tasks,
        )
    }

    /// The selection records of every task that has one.
    pub fn selections(&self) -> Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();
        let runs_root = &self.settings.runs_root;
        if !runs_root.is_dir() {
            return Ok(out);
        }
        for entry in walkdir::WalkDir::new(runs_root)
            .sort_by_file_name()
            .into_iter()
            .filter_map(|entry| entry.ok())
        {
            if !entry.file_type().is_file() {
                continue;
            }
            if entry.file_name() != "summary.json" {
                continue;
            }
            let Ok(body) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let Ok(summary) = serde_json::from_str::<serde_json::Value>(&body) else {
                continue;
            };
            let Some(selections) = summary.get("selections").and_then(serde_json::Value::as_object)
            else {
                continue;
            };
            for (mode, record) in selections {
                let mut record = record.clone();
                if let Some(map) = record.as_object_mut() {
                    map.insert("mode".to_string(), serde_json::Value::String(mode.clone()));
                }
                out.push(record);
            }
        }
        Ok(out)
    }

    /// Judge every selection and summarise the result.
    pub fn judge(&self) -> Result<(Vec<Scored>, Vec<Summary>)> {
        let selections = self.selections()?;
        let rows = judge_selections(self.adapter.clone(), &selections);
        let summaries = report::summarise(&rows);
        Ok((rows, summaries))
    }

    /// The library index of one mode and one domain.
    pub fn library_index(&self, mode: &str, domain: &str) -> Result<PathBuf> {
        self.library(mode, domain).rebuild_index()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_refuse_an_empty_mode_list() {
        let settings = HarnessRunSettings {
            modes: Vec::new(),
            ..Default::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn the_settings_refuse_an_unknown_mode() {
        let settings = HarnessRunSettings {
            modes: vec!["sideways".to_string()],
            ..Default::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn the_settings_accept_the_two_modes() {
        let settings = HarnessRunSettings {
            modes: vec!["parallel".to_string(), "sequential".to_string()],
            ..Default::default()
        };
        settings.validate().unwrap();
        assert_eq!(settings.mode_tokens().unwrap(), vec!["agg", "seq"]);
    }
}
