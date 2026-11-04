//! The Phoenix substrate: the Phoenix agent runtime as a solver substrate.
//!
//! It carries the Phoenix surface, materialises an editable tree into the text and the
//! components the runtime actually consumes, and runs one rollout under it.
//!
//! The trajectory is rendered into the shared grammar -- `[ACTION]`, `[OBSERVATION]`,
//! `[ASSISTANT]` -- so the evidence a proposer reads is the same shape whichever substrate
//! produced it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use phoenix_agent::{AgentRunner, AgentStreamEvent};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_models::ModelRouter;
use phoenix_storage_surrealdb::Store;

use crate::error::{HarnessError, Result};
use crate::spec::{Install, RunOutcome, RunRequest, Substrate};
use crate::surface::phoenix_surface;
use crate::tree::{self, HarnessTree, SurfaceSpec};

/// The Phoenix substrate.
pub struct PhoenixSubstrate {
    config: Config,
    store: Arc<Store>,
    models: ModelRouter,
    surface: SurfaceSpec,
    workspace_root: PathBuf,
    model: Option<String>,
}

impl PhoenixSubstrate {
    /// What one rollout's model calls cost, read back from the usage journal.
    ///
    /// The agent runtime records every provider call against its run id; a rollout that
    /// reports `0.0` without consulting it is claiming to have been free.
    async fn rollout_cost(&self, agent_run_id: Option<&str>) -> f64 {
        let Some(run_id) = agent_run_id else {
            return 0.0;
        };
        match self.store.usage_totals(Some(run_id.to_string())).await {
            Ok(totals) if totals.cost_micros > 0 => totals.cost_micros as f64 / 1_000_000.0,
            _ => 0.0,
        }
    }

    /// Build the substrate.
    ///
    /// The workspace root holds the throwaway directories the rollouts run in. The model is
    /// the runtime's default when none is given.
    pub fn new(
        config: Config,
        store: Arc<Store>,
        models: ModelRouter,
        workspace_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            config,
            store,
            models,
            surface: phoenix_surface(),
            workspace_root: workspace_root.into(),
            model: None,
        }
    }

    /// The model the rollouts use.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// The surface this substrate edits.
    pub fn surface(&self) -> &SurfaceSpec {
        &self.surface
    }

    /// The system prompt a tree produces.
    ///
    /// The always-on text comes first, then the components are advertised by name and
    /// description, so the model knows what it can invoke without paying for the bodies.
    pub fn compose_system_prompt(&self, tree: &HarnessTree) -> String {
        let mut parts: Vec<String> = Vec::new();
        for always_on in &self.surface.always_on {
            if let Some(body) = tree.get(always_on) {
                let body = body.trim();
                if !body.is_empty() {
                    parts.push(body.to_string());
                }
            }
        }
        let skills = &self.surface.skill_dir;
        let mut index: Vec<String> = Vec::new();
        for name in tree::skill_names(&self.surface, tree) {
            let front = tree
                .get(&format!("{skills}/{name}/SKILL.md"))
                .map(String::as_str)
                .unwrap_or("");
            let description = front
                .lines()
                .find_map(|line| line.strip_prefix("description:"))
                .map(|value| value.trim().to_string())
                .unwrap_or_else(|| "(no description)".to_string());
            index.push(format!("- `{name}`: {description}"));
        }
        if !index.is_empty() {
            parts.push(format!(
                "# AVAILABLE SKILLS\nLoad with the `skill` tool when the situation matches:\n{}",
                index.join("\n")
            ));
        }
        let mut subagent_index: Vec<String> = Vec::new();
        for name in tree::subagent_names(&self.surface, tree) {
            let front = tree
                .get(&format!("sub_agents/{name}/AGENT.md"))
                .map(String::as_str)
                .unwrap_or("");
            let description = front
                .lines()
                .find_map(|line| line.strip_prefix("description:"))
                .map(|value| value.trim().to_string())
                .unwrap_or_else(|| "(no description)".to_string());
            subagent_index.push(format!("- `{name}`: {description}"));
        }
        if !subagent_index.is_empty() {
            parts.push(format!(
                "# AVAILABLE SUBAGENTS\nDelegate with the `task` tool when the situation matches:\n{}",
                subagent_index.join("\n")
            ));
        }
        let scripts: Vec<String> = tree
            .keys()
            .filter_map(|rel| {
                rel.strip_prefix("scripts/")
                    .filter(|name| name.ends_with(".py"))
                    .map(str::to_string)
            })
            .collect();
        if !scripts.is_empty() {
            parts.push(format!(
                "# HELPER SCRIPTS\nAvailable in `scripts/`: {}\nRun with `python3 scripts/<name>.py`.",
                scripts.join(", ")
            ));
        }
        parts.join("\n\n")
    }

    /// The hooks a tree carries.
    ///
    /// The surface validates events in their snake_case spelling (`pre_tool_use`) while
    /// `HookConfig`'s serde accepts the variant name (`PreToolUse`); the entry is normalised
    /// through the crate's own lenient parser first, so a hooks file that passes validation
    /// does not silently lose its hooks at materialise time.
    fn hooks_of(&self, tree: &HarnessTree) -> Vec<phoenix_hooks::HookConfig> {
        let Some(file) = self.surface.hooks_file.as_deref() else {
            return Vec::new();
        };
        let Some(body) = tree.get(file) else {
            return Vec::new();
        };
        let Ok(document) = serde_json::from_str::<serde_json::Value>(body) else {
            return Vec::new();
        };
        let Some(entries) = document.get("hooks").and_then(serde_json::Value::as_array) else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| {
                let mut entry = entry.clone();
                let name = entry.get("event").and_then(serde_json::Value::as_str)?;
                let event = phoenix_hooks::HookEvent::parse(name)?;
                let canonical = serde_json::to_value(event).ok()?;
                if let Some(map) = entry.as_object_mut() {
                    map.insert("event".to_string(), canonical);
                }
                serde_json::from_value::<phoenix_hooks::HookConfig>(entry).ok()
            })
            .collect()
    }
}

