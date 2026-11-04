//! The benchmark seam: everything a benchmark must supply, and nothing more.
//!
//! Three axes stay separate -- the **method** (recursion, prompts, selection, library), the
//! **substrate** (the agent framework a solver rollout runs under) and the **benchmark** (a
//! [`BenchSpec`] value plus an [`BenchmarkAdapter`]). A [`ChannelSpec`] describes the
//! proposer/selector channel, which is independent of both.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::{HarnessError, Result};
use crate::tree::{HarnessTree, SurfaceSpec};

/// The channels the method can drive an improving session through.
pub const CHANNELS: &[&str] = &["phoenix", "opencode", "codex", "demo"];

/// How to reach one model, on one proposer/selector channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSpec {
    /// The channel kind: `phoenix`, `opencode` or `codex`.
    pub kind: String,
    /// The model id. On the `phoenix` channel this is a Phoenix model id.
    pub model: String,
    /// The reasoning effort, when the channel supports one.
    pub effort: String,
    /// The maximum number of steps one session may take.
    pub steps: usize,
    /// The wall-clock budget of one session, in seconds.
    pub timeout: u64,
}

impl ChannelSpec {
    /// Build a channel specification, refusing an unknown channel.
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

/// The benchmark-shaped text the shared prompts interpolate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchPrompts {
    /// What the work is.
    pub work: String,
    /// The word for the practice area: "domain", "finance", "legal".
    pub domain_word: String,
    /// The levers the invariant dimension may pull.
    pub inv_levers: String,
    /// The levers the domain dimension may pull.
    pub dom_levers: String,
    /// What good process looks like here.
    pub yardstick: String,
    /// The word for the artefact the work produces.
    pub deliverable_word: String,
    /// Extra guidance about the domain and the task shape.
    pub domain_guidance: String,
    /// What correctness means for this artefact family.
    pub selection_checks: String,
    /// The criterion that leads the selection order.
    pub selection_lead: String,
    /// `full`, `value_only` or `none`: how strictly the selection enforces conformance.
    pub selection_conformance: String,
    /// Which prompt pack to use: `adapt` or `tts`.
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
    /// The words a prompt must never contain: they describe the *measurement* of the work,
    /// not the work itself.
    const FORBIDDEN: &'static [&'static str] =
        &["benchmark", "evaluation", "grader", "rubric", "score"];

    /// Validate the profile.
    ///
    /// A prompt that names a rubric leaks the answer key into the improvement loop, so the
    /// check is a hard refusal rather than a warning.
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

/// The delivery channels the always-on text can use.
///
/// The upstream method defines the same four non-Phoenix channels for the OpenCode and
/// Codex substrates, and they are implemented here: `workspace_agents_md`, `home_dir_jinja`,
/// `workspace_config` and `codex_root`, alongside `phoenix_native`. The upstream surfaces
/// are carried as *prompt* data; the delivery channels are implemented.
pub const INSTALL_MODES: &[&str] = &[
    "phoenix_native",
    "workspace_agents_md",
    "home_dir_jinja",
    "workspace_config",
    "codex_root",
];

/// Static description of one (benchmark, substrate) cell. A value, not a code path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchSpec {
    /// The benchmark name. It enters every run namespace.
    pub name: String,
    /// Where the runs live.
    pub runs_root: PathBuf,
    /// The delivery channel for the always-on text.
    pub install_mode: InstallMode,
    /// The benchmark-shaped prompt profile.
    pub prompts: BenchPrompts,
    /// The channels, keyed by role (`proposer`, `selector`).
    pub channels: BTreeMap<String, ChannelSpec>,
    /// The word for the practice area.
    pub domain_word: String,
    /// The paths that must never reach a model.
    pub leak_globs: Vec<String>,
    /// Whether sub-agents are available.
    pub allow_subagents: bool,
    /// Scripts the runtime already provides.
    pub reserved_scripts: Vec<String>,
    /// `contents` or `names`: what a proposer may see of a produced artefact.
    pub proposer_deliverables: String,
    /// Whether the benchmark's deliverable is the state of a workspace rather than a file.
    pub state_deliverable: bool,
    /// The per-observation truncation. A small value fabricates defects.
    pub obs_trunc: usize,
}

impl BenchSpec {
    /// Validate the specification.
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

/// What the method knows about one finished rollout. It never carries a score.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunView {
    /// The label the rollout is known by inside its mode.
    pub label: String,
    /// The run id, unique per (namespace, label).
    pub run_id: String,
    /// Where the run wrote its artefacts.
    pub run_dir: PathBuf,
    /// Whether the run finished.
    pub ok: bool,
    /// Whether the run produced the artefact the task asked for.
    pub delivered: bool,
    /// What the run cost.
    pub cost_usd: f64,
    /// How long the run took.
    pub wall_s: f64,
    /// Why it failed, when it did.
    pub error: String,
}

impl RunView {
    /// A rollout that died before producing anything.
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
            wall_s: 0.0,
            error: error.into(),
        }
    }
}

