//! The OpenCode substrate: the OpenCode agent framework as a solver substrate.
//!
//! It carries the OpenCode surface, the three install modes, the bun-run CLI contract, and
//! the one OpenCode event-stream renderer. The install modes are different delivery channels
//! for the always-on text and are not interchangeable: changing the one a benchmark uses
//! moves that benchmark's baseline.
//!
//! * `workspace_agents_md` -- the always-on text is appended to `AGENTS.md`; the skills and
//!   sub-agents go under `.opencode/`; the helper scripts stay at the root.
//! * `home_dir_jinja` -- the always-on text and the component index are composed into one
//!   Jinja template at `_composed/prompt.j2`, for a container agent that renders it.
//! * `workspace_config` -- the composition is rendered into the workspace configuration
//!   alongside the tool gate.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use serde_json::Value;
use tokio::process::Command;

use crate::error::{HarnessError, Result};
use crate::spec::{Install, InstallMode, RunOutcome, RunRequest, Substrate};
use crate::surface::opencode_surface;
use crate::tree::{self, HarnessTree, SurfaceSpec};

/// The ceiling on the solver's output tokens.
pub const OUTPUT_TOKEN_MAX: u32 = 64_000;

/// The placeholder the container agent substitutes the task instruction into.
const JINJA_PLACEHOLDER: &str = "{{ instruction }}";

/// The OpenCode substrate.
pub struct OpenCodeSubstrate {
    /// The upstream OpenCode checkout, which is run from source through bun.
    pub opencode_dir: PathBuf,
    /// The bun binary.
    pub bun: PathBuf,
    /// Where the throwaway workspaces live.
    pub workspace_root: PathBuf,
    /// The model the rollouts use.
    pub model: Option<String>,
    /// The model variant, when the deployment pins one.
    pub variant: Option<String>,
    /// The agent to run under. Empty means the provider prompt.
    pub agent: String,
    /// The delivery channel for the always-on text.
    pub install_mode: InstallMode,
    surface: SurfaceSpec,
}

impl OpenCodeSubstrate {
    /// Build the substrate.
    pub fn new(
        opencode_dir: impl Into<PathBuf>,
        bun: impl Into<PathBuf>,
        workspace_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            opencode_dir: opencode_dir.into(),
            bun: bun.into(),
            workspace_root: workspace_root.into(),
            model: None,
            variant: None,
            agent: String::new(),
            install_mode: InstallMode::WorkspaceAgentsMd,
            surface: opencode_surface(),
        }
    }

    /// The model the rollouts use.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// The model variant.
    pub fn with_variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// The agent to run under.
    pub fn with_agent(mut self, agent: impl Into<String>) -> Self {
        self.agent = agent.into();
        self
    }

    /// The delivery channel for the always-on text.
    pub fn with_install_mode(mut self, mode: InstallMode) -> Self {
        self.install_mode = mode;
        self
    }

    /// The reference argv.
    ///
    /// The upstream checkout runs from source through bun: there is no `opencode` binary in
    /// the contract. With an empty agent, the rendered `AGENTS.md` appends to the provider
    /// prompt.
    pub fn run_argv(
        &self,
        prompt: &str,
        workspace: &Path,
        model: &str,
        title: &str,
    ) -> Vec<String> {
        let mut argv = vec![
            self.bun.to_string_lossy().into_owned(),
            "run".to_string(),
            "--cwd".to_string(),
            self.opencode_dir
                .join("packages")
                .join("opencode")
                .to_string_lossy()
                .into_owned(),
            "--conditions=browser".to_string(),
            "src/index.ts".to_string(),
            "run".to_string(),
            prompt.to_string(),
            "--dir".to_string(),
            workspace.to_string_lossy().into_owned(),
            "--model".to_string(),
            model.to_string(),
            "--title".to_string(),
            title.to_string(),
            "--format".to_string(),
            "json".to_string(),
        ];
        if !self.agent.is_empty() {
            argv.push("--agent".to_string());
            argv.push(self.agent.clone());
        }
        if let Some(variant) = &self.variant {
            argv.push("--variant".to_string());
            argv.push(variant.clone());
        }
        argv
    }

    /// The reference permission fence and output-token ceiling.
    ///
    /// Without `OPENCODE_PERMISSION` the session auto-rejects reads of its own working
    /// tree, so the fence is not optional.
    pub fn run_env(
        &self,
        base_env: &BTreeMap<String, String>,
        workspace: &Path,
        extra_allowed: &[PathBuf],
    ) -> BTreeMap<String, String> {
        let mut allow = serde_json::Map::new();
        allow.insert("*".to_string(), Value::String("deny".to_string()));
        allow.insert(
            workspace.to_string_lossy().into_owned(),
            Value::String("allow".to_string()),
        );
        allow.insert(
            format!("{}/**", workspace.to_string_lossy()),
            Value::String("allow".to_string()),
        );
        for root in extra_allowed {
            allow.insert(
                root.to_string_lossy().into_owned(),
                Value::String("allow".to_string()),
            );
            allow.insert(
                format!("{}/**", root.to_string_lossy()),
                Value::String("allow".to_string()),
            );
        }
        let mut env = base_env.clone();
        env.insert(
            "OPENCODE_PERMISSION".to_string(),
            serde_json::to_string(&Value::Object(allow)).unwrap_or_default(),
        );
        env.insert(
            "OPENCODE_EXPERIMENTAL_OUTPUT_TOKEN_MAX".to_string(),
            OUTPUT_TOKEN_MAX.to_string(),
        );
        env
    }
}