#[async_trait]
impl Substrate for PhoenixSubstrate {
    fn name(&self) -> &str {
        "phoenix"
    }

    fn surface(&self) -> &SurfaceSpec {
        &self.surface
    }

    async fn materialise(&self, tree: &HarnessTree) -> Result<Install> {
        let staging = self
            .workspace_root
            .join("staging")
            .join(format!("install-{}", uuid_like()));
        std::fs::create_dir_all(&staging)?;
        tree::write_tree(&self.surface, tree, &staging, true)?;

        let mut skills: BTreeMap<String, String> = BTreeMap::new();
        for name in tree::skill_names(&self.surface, tree) {
            if let Some(body) = tree.get(&format!("{}/{name}/SKILL.md", self.surface.skill_dir)) {
                skills.insert(name, body.clone());
            }
        }
        let mut subagents: BTreeMap<String, String> = BTreeMap::new();
        for name in tree::subagent_names(&self.surface, tree) {
            if let Some(body) = tree.get(&format!("sub_agents/{name}/AGENT.md")) {
                subagents.insert(name, body.clone());
            }
        }

        Ok(Install {
            fingerprint: crate::report::harness_fingerprint(&staging),
            staging_dir: staging,
            system_prompt: self.compose_system_prompt(tree),
            skills,
            subagents,
            hooks: self.hooks_of(tree),
            extras: BTreeMap::new(),
        })
    }

    fn run_root(&self, run_id: &str) -> PathBuf {
        self.workspace_root
            .join("runs")
            .join(sanitize(run_id))
    }

    async fn execute(&self, request: &RunRequest, install: &Install) -> Result<RunOutcome> {
        let started = std::time::Instant::now();
        let run_dir = self.run_root(&request.run_id);
        std::fs::create_dir_all(&run_dir)?;

        let workspace = run_dir.join("workspace");
        std::fs::create_dir_all(&workspace)?;

        // The skills travel with the run: Phoenix discovers the project skills under
        // `<workspace>/.phoenix/skills`.
        let skill_root = workspace.join(".phoenix").join("skills");
        for (name, body) in &install.skills {
            let dir = skill_root.join(name);
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("SKILL.md"), body)?;
        }

        let mut config = self.config.clone();
        config.agent.system_prompt = Some(install.system_prompt.clone());
        if let Some(model) = &self.model {
            config.default_model = Some(model.clone());
        }

        let roots = vec![workspace.clone()];
        let tool_config = phoenix_tools::ToolPolicyConfig {
            roots: roots.clone(),
            hooks: install.hooks.clone(),
            ..Default::default()
        };
        let tools = phoenix_tools::ToolRegistry::with_policy(&tool_config)
            .map_err(HarnessError::Adapter)?;
        let runner = AgentRunner::new((*self.store).clone(), config, self.models.clone(), tools);

        let thread_id = ThreadId::new();
        self.store
            .create_thread(thread_id, Some("harness rollout"), None)
            .await?;