/// One judged run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Score {
    /// The criteria that passed.
    pub n_passed: Option<u64>,
    /// The criteria that were checked.
    pub n_criteria: Option<u64>,
    /// Whether every criterion passed.
    pub all_pass: bool,
    /// The judge's own record.
    pub raw: serde_json::Value,
}

impl Score {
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
}

/// How the editable tree reaches the agent.
///
/// Only the modes that are actually implemented are accepted: a mode that a caller names but
/// no substrate honours would silently change what the agent receives, which is exactly the
/// kind of quiet difference this method exists to remove.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    /// The tree is staged as Phoenix-native files: the always-on text becomes the system
    /// prompt, the skills land in the project's skill directory, and the hooks are installed
    /// into the tool registry's policy.
    PhoenixNative,
    /// The tree is staged as an OpenCode workspace: the always-on text is appended to
    /// `AGENTS.md`, the skills and sub-agents go under `.opencode/`, and the helper scripts
    /// stay at the root.
    WorkspaceAgentsMd,
    /// The tree is composed into a single Jinja prompt template at `_composed/prompt.j2`,
    /// for a container agent that renders it with the task instruction substituted at the
    /// very end.
    HomeDirJinja,
    /// The tree is staged as an OpenCode workspace configuration: the always-on text is
    /// composed into the configuration, and the tool gate is written alongside it.
    WorkspaceConfig,
    /// The tree is staged at the workspace root, which is where the Codex CLI looks for
    /// `AGENTS.md`, `.agents`, `scripts` and `.codex`.
    CodexRoot,
}

impl InstallMode {
    /// The on-disk token.
    pub fn as_str(&self) -> &'static str {
        match self {
            InstallMode::PhoenixNative => "phoenix_native",
            InstallMode::WorkspaceAgentsMd => "workspace_agents_md",
            InstallMode::HomeDirJinja => "home_dir_jinja",
            InstallMode::WorkspaceConfig => "workspace_config",
            InstallMode::CodexRoot => "codex_root",
        }
    }

    /// Parse an on-disk token.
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

/// A materialised harness ready for a launcher.
#[derive(Debug, Clone)]
pub struct Install {
    /// Where the staged tree lives.
    pub staging_dir: PathBuf,
    /// A digest of the *source* tree the staging was built from.
    pub fingerprint: String,
    /// The always-on text, ready to be injected.
    pub system_prompt: String,
    /// The skills carried by this install.
    pub skills: BTreeMap<String, String>,
    /// The sub-agents carried by this install.
    pub subagents: BTreeMap<String, String>,
    /// The hook configurations carried by this install.
    pub hooks: Vec<phoenix_hooks::HookConfig>,
    /// Anything the substrate needs and the tree does not carry.
    ///
    /// A `file:<rel>` key names an integration file that rides along with the staged tree.
    pub extras: BTreeMap<String, String>,
}

/// One execution request handed to a substrate.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// The task to run.
    pub task_ref: String,
    /// The id of this run.
    pub run_id: String,
    /// The wall-clock budget, in seconds.
    pub timeout: u64,
}

/// What a finished rollout left behind.
#[derive(Debug, Clone)]
pub struct RunOutcome {
    /// Where the rollout wrote its artefacts.
    pub run_dir: PathBuf,
    /// The artefact the task asked for, as text.
    pub deliverable: String,
    /// The trajectory, in the shared grammar.
    pub trajectory: String,
    /// The files the rollout produced.
    pub files: Vec<PathBuf>,
    /// What the run cost.
    pub cost_usd: f64,
    /// How long the run took.
    pub wall_s: f64,
}

/// One finished rollout, as the method sees it: where it landed and what it spent.
///
/// The cost and the wall clock are first-class because the ledger's identity claim (`R = 4k`)
/// is checked against counts, but its *spend* claim is only meaningful when the rollouts carry
/// what they actually cost. A rollout that reports `0.0` is claiming to have been free, which
/// is a lie every downstream budget analysis inherits.
#[derive(Debug, Clone)]
pub struct RunExecution {
    /// Where the rollout wrote its artefacts.
    pub run_dir: PathBuf,
    /// What the run cost.
    pub cost_usd: f64,
    /// How long the run took.
    pub wall_s: f64,
}

/// The agent framework a solver rollout runs under.
#[async_trait]
pub trait Substrate: Send + Sync {
    /// The substrate name. It enters every run namespace.
    fn name(&self) -> &str;

    /// The editable surface of this substrate.
    fn surface(&self) -> &SurfaceSpec;

    /// Stage an editable tree as substrate-native files.
    async fn materialise(&self, tree: &HarnessTree) -> Result<Install>;

    /// Where a run with this id writes its artefacts, before it has run.
    ///
    /// The completion markers that memoize a rollout live beside the artefacts, so the
    /// adapter must be able to address the run's directory without executing it.
    fn run_root(&self, run_id: &str) -> PathBuf;

    /// Run one rollout under an installed harness.
    async fn execute(&self, request: &RunRequest, install: &Install) -> Result<RunOutcome>;