/// Enforce the Jinja invariant for a composed `home_dir_jinja` template.
///
/// Exactly one `{{ instruction }}` placeholder, at the very end, and no other brace pair
/// anywhere: the composed prompt is rendered with `StrictUndefined`, so a literal
/// placeholder in the always-on text would inject the task twice, and any other brace pair
/// kills the job before the trial starts.
pub fn assert_jinja_safe(composed: &str) -> Result<()> {
    let count = composed.matches(JINJA_PLACEHOLDER).count();
    if count != 1 {
        return Err(HarnessError::Substrate(format!(
            "the composed template must contain the '{JINJA_PLACEHOLDER}' placeholder exactly once \
             (found {count}); the agent renders it with StrictUndefined and substitutes the task \
             instruction there, so a literal placeholder in always-on text would inject the task \
             twice"
        )));
    }
    let without = composed.replacen(JINJA_PLACEHOLDER, "", 1);
    if let Some(found) = find_brace_pair(&without) {
        return Err(HarnessError::Substrate(format!(
            "always-on text or a skill/subagent description contains a Jinja brace pair ({found:?}); \
             the composed prompt template renders with StrictUndefined, so any braces other than \
             the one '{JINJA_PLACEHOLDER}' placeholder kill the job pre-trial (and '{{#' comments \
             delete text silently). Use a single brace, or words."
        )));
    }
    if !composed.trim_end().ends_with(JINJA_PLACEHOLDER) {
        return Err(HarnessError::Substrate(
            "the composed template must END with the instruction placeholder (StrictUndefined render \
             contract)"
                .to_string(),
        ));
    }
    Ok(())
}

/// The first Jinja brace pair in a body, if there is one.
fn find_brace_pair(text: &str) -> Option<String> {
    let bytes: Vec<char> = text.chars().collect();
    for index in 0..bytes.len() {
        if bytes[index] == '{' && index + 1 < bytes.len() {
            let next = bytes[index + 1];
            if next == '{' || next == '%' || next == '#' {
                return Some(bytes[index..(index + 2).min(bytes.len())].iter().collect());
            }
        }
    }
    None
}

/// The description in a component's frontmatter.
fn frontmatter_desc(body: &str) -> String {
    body.lines()
        .take(64)
        .find_map(|line| line.strip_prefix("description:"))
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| "(no description)".to_string())
}