        let mut trajectory: Vec<String> = Vec::new();
        let mut deliverable = String::new();
        // The agent's own run id is what the usage journal is keyed on; capturing it lets the
        // rollout report what its model calls actually cost instead of a placeholder zero.
        let mut agent_run_id: Option<String> = None;
        let mut events = runner.execute_turn_stream(thread_id, request.task_ref.clone());
        while let Some(event) = events.recv().await {
            match event {
                AgentStreamEvent::Started { run_id, .. } => {
                    agent_run_id = Some(run_id);
                }
                AgentStreamEvent::TextDelta { text, .. } => {
                    deliverable.push_str(&text);
                }
                AgentStreamEvent::ToolCallStarted {
                    tool, arguments, ..
                } => {
                    let arguments =
                        serde_json::to_string(&arguments).unwrap_or_else(|_| "{}".to_string());
                    trajectory.push(format!("[ACTION] {tool}({arguments})"));
                }
                AgentStreamEvent::ToolCallCompleted {
                    tool,
                    is_error,
                    output,
                    ..
                } => {
                    let tag = if is_error {
                        "OBSERVATION ERROR"
                    } else {
                        "OBSERVATION"
                    };
                    trajectory.push(format!("[{tag}] {tool}: {output}"));
                }
                AgentStreamEvent::Error { message, .. } => {
                    trajectory.push(format!("[ERROR] {message}"));
                }
                AgentStreamEvent::Completed { .. } => {}
                _ => {}
            }
        }
        if !deliverable.trim().is_empty() {
            trajectory.push(format!("[ASSISTANT] {deliverable}"));
        }

        let rendered = if trajectory.is_empty() {
            "(no parseable events in trajectory)".to_string()
        } else {
            trajectory.join("\n")
        };
        std::fs::write(run_dir.join("trajectory.md"), &rendered)?;
        std::fs::write(run_dir.join("deliverable.md"), &deliverable)?;

        let mut files: Vec<PathBuf> = Vec::new();
        for entry in walkdir::WalkDir::new(&workspace)
            .sort_by_file_name()
            .into_iter()
            .filter_map(|entry| entry.ok())
        {
            if entry.file_type().is_file() {
                files.push(entry.path().to_path_buf());
            }
        }
        std::fs::write(
            run_dir.join("files.json"),
            serde_json::to_string_pretty(
                &files
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect::<Vec<_>>(),
            )
            .unwrap_or_default(),
        )?;

        Ok(RunOutcome {
            run_dir,
            deliverable,
            trajectory: rendered,
            files,
            cost_usd: self.rollout_cost(agent_run_id.as_deref()).await,
            wall_s: started.elapsed().as_secs_f64(),
        })
    }

    fn read_trajectory(&self, run_dir: &Path, _obs_trunc: usize) -> Result<String> {
        let path = run_dir.join("trajectory.md");
        if path.is_file() {
            return Ok(std::fs::read_to_string(&path)?);
        }
        Ok("(no parseable events in trajectory)".to_string())
    }

    async fn preflight(&self) -> Result<()> {
        if self.models.default_model().is_none() && self.model.is_none() {
            return Err(HarnessError::Substrate(
                "no default model is configured; set `default_model` in phoenix.toml or pass one \
                 explicitly"
                    .to_string(),
            ));
        }
        Ok(())
    }
}

/// A short unique suffix, so two installs never collide.
fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}{count:x}")
}

/// Make a run id safe to use as a path segment.
fn sanitize(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("run");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::HarnessTree;

    fn substrate() -> PhoenixSubstrate {
        let config = Config::default();
        let store = Arc::new(Store::new(Path::new(":memory:")).expect("a store"));
        let registry = phoenix_models::ModelRegistry::build(&[], &[]);
        PhoenixSubstrate::new(
            config,
            store,
            ModelRouter::new(Vec::new(), registry, None, None),
            std::env::temp_dir().join("phoenix-harness-test"),
        )
    }

    #[test]
    fn the_system_prompt_carries_the_always_on_text_and_the_skill_index() {
        let substrate = substrate();
        let tree = HarnessTree::from([
            (
                "systemprompt.md".to_string(),
                "You are Phoenix.".to_string(),
            ),
            (
                "skills/doc_review/SKILL.md".to_string(),
                "---\nname: doc_review\ndescription: Review a document\n---\nBody".to_string(),
            ),
        ]);
        let prompt = substrate.compose_system_prompt(&tree);
        assert!(prompt.contains("You are Phoenix."));
        assert!(prompt.contains("AVAILABLE SKILLS"));
        assert!(prompt.contains("doc_review"));
    }

    #[test]
    fn the_hooks_of_a_tree_are_read() {
        let substrate = substrate();
        let tree = HarnessTree::from([(
            "phoenix-hooks.json".to_string(),
            "{\"hooks\": [{\"event\": \"pre_tool_use\", \"command\": \"echo hi\"}]}".to_string(),
        )]);
        let hooks = substrate.hooks_of(&tree);
        assert_eq!(hooks.len(), 1);
        assert_eq!(hooks[0].command, "echo hi");
    }

    #[test]
    fn a_malformed_hooks_file_yields_no_hooks() {
        let substrate = substrate();
        let tree = HarnessTree::from([("phoenix-hooks.json".to_string(), "not json".to_string())]);
        assert!(substrate.hooks_of(&tree).is_empty());
    }
}