    /// Render a finished run's trajectory into the shared grammar.
    fn read_trajectory(&self, run_dir: &Path, obs_trunc: usize) -> Result<String>;

    /// Health checks before money is spent.
    async fn preflight(&self) -> Result<()> {
        Ok(())
    }
}

/// Implement these and the whole method works. Nothing here is method logic.
///
/// Every hook has a default that is correct for a benchmark whose deliverable is a single
/// text artefact, so a small adapter only overrides what it actually has.
#[async_trait]
pub trait BenchmarkAdapter: Send + Sync {
    /// The static description of this cell.
    fn spec(&self) -> &BenchSpec;

    /// The framework the solver runs under.
    fn substrate(&self) -> &dyn Substrate;

    /// The task ids for a split. The order is stable: the library state must be reproducible.
    fn tasks(&self, split: &str) -> Vec<String>;

    /// The grouping unit: practice area, occupation, role or sector.
    fn domain_of(&self, task_id: &str) -> String;

    /// The task as the agent received it, with the criteria and the expected output stripped.
    fn task_prompt(&self, task_id: &str) -> String;

    /// The prompt profile for one task.
    ///
    /// A benchmark whose tasks differ in shape -- a spreadsheet against a memo -- overrides
    /// this. The default is the benchmark's own profile.
    fn prompts_for(&self, task_id: &str) -> BenchPrompts {
        let _ = task_id;
        self.spec().prompts.clone()
    }

    /// The source material the work was done against, when there is one.
    fn task_files(&self, task_id: &str) -> Option<PathBuf> {
        let _ = task_id;
        None
    }

    /// Run one rollout and return where it landed and what it spent.
    ///
    /// `harness_dir = None` means the unmodified base harness.
    async fn execute(
        &self,
        task_id: &str,
        harness_dir: Option<&Path>,
        run_id: &str,
        timeout: Option<u64>,
    ) -> Result<RunExecution>;

    /// Run several rollouts of the same task, natively batched when the substrate can.
    ///
    /// The default runs them one by one. A substrate that can batch -- because its launcher
    /// takes a list of run ids -- overrides this and saves a process per rollout.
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

    /// Whether the rollout produced the artefact the task asked for.
    fn delivered(&self, run_dir: &Path) -> bool;

    /// The trajectory, in the shared `[ACTION]` / `[OBSERVATION]` grammar.
    fn trajectory(&self, run_dir: &Path, obs_trunc: usize) -> String;

    /// The artefact as text, extracted from agent-authored bytes only.
    fn deliverable_text(&self, run_dir: &Path) -> String;

    /// The artefacts of one run, as `file name -> extracted text`.
    ///
    /// The default is the single text artefact. A benchmark whose deliverable is a set of
    /// files overrides this, and the evidence tree then carries one entry per file.
    fn deliverable_files(&self, run_dir: &Path) -> BTreeMap<String, String> {
        let text = self.deliverable_text(run_dir);
        if text.trim().is_empty() {
            BTreeMap::new()
        } else {
            BTreeMap::from([("deliverable".to_string(), text)])
        }
    }

    /// The names of the files one run produced, without their contents.
    ///
    /// Only consulted when the benchmark sets `proposer_deliverables = "names"`, where the
    /// contents are deliberately withheld from the proposer.
    fn deliverable_listing(&self, run_dir: &Path) -> Vec<String> {
        self.deliverable_files(run_dir).keys().cloned().collect()
    }

    /// The binary originals of the artefacts, for the rendered evidence the chooser sees.
    fn deliverable_assets(&self, run_dir: &Path) -> Vec<PathBuf> {
        let _ = run_dir;
        Vec::new()
    }

    /// The images inside the artefact set, for the rendered evidence the chooser sees.
    fn deliverable_images(&self, run_dir: &Path) -> Vec<PathBuf> {
        let _ = run_dir;
        Vec::new()
    }

    /// Whether the artefacts a run produced are still the ones that were scored.
    ///
    /// The resume path checks this before it reuses a cached selection: a run whose artefacts
    /// have changed since it was selected is not the run that was selected.
    fn artifacts_intact(&self, run_dir: &Path) -> bool {
        let _ = run_dir;
        true
    }

    /// The directory holding the unmodified tree this benchmark starts from.
    fn base_harness(&self) -> PathBuf;

    /// Benchmark-specific harness invariants.
    ///
    /// The message is fed back to the proposer verbatim as retry feedback, so it must be
    /// actionable prose.
    fn validate_tree(&self, tree: &HarnessTree) -> Result<()> {
        let _ = tree;
        Ok(())
    }

    /// Judge one run. `None` means the judge failed, which is not a zero.
    fn score(&self, run_dir: &Path, task_id: &str) -> Option<Score> {
        let _ = (run_dir, task_id);
        None
    }

    /// The frozen domain order, when the benchmark has one.
    fn reference_domain_order(&self) -> Option<Vec<String>> {
        None
    }

    /// Health checks before money is spent.
    fn preflight(&self) -> Result<()> {
        Ok(())
    }
}

/// Resolve the prompt profile for a task.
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