/// One `- name: description` line per component matching a glob.
fn component_index(staged: &Path, pattern: &str) -> String {
    let mut found = glob_files(staged, pattern);
    found.sort_by_key(|path| {
        path.parent()
            .and_then(|parent| parent.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    found
        .iter()
        .map(|path| {
            let name = path
                .parent()
                .and_then(|parent| parent.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let body = tree::read_text_lossy(path);
            format!("- `{name}`: {}", frontmatter_desc(&body))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The files under a root whose relative path matches a glob.
fn glob_files(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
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

/// Build the Jinja template that carries the always-on harness into a run.
///
/// The skills and sub-agents are advertised by name and description; the scripts are named
/// at the path the installer puts them. The template ends with the instruction placeholder.
pub fn compose_prompt(staged: &Path) -> String {
    let surface = opencode_surface();
    let mut parts: Vec<String> = Vec::new();
    for always_on in &surface.always_on {
        let path = staged.join(always_on);
        if path.is_file() {
            let body = tree::read_text_lossy(&path);
            let body = body.trim();
            if !body.is_empty() {
                parts.push(body.to_string());
            }
        }
    }
    let index = component_index(staged, "skills/*/SKILL.md");
    if !index.is_empty() {
        parts.push(format!(
            "# AVAILABLE SKILLS\nLoad with the `skill` tool when the situation matches:\n{index}"
        ));
    }
    let index = component_index(staged, "sub_agents/*/AGENT.md");
    if !index.is_empty() {
        parts.push(format!(
            "# AVAILABLE SUBAGENTS\nDelegate with the `task` tool when the situation matches:\n{index}"
        ));
    }
    let mut scripts: Vec<String> = glob_files(staged, "scripts/*.py")
        .iter()
        .map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    scripts.sort();
    if !scripts.is_empty() {
        parts.push(format!(
            "# HELPER SCRIPTS\nAvailable at `~/harness_scripts/`: {}\nRun with `python \
             ~/harness_scripts/<name>.py`.",
            scripts.join(", ")
        ));
    }
    parts.push(JINJA_PLACEHOLDER.to_string());
    parts.join("\n\n---\n\n")
}

#[async_trait]
impl Substrate for OpenCodeSubstrate {
    fn name(&self) -> &str {
        "oc"
    }

    fn surface(&self) -> &SurfaceSpec {
        &self.surface
    }

    async fn materialise(&self, tree: &HarnessTree) -> Result<Install> {
        match self.install_mode {
            InstallMode::WorkspaceAgentsMd
            | InstallMode::HomeDirJinja
            | InstallMode::WorkspaceConfig => {}
            other => {
                return Err(HarnessError::Substrate(format!(
                    "install mode {other:?} is not an OpenCode mode; this substrate supports \
                     workspace_agents_md, home_dir_jinja and workspace_config (codex_root belongs \
                     to the Codex substrate)"
                )))
            }
        }

        let staging = self
            .workspace_root
            .join("staging")
            .join(format!("oc-{}", short_id(&self.workspace_root)));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)?;
        tree::write_tree(&self.surface, tree, &staging, true)?;

        let composed_prompt = if self.install_mode == InstallMode::HomeDirJinja {
            let composed = compose_prompt(&staging);
            assert_jinja_safe(&composed)?;
            let out = staging.join("_composed").join("prompt.j2");
            std::fs::create_dir_all(out.parent().unwrap())?;
            std::fs::write(&out, &composed)?;
            // The tool guidance moves up: the container agent reads it from the home
            // directory, not from the workspace tree.
            let guidance = staging.join("tool_descriptions").join("tool_guidance.md");
            if guidance.is_file() {
                let _ = std::fs::rename(&guidance, staging.join("tool_guidance.md"));
                let _ = std::fs::remove_dir_all(staging.join("tool_descriptions"));
            }
            composed
        } else {
            let mut parts: Vec<String> = Vec::new();
            for always_on in &self.surface.always_on {
                if let Some(body) = tree.get(always_on) {
                    let body = body.trim();
                    if !body.is_empty() {
                        parts.push(body.to_string());
                    }
                }
            }
            parts.join("\n\n")
        };
        let system_prompt = composed_prompt;

        if self.install_mode == InstallMode::WorkspaceConfig {
            // The tool gate: the container agent's configuration names the tools the
            // harness is allowed to use.
            std::fs::write(
                staging.join("opencode.json"),
                serde_json::to_string_pretty(&serde_json::json!({
                    "agent": { "build": { "steps": 120 } }
                }))
                .unwrap_or_default(),
            )?;
        }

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
            system_prompt,
            skills,
            subagents,
            hooks: Vec::new(),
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
        let model = self.model.clone().ok_or_else(|| {
            HarnessError::Substrate("no model is configured for the OpenCode substrate".to_string())
        })?;
        let run_dir = self.run_root(&request.run_id);
        let _ = std::fs::remove_dir_all(&run_dir);
        std::fs::create_dir_all(&run_dir)?;
        let workspace = run_dir.join("workspace");
        std::fs::create_dir_all(&workspace)?;

        // The harness is copied into the workspace: OpenCode reads `AGENTS.md` and the
        // component directories from the working directory.
        copy_tree(&install.staging_dir, &workspace)?;

        let stream_path = run_dir.join("stream.jsonl");
        let argv = self.run_argv(&request.task_ref, &workspace, &model, "harness");
        let env = self.run_env(&current_env(), &workspace, &[]);

        // `kill_on_drop` is the cancellation contract: when the wall-clock budget elapses the
        // process is killed, not orphaned to keep burning tokens in the background.
        let output = super::run_with_deadline(
            &mut Command::new(&argv[0])
                .args(&argv[1..])
                .current_dir(&workspace)
                .envs(&env)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped()),
            request.timeout,
            "OpenCode",
        )
        .await?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let _ = std::fs::write(&stream_path, &stdout);
        if !output.status.success() && stdout.trim().is_empty() {
            return Err(HarnessError::Substrate(format!(
                "OpenCode exited with {}: {}",
                output.status,
                stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
            )));
        }

        let trajectory = render_events(&stream_path, 50_000, 200_000, 400);
        let deliverable = final_message(&stdout);
        let _ = std::fs::write(run_dir.join("trajectory.md"), &trajectory);
        let _ = std::fs::write(run_dir.join("deliverable.md"), &deliverable);

        Ok(RunOutcome {
            run_dir,
            deliverable,
            trajectory,
            files: Vec::new(),
            cost_usd: super::stream_cost(&stdout),
            wall_s: started.elapsed().as_secs_f64(),
        })
    }

    fn read_trajectory(&self, run_dir: &Path, obs_trunc: usize) -> Result<String> {
        let path = run_dir.join("trajectory.md");
        if path.is_file() {
            return Ok(std::fs::read_to_string(path)?);
        }
        let stream = run_dir.join("stream.jsonl");
        if stream.is_file() {
            return Ok(render_events(&stream, obs_trunc, 200_000, 400));
        }
        Ok("(no parseable events in trajectory)".to_string())
    }

    async fn preflight(&self) -> Result<()> {
        let entry = self
            .opencode_dir
            .join("packages")
            .join("opencode")
            .join("src")
            .join("index.ts");
        if !entry.is_file() {
            return Err(HarnessError::Substrate(format!(
                "the OpenCode checkout is missing at {} (no packages/opencode/src/index.ts)",
                self.opencode_dir.display()
            )));
        }
        if !self.bun.is_file() {
            return Err(HarnessError::Substrate(format!(
                "bun not found at {}: install bun on PATH or at ~/.bun/bin/bun (the upstream \
                 OpenCode is run from source through bun)",
                self.bun.display()
            )));
        }
        Ok(())
    }
}

/// The truncation marker the renderer appends.
const TRUNC_FMT: &str = "…(+{n} chars … render truncation)";

/// Clip a body to a length, marking the cut.
fn clip(text: &str, limit: usize) -> String {
    let text = text.replace('\u{0}', "");
    if limit == 0 || text.chars().count() <= limit {
        return text;
    }
    let total = text.chars().count();
    let kept: String = text.chars().take(limit).collect();
    format!(
        "{kept}{}",
        TRUNC_FMT.replace("{n}", &total.saturating_sub(limit).to_string())
    )
}

/// Render OpenCode's `--format json` JSONL event stream into the shared grammar.
///
/// The parsing is defensive because the event schema varies by OpenCode version.
pub fn render_events(path: &Path, obs_trunc: usize, max_chars: usize, args_trunc: usize) -> String {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return "(failed to read trajectory)".to_string();
    };
    let mut lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if !event.is_object() {
            continue;
        }
        if let Some(error) = event.get("error") {
            if error.is_object() {
                let message = error
                    .get("data")
                    .and_then(|data| data.get("message"))
                    .and_then(Value::as_str)
                    .or_else(|| error.get("message").and_then(Value::as_str))
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        serde_json::to_string(error)
                            .unwrap_or_default()
                            .chars()
                            .take(300)
                            .collect()
                    });
                lines.push(format!("[ERROR] {}", clip(&message, 300)));
                continue;
            }
        }
        let part = event
            .get("part")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| event.clone());
        let part_type = part
            .get("type")
            .and_then(Value::as_str)
            .or_else(|| event.get("type").and_then(Value::as_str))
            .unwrap_or("");

        match part_type {
            "text" => {
                if let Some(text) = part
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("content").and_then(Value::as_str))
                {
                    if !text.trim().is_empty() {
                        lines.push(format!("[ASSISTANT] {}", clip(text, obs_trunc)));
                    }
                }
            }
            "reasoning" => {
                if let Some(text) = part
                    .get("text")
                    .and_then(Value::as_str)
                    .or_else(|| part.get("content").and_then(Value::as_str))
                {
                    if !text.trim().is_empty() {
                        lines.push(format!("[THINKING] {}", clip(text, obs_trunc)));
                    }
                }
            }
            "tool" | "tool_use" | "tool_call" | "tool-invocation" => {
                let name = part
                    .get("tool")
                    .and_then(Value::as_str)
                    .or_else(|| event.get("tool").and_then(Value::as_str))
                    .or_else(|| part.get("name").and_then(Value::as_str))
                    .or_else(|| {
                        part.get("toolInvocation")
                            .and_then(|invocation| invocation.get("toolName"))
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("tool");
                let state = part
                    .get("state")
                    .filter(|value| value.is_object())
                    .cloned()
                    .unwrap_or_else(|| part.clone());
                let status = state.get("status").and_then(Value::as_str).unwrap_or("");
                let input = state
                    .get("input")
                    .or_else(|| part.get("input"))
                    .or_else(|| part.get("args"));
                let output = state
                    .get("output")
                    .or_else(|| state.get("result"))
                    .or_else(|| part.get("output"));
                let args = match input {
                    Some(value) => serde_json::to_string(value).unwrap_or_default(),
                    None => String::new(),
                };
                lines.push(format!("[ACTION] {name}({})", clip(&args, args_trunc)));
                if status == "error" {
                    let error = state
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    lines.push(format!("[OBSERVATION ERROR] {}", clip(error, obs_trunc)));
                } else if let Some(output) = output {
                    let text = match output {
                        Value::String(body) => body.clone(),
                        other => serde_json::to_string(other).unwrap_or_default(),
                    };
                    lines.push(format!("[OBSERVATION] {}", clip(&text, obs_trunc)));
                }
            }
            _ => {}
        }
    }
    let rendered = lines.join("\n").trim().to_string();
    if rendered.is_empty() {
        return "(no parseable events in trajectory)".to_string();
    }
    if rendered.chars().count() > max_chars {
        let total = rendered.chars().count();
        let kept: String = rendered.chars().take(max_chars).collect();
        return format!(
            "{kept}\n{}",
            TRUNC_FMT.replace("{n}", &total.saturating_sub(max_chars).to_string())
        );
    }
    rendered
}

/// The final assistant text of an OpenCode stream.
pub fn final_message(stdout: &str) -> String {
    let mut texts: Vec<String> = Vec::new();
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let part = event
            .get("part")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| event.clone());
        if part.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                if !text.trim().is_empty() {
                    texts.push(text.to_string());
                }
            }
        }
    }
    texts.join("\n\n")
}

