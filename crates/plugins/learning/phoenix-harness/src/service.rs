use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::judge::{judge_selections, Scored};
use crate::library::Library;
use crate::proposer::Proposer;
use crate::report::{self, Namespace, Summary, TaskResult};
use crate::spec::BenchmarkAdapter;
use crate::tree::HarnessTree;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HarnessRunSettings {
    pub k: usize,
    pub modes: Vec<String>,
    #[serde(default = "default_probes")]
    pub probes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_usd: Option<f64>,
    pub seed: Option<i64>,
    pub tag: String,
    pub split: String,
    pub only_domains: Vec<String>,
    pub only_tasks: Vec<String>,
    pub max_tasks: Option<usize>,
    pub runs_root: PathBuf,
    pub library_root: PathBuf,
}

fn default_probes() -> usize {
    1
}

impl Default for HarnessRunSettings {
    fn default() -> Self {
        Self {
            k: 1,
            modes: vec!["agg".to_string()],
            probes: 1,
            max_usd: None,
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
    pub fn validate(&self) -> Result<()> {
        if self.k < 1 {
            return Err(crate::error::HarnessError::Config(
                "k must be positive".to_string(),
            ));
        }
        if self.probes < 1 {
            return Err(crate::error::HarnessError::Config(
                "probes must be at least 1".to_string(),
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

    pub fn mode_tokens(&self) -> Result<Vec<&'static str>> {
        self.modes
            .iter()
            .map(|mode| report::mode_token(mode))
            .collect()
    }
}

pub struct HarnessService {
    adapter: Arc<dyn BenchmarkAdapter>,
    proposer: Arc<dyn Proposer>,
    selector: Option<Arc<dyn Proposer>>,
    settings: HarnessRunSettings,
    store: Option<Arc<phoenix_storage_surrealdb::Store>>,
}

impl HarnessService {
    pub fn new(
        adapter: Arc<dyn BenchmarkAdapter>,
        proposer: Arc<dyn Proposer>,
        settings: HarnessRunSettings,
    ) -> Self {
        Self {
            adapter,
            proposer,
            selector: None,
            settings,
            store: None,
        }
    }

    pub fn with_selector(mut self, selector: Arc<dyn Proposer>) -> Self {
        self.selector = Some(selector);
        self
    }

    pub fn selector(&self) -> Option<&Arc<dyn Proposer>> {
        self.selector.as_ref()
    }

    pub fn with_store(mut self, store: Arc<phoenix_storage_surrealdb::Store>) -> Self {
        self.store = Some(store);
        self
    }

    pub fn store(&self) -> Option<&Arc<phoenix_storage_surrealdb::Store>> {
        self.store.as_ref()
    }

    pub fn settings(&self) -> &HarnessRunSettings {
        &self.settings
    }

    pub fn adapter(&self) -> &Arc<dyn BenchmarkAdapter> {
        &self.adapter
    }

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

    pub fn library(&self, mode: &str, domain: &str) -> Library {
        Library::new(
            self.settings.library_root.join(mode),
            domain,
            self.adapter.substrate().surface().clone(),
        )
    }

    pub fn base_harness(&self) -> HarnessTree {
        crate::tree::read_tree(
            self.adapter.substrate().surface(),
            self.adapter.base_harness(),
            None,
        )
    }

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
        let config = report::HarnessRunConfig {
            adapter: self.adapter.clone(),
            proposer: self.proposer.clone(),
            selector: self.selector.clone(),
            runs_root: &self.settings.runs_root,
            modes: &modes,
            seed: self.settings.seed,
            tag: &self.settings.tag,
            probes: self.settings.probes,
            max_usd: self.settings.max_usd,
        };
        let result = report::run_task(task_id, self.settings.k, &config, &mut libraries).await?;
        self.persist(&result).await?;
        Ok(result)
    }

    pub async fn persist(&self, result: &TaskResult) -> Result<()> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        let domain = result.domain.clone();
        let created_at = chrono::Utc::now().to_rfc3339();

        for (mode, record) in &result.modes {
            let run_id = format!(
                "{}_{}_{}",
                result.task_id.replace('/', "__"),
                mode,
                self.settings.k
            );
            let ledger = record.get("ledger").cloned();
            let status = if result.status == "ok" || result.status == "skipped" {
                "ok"
            } else {
                "partial"
            };
            store
                .insert_harness_run(&phoenix_storage_surrealdb::HarnessRunRow {
                    id: run_id.clone(),
                    task_id: result.task_id.clone(),
                    domain: domain.clone(),
                    mode: mode.clone(),
                    k: self.settings.k as i64,
                    namespace: self.namespace(mode).as_namespace(),
                    status: status.to_string(),
                    ledger_json: ledger.as_ref().map(|value| value.to_string()),
                    record_json: Some(record.to_string()),
                    created_at: created_at.clone(),
                })
                .await
                .map_err(|error| HarnessError::Storage(error.to_string()))?;

            let Some(selection) = result.selections.get(mode) else {
                continue;
            };
            let chosen_label = selection
                .get("chosen_label")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if chosen_label.is_empty() {
                continue;
            }
            let experience = selection.get("experience").cloned();
            store
                .insert_harness_selection(&phoenix_storage_surrealdb::HarnessSelectionRow {
                    id: format!("{run_id}_sel"),
                    run_id: run_id.clone(),
                    task_id: result.task_id.clone(),
                    mode: mode.clone(),
                    chosen_label: chosen_label.to_string(),
                    chosen_run_id: selection
                        .get("chosen_run_id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    chosen_is_base: selection
                        .get("chosen_is_base")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                    why: selection
                        .get("why")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    experience_json: experience.as_ref().map(|value| value.to_string()),
                    record_json: Some(selection.to_string()),
                    created_at: created_at.clone(),
                })
                .await
                .map_err(|error| HarnessError::Storage(error.to_string()))?;

            let Some(experience) = experience else {
                continue;
            };
            let Ok(experience) = serde_json::from_value::<crate::library::Experience>(experience)
            else {
                continue;
            };
            if !crate::library::has_experience(&experience) {
                continue;
            }
            let chosen_tree = self
                .namespace(mode)
                .task_dir(&self.settings.runs_root, &result.task_id)
                .join("harnesses")
                .join(chosen_label);
            let tree =
                crate::tree::read_tree(self.adapter.substrate().surface(), &chosen_tree, None);
            store
                .insert_harness_lesson(&phoenix_storage_surrealdb::HarnessLessonRow {
                    id: format!("{run_id}_lesson"),
                    domain: domain.clone(),
                    mode: mode.clone(),
                    task_id: result.task_id.clone(),
                    cue: experience.cue.clone(),
                    lesson: experience.lesson.clone(),
                    evidence: experience.evidence.clone(),
                    confidence: experience.confidence.clone(),
                    harness_json: Some(
                        serde_json::to_string(&tree).unwrap_or_else(|_| "{}".to_string()),
                    ),
                    created_at: created_at.clone(),
                })
                .await
                .map_err(|error| HarnessError::Storage(error.to_string()))?;
        }
        Ok(())
    }

    pub async fn run_sweep(&self) -> Result<serde_json::Value> {
        self.settings.validate()?;
        let modes = self.settings.mode_tokens()?;
        let ordered = self.task_stream()?;
        if ordered.is_empty() {
            return Err(HarnessError::Config(
                "the resolved task stream is empty; nothing would run".to_string(),
            ));
        }
        crate::identity::RunIdentity::of(crate::identity::RunIdentityInput {
            benchmark: &self.adapter.spec().name,
            substrate: self.adapter.substrate().name(),
            k: self.settings.k,
            modes: &modes,
            seed: self.settings.seed,
            tag: &self.settings.tag,
            split: &self.settings.split,
            task_stream: &ordered,
            proposer_channel: &self.proposer_channel(),
            proposer_model: &self.proposer_model(),
            selector_model: &self.selector_model(),
        })
        .commit(&self.settings.runs_root)?;
        let config = report::HarnessRunConfig {
            adapter: self.adapter.clone(),
            proposer: self.proposer.clone(),
            selector: self.selector.clone(),
            runs_root: &self.settings.runs_root,
            modes: &modes,
            seed: self.settings.seed,
            tag: &self.settings.tag,
            probes: self.settings.probes,
            max_usd: self.settings.max_usd,
        };
        let record = report::run_sweep(
            self.settings.k,
            &config,
            &self.settings.library_root,
            &self.settings.split,
            &self.settings.only_domains,
            &self.settings.only_tasks,
            self.settings.max_tasks,
        )
        .await?;
        self.write_sweep_record(&record)?;
        Ok(record)
    }

    fn write_sweep_record(&self, record: &serde_json::Value) -> Result<()> {
        let directory = self.settings.runs_root.join("_sweeps");
        std::fs::create_dir_all(&directory)?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
        let name = format!("{}-{stamp}.json", self.namespace("agg").as_namespace());
        let path = directory.join(name);
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_string_pretty(record)?)?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    }

    fn proposer_channel(&self) -> String {
        self.adapter
            .spec()
            .channels
            .get("proposer")
            .map(|channel| channel.kind.clone())
            .unwrap_or_else(|| "phoenix".to_string())
    }

    fn proposer_model(&self) -> String {
        self.proposer.as_ref().model_id().unwrap_or_else(|| {
            self.adapter
                .spec()
                .channels
                .get("proposer")
                .map(|channel| channel.model.clone())
                .unwrap_or_default()
        })
    }

    fn selector_model(&self) -> String {
        match &self.selector {
            None => self.proposer_model(),
            Some(selector) => selector.model_id().unwrap_or_default(),
        }
    }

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
            let Some(selections) = summary
                .get("selections")
                .and_then(serde_json::Value::as_object)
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

    pub fn judge(&self) -> Result<(Vec<Scored>, Vec<Summary>)> {
        let selections = self.selections()?;
        let rows = judge_selections(self.adapter.clone(), &selections);
        let path = self.judged_path("judged.json");
        let merged = crate::judge::merge_rows(crate::judge::read_rows(&path), rows);
        crate::judge::write_rows(&path, &merged).map_err(|error| {
            HarnessError::Storage(format!("could not write judged.json: {error}"))
        })?;
        self.retract_regressions(&merged)?;
        let summaries = report::summarise(&merged);
        Ok((merged, summaries))
    }

    fn retract_regressions(&self, rows: &[Scored]) -> Result<()> {
        let mut base_fracs: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        for row in rows {
            if row.mode != "base" {
                continue;
            }
            if let Some(frac) = row.frac() {
                base_fracs
                    .entry(row.task_id.clone())
                    .or_default()
                    .push(frac);
            }
        }
        if base_fracs.is_empty() {
            return Ok(());
        }
        let mut retracted_by: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for row in rows {
            if row.mode != "agg" && row.mode != "seq" {
                continue;
            }
            let Some(adopted) = row.frac() else {
                continue;
            };
            let Some(bases) = base_fracs.get(&row.task_id) else {
                continue;
            };
            if bases.is_empty() {
                continue;
            }
            let base_mean = bases.iter().sum::<f64>() / bases.len() as f64;
            if adopted >= base_mean {
                continue;
            }
            let domain = self.adapter.domain_of(&row.task_id);
            let mut library = self.library(&row.mode, &domain);
            if library.retract_regression(&row.task_id, adopted, base_mean)? {
                retracted_by
                    .entry((row.mode.to_string(), domain))
                    .or_default()
                    .push(row.task_id.clone());
            }
        }
        for ((mode, domain), tasks) in retracted_by {
            tracing::info!(
                mode = %mode,
                domain = %domain,
                tasks = %tasks.join(", "),
                "retracted library entries that graded below their own base rollouts"
            );
        }
        Ok(())
    }

    pub fn judge_bases(&self) -> Result<Vec<Scored>> {
        let summaries = self.summaries()?;
        let rows = crate::judge::judge_bases(self.adapter.as_ref(), &summaries);
        let path = self.judged_path("base_judged.json");
        let merged = crate::judge::merge_rows(crate::judge::read_rows(&path), rows);
        crate::judge::write_rows(&path, &merged).map_err(|error| {
            HarnessError::Storage(format!("could not write base_judged.json: {error}"))
        })?;
        Ok(merged)
    }

    fn summaries(&self) -> Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();
        if !self.settings.runs_root.is_dir() {
            return Ok(out);
        }
        for entry in walkdir::WalkDir::new(&self.settings.runs_root)
            .sort_by_file_name()
            .into_iter()
            .filter_map(|entry| entry.ok())
        {
            if !entry.file_type().is_file() || entry.file_name() != "summary.json" {
                continue;
            }
            if let Ok(body) = std::fs::read_to_string(entry.path()) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
                    out.push(value);
                }
            }
        }
        Ok(out)
    }

    fn judged_path(&self, name: &str) -> PathBuf {
        self.settings
            .runs_root
            .join(self.namespace("agg").as_namespace())
            .join(name)
    }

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
