use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::tree::{HarnessTree, SurfaceSpec};

pub const CHANNELS: &[&str] = &["phoenix", "opencode", "codex", "demo"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSpec {
    pub kind: String,
    pub model: String,
    pub effort: String,
    pub steps: usize,
    pub timeout: u64,
}

impl ChannelSpec {
    pub fn new(kind: impl Into<String>, model: impl Into<String>) -> Result<Self> {
        let kind = kind.into();
        if !CHANNELS.contains(&kind.as_str()) {
            return Err(HarnessError::Config(format!(
                "unknown channel {kind:?}; expected one of {CHANNELS:?}"
            )));
        }
        Ok(Self {
            kind,
            model: model.into(),
            effort: "high".to_string(),
            steps: 120,
            timeout: 3600,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchPrompts {
    pub work: String,
    pub domain_word: String,
    pub inv_levers: String,
    pub dom_levers: String,
    pub yardstick: String,
    pub deliverable_word: String,
    pub domain_guidance: String,
    pub selection_checks: String,
    pub selection_lead: String,
    pub selection_conformance: String,
    pub prompt_pack: String,
}

impl Default for BenchPrompts {
    fn default() -> Self {
        Self {
            work: String::new(),
            domain_word: "domain".to_string(),
            inv_levers: String::new(),
            dom_levers: String::new(),
            yardstick: String::new(),
            deliverable_word: "deliverable".to_string(),
            domain_guidance: String::new(),
            selection_checks: String::new(),
            selection_lead: String::new(),
            selection_conformance: "full".to_string(),
            prompt_pack: "adapt".to_string(),
        }
    }
}

impl BenchPrompts {
    const FORBIDDEN: &'static [&'static str] =
        &["benchmark", "evaluation", "grader", "rubric", "score"];

    pub fn validate(&self) -> Result<()> {
        if self.prompt_pack != "adapt" && self.prompt_pack != "tts" {
            return Err(HarnessError::Config(format!(
                "BenchPrompts.prompt_pack must be 'adapt' or 'tts', got {:?}",
                self.prompt_pack
            )));
        }
        let visible: [(&str, &str); 6] = [
            ("work", &self.work),
            ("inv_levers", &self.inv_levers),
            ("dom_levers", &self.dom_levers),
            ("yardstick", &self.yardstick),
            ("domain_guidance", &self.domain_guidance),
            ("selection_checks", &self.selection_checks),
        ];
        for (name, value) in visible {
            let low = value.to_lowercase();
            for bad in Self::FORBIDDEN {
                if low.contains(bad) {
                    return Err(HarnessError::Config(format!(
                        "BenchPrompts.{name} must describe the WORK, not its measurement (found \
                         {bad:?}). Say what the practitioner needs."
                    )));
                }
            }
        }
        Ok(())
    }
}

pub const INSTALL_MODES: &[&str] = &[
    "phoenix_native",
    "workspace_agents_md",
    "home_dir_jinja",
    "workspace_config",
    "codex_root",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchSpec {
    pub name: String,
    pub runs_root: PathBuf,
    pub install_mode: InstallMode,
    pub prompts: BenchPrompts,
    pub channels: BTreeMap<String, ChannelSpec>,
    pub domain_word: String,
    pub leak_globs: Vec<String>,
    pub allow_subagents: bool,
    pub reserved_scripts: Vec<String>,
    pub proposer_deliverables: String,
    pub state_deliverable: bool,
    pub obs_trunc: usize,
}

impl BenchSpec {
    pub fn validate(&self) -> Result<()> {
        if self.proposer_deliverables != "contents" && self.proposer_deliverables != "names" {
            return Err(HarnessError::Config(format!(
                "BenchSpec.proposer_deliverables must be 'contents' or 'names', got {:?}",
                self.proposer_deliverables
            )));
        }
        for role in ["proposer", "selector"] {
            if !self.channels.contains_key(role) {
                return Err(HarnessError::Config(format!(
                    "BenchSpec.channels must define {role:?}"
                )));
            }
        }
        if self.obs_trunc < 10_000 {
            return Err(HarnessError::Config(format!(
                "obs_trunc={} is in the range that fabricates defects; use >= 10_000 (default \
                 50_000)",
                self.obs_trunc
            )));
        }
        let bad: Vec<&String> = self
            .reserved_scripts
            .iter()
            .filter(|name| name.contains('/') || !name.ends_with(".py"))
            .collect();
        if !bad.is_empty() {
            return Err(HarnessError::Config(format!(
                "BenchSpec.reserved_scripts takes bare .py BASENAMES, not paths: {bad:?}"
            )));
        }
        self.prompts.validate()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunView {
    pub label: String,
    pub run_id: String,
    pub run_dir: PathBuf,
    pub ok: bool,
    pub delivered: bool,
    /// AL-06: the summed cost of priced observations only.
    pub cost_usd: f64,
    /// True when at least one observation had no known price; the report JSON
    /// must not present `cost_usd: 0` as a measured free rollout.
    #[serde(default)]
    pub cost_unknown: bool,
    pub wall_s: f64,
    pub error: String,
}

impl RunView {
    pub fn dead(
        label: impl Into<String>,
        run_id: impl Into<String>,
        run_dir: PathBuf,
        error: impl Into<String>,
    ) -> Self {
        Self {
            label: label.into(),
            run_id: run_id.into(),
            run_dir,
            ok: false,
            delivered: false,
            cost_usd: 0.0,
            // A dead run produced no cost observation at all.
            cost_unknown: true,
            wall_s: 0.0,
            error: error.into(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Score {
    pub n_passed: Option<u64>,
    pub n_criteria: Option<u64>,
    pub all_pass: bool,
    pub raw: serde_json::Value,
}

impl Score {
    pub fn graded(&self) -> bool {
        self.n_criteria.map(|count| count > 0).unwrap_or(false)
    }

    pub fn frac(&self) -> Option<f64> {
        match (self.n_passed, self.n_criteria) {
            (Some(passed), Some(total)) if total > 0 => Some(passed as f64 / total as f64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    PhoenixNative,
    WorkspaceAgentsMd,
    HomeDirJinja,
    WorkspaceConfig,
    CodexRoot,
}

impl InstallMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            InstallMode::PhoenixNative => "phoenix_native",
            InstallMode::WorkspaceAgentsMd => "workspace_agents_md",
            InstallMode::HomeDirJinja => "home_dir_jinja",
            InstallMode::WorkspaceConfig => "workspace_config",
            InstallMode::CodexRoot => "codex_root",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "phoenix_native" => Some(InstallMode::PhoenixNative),
            "workspace_agents_md" => Some(InstallMode::WorkspaceAgentsMd),
            "home_dir_jinja" => Some(InstallMode::HomeDirJinja),
            "workspace_config" => Some(InstallMode::WorkspaceConfig),
            "codex_root" => Some(InstallMode::CodexRoot),
            _ => None,
        }
    }
}

impl std::fmt::Display for InstallMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Install {
    pub staging_dir: PathBuf,
    pub fingerprint: String,
    pub system_prompt: String,
    pub skills: BTreeMap<String, String>,
    pub subagents: BTreeMap<String, String>,
    pub hooks: Vec<phoenix_hooks::HookConfig>,
    pub extras: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub task_ref: String,
    pub run_id: String,
    pub timeout: u64,
}

#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub run_dir: PathBuf,
    pub deliverable: String,
    pub trajectory: String,
    pub files: Vec<PathBuf>,
    /// Sum over priced observations only (AL-06).
    pub cost_usd: f64,
    pub cost_unknown: bool,
    pub wall_s: f64,
}

#[derive(Debug, Clone)]
pub struct RunExecution {
    pub run_dir: PathBuf,
    pub cost_usd: f64,
    pub cost_unknown: bool,
    pub wall_s: f64,
}

#[async_trait]
pub trait Substrate: Send + Sync {
    fn name(&self) -> &str;

    fn surface(&self) -> &SurfaceSpec;

    async fn materialise(&self, tree: &HarnessTree) -> Result<Install>;

    fn run_root(&self, run_id: &str) -> PathBuf;

    async fn execute(&self, request: &RunRequest, install: &Install) -> Result<RunOutcome>;

    fn read_trajectory(&self, run_dir: &Path, obs_trunc: usize) -> Result<String>;

    async fn preflight(&self) -> Result<()> {
        Ok(())
    }
}

#[async_trait]
pub trait BenchmarkAdapter: Send + Sync {
    fn spec(&self) -> &BenchSpec;

    fn substrate(&self) -> &dyn Substrate;

    fn tasks(&self, split: &str) -> Vec<String>;

    fn domain_of(&self, task_id: &str) -> String;

    fn task_prompt(&self, task_id: &str) -> String;

    fn prompts_for(&self, task_id: &str) -> BenchPrompts {
        let _ = task_id;
        self.spec().prompts.clone()
    }

    fn task_files(&self, task_id: &str) -> Option<PathBuf> {
        let _ = task_id;
        None
    }

    async fn execute(
        &self,
        task_id: &str,
        harness_dir: Option<&Path>,
        run_id: &str,
        timeout: Option<u64>,
    ) -> Result<RunExecution>;

    async fn execute_many(
        &self,
        task_id: &str,
        harness_dir: Option<&Path>,
        run_ids: &[String],
        timeout: Option<u64>,
    ) -> Result<Vec<RunExecution>> {
        let mut out = Vec::with_capacity(run_ids.len());
        for run_id in run_ids {
            out.push(self.execute(task_id, harness_dir, run_id, timeout).await?);
        }
        Ok(out)
    }

    fn delivered(&self, run_dir: &Path) -> bool;

    fn trajectory(&self, run_dir: &Path, obs_trunc: usize) -> String;

    fn deliverable_text(&self, run_dir: &Path) -> String;

    fn deliverable_files(&self, run_dir: &Path) -> BTreeMap<String, String> {
        let text = self.deliverable_text(run_dir);
        if text.trim().is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([("deliverable".to_string(), text)])
        }
    }

    fn deliverable_listing(&self, run_dir: &Path) -> Vec<String> {
        self.deliverable_files(run_dir).keys().cloned().collect()
    }

    fn deliverable_assets(&self, run_dir: &Path) -> Vec<PathBuf> {
        let _ = run_dir;
        Vec::new()
    }

    fn deliverable_images(&self, run_dir: &Path) -> Vec<PathBuf> {
        let _ = run_dir;
        Vec::new()
    }

    fn artifacts_intact(&self, run_dir: &Path) -> bool {
        let _ = run_dir;
        true
    }

    fn base_harness(&self) -> PathBuf;

    fn validate_tree(&self, tree: &HarnessTree) -> Result<()> {
        let _ = tree;
        Ok(())
    }

    fn score(&self, run_dir: &Path, task_id: &str) -> Option<Score> {
        let _ = (run_dir, task_id);
        None
    }

    fn reference_domain_order(&self) -> Option<Vec<String>> {
        None
    }

    fn preflight(&self) -> Result<()> {
        Ok(())
    }
}

pub fn resolve_prompts(adapter: &dyn BenchmarkAdapter, task_id: &str) -> BenchPrompts {
    adapter.prompts_for(task_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_that_names_the_grader_is_refused() {
        let prompts = BenchPrompts {
            work: "the grader wants a spreadsheet".to_string(),
            ..Default::default()
        };
        let error = prompts.validate().unwrap_err();
        assert!(error.to_string().contains("grader"));
    }

    #[test]
    fn a_clean_prompt_validates() {
        let prompts = BenchPrompts {
            work: "Reconcile the payroll ledger against the bank statement.".to_string(),
            ..Default::default()
        };
        prompts.validate().unwrap();
    }

    #[test]
    fn a_small_truncation_is_refused() {
        let spec = BenchSpec {
            name: "demo".to_string(),
            runs_root: PathBuf::from("runs"),
            install_mode: InstallMode::PhoenixNative,
            prompts: BenchPrompts::default(),
            channels: BTreeMap::from([
                (
                    "proposer".to_string(),
                    ChannelSpec::new("phoenix", "demo-model").unwrap(),
                ),
                (
                    "selector".to_string(),
                    ChannelSpec::new("phoenix", "demo-model").unwrap(),
                ),
            ]),
            domain_word: "domain".to_string(),
            leak_globs: Vec::new(),
            allow_subagents: true,
            reserved_scripts: Vec::new(),
            proposer_deliverables: "contents".to_string(),
            state_deliverable: false,
            obs_trunc: 100,
        };
        let error = spec.validate().unwrap_err();
        assert!(error.to_string().contains("fabricates defects"));
    }
}