/// The process environment, as a map.
fn current_env() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// Make a run id safe to use as a path segment.
fn sanitize(label: &str) -> String {
    label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// A short unique suffix.
fn short_id(root: &Path) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    format!(
        "{}-{:x}",
        root.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        count ^ nanos as u64
    )
}

/// Copy a tree.
fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in walkdir::WalkDir::new(src).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(src) else {
            continue;
        };
        let target = dst.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(entry.path(), &target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jinja_contract_is_enforced() {
        // Exactly one placeholder, at the end.
        assert!(assert_jinja_safe("always on\n\n{{ instruction }}").is_ok());
        // Two placeholders.
        assert!(assert_jinja_safe("{{ instruction }}\n{{ instruction }}").is_err());
        // A stray brace pair.
        assert!(assert_jinja_safe("a {{ other }} thing\n\n{{ instruction }}").is_err());
        // A brace-percent statement.
        assert!(assert_jinja_safe("{% if x %}\n\n{{ instruction }}").is_err());
        // The placeholder is not at the end.
        assert!(assert_jinja_safe("{{ instruction }}\n\nmore text").is_err());
    }

    #[test]
    fn the_composed_prompt_carries_the_components() {
        let dir = tempfile::tempdir().unwrap();
        let staged = dir.path();
        std::fs::create_dir_all(staged.join("skills").join("doc_review")).unwrap();
        std::fs::write(
            staged.join("skills").join("doc_review").join("SKILL.md"),
            "---\nname: doc_review\ndescription: Review a document\n---\nBody",
        )
        .unwrap();
        std::fs::create_dir_all(staged.join("scripts")).unwrap();
        std::fs::write(staged.join("scripts").join("check.py"), "print(1)").unwrap();
        let composed = compose_prompt(staged);
        assert!(composed.contains("AVAILABLE SKILLS"));
        assert!(composed.contains("doc_review"));
        assert!(composed.contains("HELPER SCRIPTS"));
        assert!(composed.ends_with("{{ instruction }}"));
        assert_jinja_safe(&composed).unwrap();
    }

    #[test]
    fn the_event_renderer_reads_the_shared_grammar() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir.path().join("stream.jsonl");
        std::fs::write(
            &stream,
            concat!(
                r#"{"type":"text","part":{"type":"text","text":"thinking out loud"}}"#,
                "\n",
                r#"{"type":"tool","part":{"type":"tool","tool":"fs_read","state":{"status":"completed","input":{"path":"a.md"},"output":"hello"}}}"#,
                "\n",
                r#"{"error":{"data":{"message":"the model failed"}}}"#,
                "\n",
            ),
        )
        .unwrap();
        let rendered = render_events(&stream, 50_000, 200_000, 400);
        assert!(rendered.contains("[ASSISTANT] thinking out loud"));
        assert!(rendered.contains("[ACTION] fs_read("));
        assert!(rendered.contains("[OBSERVATION] hello"));
        assert!(rendered.contains("[ERROR] the model failed"));
    }

    #[test]
    fn the_permission_fence_denies_by_default() {
        let substrate = OpenCodeSubstrate::new("/nonexistent", "/nonexistent/bun", "/tmp");
        let env = substrate.run_env(&BTreeMap::new(), Path::new("/work"), &[]);
        let permission = env.get("OPENCODE_PERMISSION").unwrap();
        assert!(permission.contains("\"*\":\"deny\""));
        assert!(permission.contains("/work"));
        assert_eq!(
            env.get("OPENCODE_EXPERIMENTAL_OUTPUT_TOKEN_MAX").unwrap(),
            "64000"
        );
    }

    #[test]
    fn the_argv_carries_the_model_and_the_workspace() {
        let substrate = OpenCodeSubstrate::new("/oc", "/bun", "/tmp").with_model("m/model");
        let argv = substrate.run_argv("do the thing", Path::new("/work"), "m/model", "harness");
        assert!(argv[0].ends_with("bun"));
        assert!(argv.contains(&"--dir".to_string()));
        assert!(argv.contains(&"/work".to_string()));
        assert!(argv.contains(&"m/model".to_string()));
    }
}
