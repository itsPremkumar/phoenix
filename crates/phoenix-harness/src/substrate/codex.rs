//! The Codex substrate: the `codex` CLI as a solver substrate.
//!
//! It carries the Codex surface, the one install mode (`codex_root`: `AGENTS.md`, `.agents`,
//! `scripts` and `.codex` are copied to the workspace root, where `codex exec -C <ws>` finds
//! them), the `codex exec` flag contract, and the codex thread-item trajectory renderer.
//!
//! Per-deployment differences are values on the substrate, never subclasses.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::Value;
use tokio::process::Command;

use crate::error::{HarnessError, Result};
use crate::spec::{Install, InstallMode, RunOutcome, RunRequest, Substrate};
use crate::surface::codex_surface;
use crate::tree::{self, HarnessTree, SurfaceSpec};

/// The entries the Codex CLI looks for at the workspace root.
pub const CODEX_ROOT_ENTRIES: &[&str] = &["AGENTS.md", ".agents", "scripts", ".codex"];

/// The Codex substrate.
pub struct CodexSubstrate {
    /// The `codex` binary.
    pub codex: PathBuf,
    /// The Codex home directory. The custom provider comes from here, not from a global URL
    /// override.
    pub codex_home: PathBuf,
    /// Where the throwaway workspaces live.
    pub workspace_root: PathBuf,
    /// The model the rollouts use.
    pub model: Option<String>,
    /// The reasoning effort.
    pub reasoning_effort: String,
    /// The delivery channel for the always-on text.
    pub install_mode: InstallMode,
    surface: SurfaceSpec,
}

impl CodexSubstrate {
    /// Build the substrate.
    pub fn new(
        codex: impl Into<PathBuf>,
        codex_home: impl Into<PathBuf>,
        workspace_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            codex: codex.into(),
            codex_home: codex_home.into(),
            workspace_root: workspace_root.into(),
            model: None,
            reasoning_effort: "high".to_string(),
            install_mode: InstallMode::CodexRoot,
            surface: codex_surface(),
        }
    }

    /// The model the rollouts use.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// The reasoning effort.
    pub fn with_reasoning_effort(mut self, effort: impl Into<String>) -> Self {
        self.reasoning_effort = effort.into();
        self
    }

    /// The reference `codex exec` argv.
    ///
    /// Hook trust enables the editable hooks; JSON preserves the ephemeral session. The
    /// caller supplies `stdin = DEVNULL` and the environment from [`Self::exec_env`].
    pub fn exec_argv(&self, prompt: &str, workspace: &Path, model: &str) -> Vec<String> {
        vec![
            self.codex.to_string_lossy().into_owned(),
            "exec".to_string(),
            prompt.to_string(),
            "--model".to_string(),
            model.to_string(),
            "-c".to_string(),
            format!("model_reasoning_effort=\"{}\"", self.reasoning_effort),
            "--skip-git-repo-check".to_string(),
            "--dangerously-bypass-approvals-and-sandbox".to_string(),
            "--dangerously-bypass-hook-trust".to_string(),
            "--ephemeral".to_string(),
            "--json".to_string(),
            "-C".to_string(),
            workspace.to_string_lossy().into_owned(),
            "--add-dir".to_string(),
            workspace.to_string_lossy().into_owned(),
        ]
    }

    /// The reference `codex exec` environment.
    pub fn exec_env(&self, base_env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut env = base_env.clone();
        env.remove("OPENAI_BASE_URL");
        env.insert(
            "CODEX_HOME".to_string(),
            self.codex_home.to_string_lossy().into_owned(),
        );
        let path = match env.get("PATH") {
            Some(path) => format!("{}:{}", self.codex_home.display(), path),
            None => self.codex_home.to_string_lossy().into_owned(),
        };
        env.insert("PATH".to_string(), path);
        env
    }
}

#[async_trait]
impl Substrate for CodexSubstrate {
    fn name(&self) -> &str {
        "cx"
    }

    fn surface(&self) -> &SurfaceSpec {
        &self.surface
    }

    async fn materialise(&self, tree: &HarnessTree) -> Result<Install> {
        if self.install_mode != InstallMode::CodexRoot {
            return Err(HarnessError::Substrate(format!(
                "install mode {:?} is not the codex mode; this substrate has exactly one: \
                 'codex_root'",
                self.install_mode
            )));
        }
        let staging = self
            .workspace_root
            .join("staging")
            .join(format!("cx-{}", short_id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)?;
        tree::write_tree(&self.surface, tree, &staging, true)?;

        // Only the codex_root entries are staged: there is no render step, because the CLI
        // injects `AGENTS.md` itself.
        let staged = staging.join("codex-root");
        std::fs::create_dir_all(&staged)?;
        for entry in CODEX_ROOT_ENTRIES {
            let source = staging.join(entry);
            if !source.exists() {
                continue;
            }
            let target = staged.join(entry);
            if source.is_dir() {
                copy_tree(&source, &target)?;
            } else {
                std::fs::copy(&source, &target)?;
            }
        }

        let mut system_prompt = String::new();
        for always_on in &self.surface.always_on {
            if let Some(body) = tree.get(always_on) {
                let body = body.trim();
                if !body.is_empty() {
                    system_prompt = body.to_string();
                }
            }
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
            staging_dir: staged,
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
            HarnessError::Substrate("no model is configured for the Codex substrate".to_string())
        })?;
        let run_dir = self.run_root(&request.run_id);
        let _ = std::fs::remove_dir_all(&run_dir);
        std::fs::create_dir_all(&run_dir)?;
        let workspace = run_dir.join("workspace");
        std::fs::create_dir_all(&workspace)?;
        copy_tree(&install.staging_dir, &workspace)?;

        let stream_path = run_dir.join("stream.jsonl");
        let argv = self.exec_argv(&request.task_ref, &workspace, &model);
        let env = self.exec_env(&current_env());
        let output = super::run_with_deadline(
            &mut Command::new(&argv[0])
                .args(&argv[1..])
                .current_dir(&workspace)
                .envs(&env),
            request.timeout,
            "the codex CLI",
        )
        .await?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let _ = std::fs::write(&stream_path, &stdout);
        if !output.status.success() && stdout.trim().is_empty() {
            return Err(HarnessError::Substrate(format!(
                "the codex CLI exited with {}: {}",
                output.status,
                stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
            )));
        }

        let trajectory = render_events(&stream_path, 50_000, 200_000, 2000);
        let deliverable = final_message(&stream_path);
        let _ = std::fs::write(run_dir.join("trajectory.md"), &trajectory);
        let _ = std::fs::write(run_dir.join("deliverable.md"), &deliverable);

        Ok(RunOutcome {
            run_dir,
            deliverable,
            trajectory,
            files: Vec::new(),
            // The codex stream reports token counts, not priced cost; the wall clock and the
            // trajectory are the honest budget here.
            cost_usd: 0.0,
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
            return Ok(render_events(&stream, obs_trunc, 200_000, 2000));
        }
        Ok("(no parseable events in trajectory)".to_string())
    }

    async fn preflight(&self) -> Result<()> {
        if !self.codex.is_file() {
            return Err(HarnessError::Substrate(format!(
                "the codex CLI is not installed at {}; install it and point the substrate at the \
                 binary",
                self.codex.display()
            )));
        }
        Ok(())
    }
}

/// The truncation marker the renderer appends.
const TRUNC_FMT: &str = "…(+{n} chars … render truncation)";

/// The title of the always-on text, as the CLI presents it.
const AGENTS_MD_TITLE: &str = "# AGENTS.md instructions";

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

/// The best-effort text extraction from a message-ish payload.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(body) => body.clone(),
        Value::Object(map) => {
            for key in ["text", "message", "content", "summary"] {
                match map.get(key) {
                    Some(Value::String(body)) if !body.trim().is_empty() => return body.clone(),
                    Some(Value::Array(items)) => {
                        let joined = items
                            .iter()
                            .map(text_of)
                            .filter(|body| !body.trim().is_empty())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !joined.trim().is_empty() {
                            return joined;
                        }
                    }
                    Some(Value::Object(_)) => {
                        let joined = text_of(map.get(key).unwrap());
                        if !joined.trim().is_empty() {
                            return joined;
                        }
                    }
                    _ => {}
                }
            }
            String::new()
        }
        Value::Array(items) => items
            .iter()
            .map(text_of)
            .filter(|body| !body.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// One event of a codex exec stream.
#[derive(Debug, Clone)]
struct StreamEvent {
    kind: String,
    item: Option<Value>,
    payload: Option<Value>,
    usage: Option<Value>,
    error: Option<Value>,
}

impl StreamEvent {
    fn from_value(value: Value) -> Option<Self> {
        if !value.is_object() {
            return None;
        }
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let item = value.get("item").filter(|value| value.is_object()).cloned();
        let payload = value
            .get("payload")
            .filter(|value| value.is_object())
            .cloned();
        Some(Self {
            kind,
            item,
            payload,
            usage: value.get("usage").cloned(),
            error: value.get("error").cloned(),
        })
    }
}

/// Read the exec `--json` stream, tolerating junk.
///
/// The thread-items are de-duplicated by `item.id`: the last state wins and the
/// first-appearance position is kept, so a retried item does not appear twice.
pub fn parse_items(path: &Path) -> Vec<StreamEvent> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return vec![StreamEvent {
            kind: "_read_error".to_string(),
            item: None,
            payload: None,
            usage: None,
            error: Some(Value::String(
                "the trajectory stream could not be read".to_string(),
            )),
        }];
    };
    let raw = raw.replace('\u{0}', "");
    let mut events: Vec<StreamEvent> = Vec::new();
    let mut by_id: BTreeMap<String, usize> = BTreeMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if !(line.starts_with("{\"type\":") || line.starts_with("{\"timestamp\":")) {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(event) = StreamEvent::from_value(value) else {
            continue;
        };
        let id = event
            .item
            .as_ref()
            .and_then(|item| item.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(id) = id {
            if let Some(index) = by_id.get(&id).copied() {
                events[index] = event;
                continue;
            }
            by_id.insert(id, events.len());
        }
        events.push(event);
    }
    events
}

/// Append a line, unless it repeats the previous one.
fn emit(lines: &mut Vec<String>, line: String) {
    if lines.last().map(String::as_str) != Some(line.as_str()) {
        lines.push(line);
    }
}

/// Render one thread item.
fn render_item(item: &Value, lines: &mut Vec<String>, obs_trunc: usize, args_trunc: usize) {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "command_execution" => {
            let command = clip(
                &item
                    .get("command")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                args_trunc,
            );
            lines.push(format!("[ACTION] shell: {command}"));
            let status = item.get("status").and_then(Value::as_str);
            let exit_code = item.get("exit_code").and_then(Value::as_i64);
            let failed =
                status == Some("failed") || exit_code.map(|code| code != 0).unwrap_or(false);
            let mut observation = clip(
                &item
                    .get("aggregated_output")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                obs_trunc,
            );
            if status == Some("in_progress") && observation.is_empty() {
                observation =
                    "(no output captured — command still in_progress at end of stream)".to_string();
            }
            let suffix = match exit_code {
                Some(code) if code != 0 => format!(" | exit_code={code}"),
                _ => String::new(),
            };
            let tag = if failed {
                "OBSERVATION ERROR"
            } else {
                "OBSERVATION"
            };
            lines.push(format!("[{tag}] {observation}{suffix}"));
        }
        "agent_message" => {
            let text = item.get("text").and_then(Value::as_str).unwrap_or_default();
            if !text.trim().is_empty() {
                lines.push(format!("[ASSISTANT] {}", clip(text, obs_trunc)));
            }
        }
        "reasoning" => {
            let text = text_of(item);
            if !text.trim().is_empty() {
                lines.push(format!("[REASONING] {}", clip(&text, obs_trunc)));
            }
        }
        "todo_list" => {
            let items = item
                .get("items")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let plan = items
                .iter()
                .filter_map(|row| {
                    let done = row
                        .get("completed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let text = row.get("text").and_then(Value::as_str)?;
                    Some(format!(
                        "[{}] {}",
                        if done { "x" } else { " " },
                        clip(text, 200)
                    ))
                })
                .collect::<Vec<_>>()
                .join(" | ");
            if !plan.is_empty() {
                lines.push(format!("[ASSISTANT] plan: {plan}"));
            }
        }
        "error" => {
            let message = item
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            lines.push(format!("[HARNESS] {}", clip(message, 1000)));
        }
        "user_message" | "message" => {
            let text = text_of(item);
            if text.trim_start().starts_with(AGENTS_MD_TITLE) {
                lines.push(format!("[HARNESS AGENTS.md] {}", clip(&text, obs_trunc)));
            } else if !text.trim().is_empty() {
                lines.push(format!("[USER] {}", clip(&text, obs_trunc)));
            }
        }
        other => {
            let text = text_of(item);
            if !text.trim().is_empty() {
                lines.push(format!("[HARNESS] {other}: {}", clip(&text, obs_trunc)));
            }
        }
    }
}

/// Render a `~/.codex/sessions` rollout payload.
fn render_payload(payload: &Value, lines: &mut Vec<String>, obs_trunc: usize, args_trunc: usize) {
    let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "function_call" => {
            let mut args = payload.get("arguments").cloned().unwrap_or(Value::Null);
            if let Some(body) = args.as_str() {
                if let Ok(parsed) = serde_json::from_str::<Value>(body) {
                    args = parsed;
                }
            }
            let command = match &args {
                Value::Object(map) => map
                    .get("cmd")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| args.to_string()),
                other => other.to_string(),
            };
            let name = payload
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("shell");
            lines.push(format!("[ACTION] {name}: {}", clip(&command, args_trunc)));
        }
        "function_call_output" => {
            let output = payload.get("output").cloned().unwrap_or(Value::Null);
            let text = match &output {
                Value::String(body) => body.clone(),
                other => text_of(other),
            };
            lines.push(format!("[OBSERVATION] {}", clip(&text, obs_trunc)));
        }
        "message" => {
            let role = payload.get("role").and_then(Value::as_str).unwrap_or("");
            let text = text_of(payload);
            match role {
                "user" => {
                    if text.trim_start().starts_with(AGENTS_MD_TITLE) {
                        lines.push(format!("[HARNESS AGENTS.md] {}", clip(&text, obs_trunc)));
                    } else if !text.trim().is_empty() {
                        lines.push(format!("[USER] {}", clip(&text, obs_trunc)));
                    }
                }
                "assistant" => {
                    if !text.trim().is_empty() {
                        lines.push(format!("[ASSISTANT] {}", clip(&text, obs_trunc)));
                    }
                }
                other => {
                    if !text.trim().is_empty() {
                        lines.push(format!("[HARNESS {other}]: {}", clip(&text, obs_trunc)));
                    }
                }
            }
        }
        "user_message" => {
            let text = text_of(payload);
            if text.trim_start().starts_with(AGENTS_MD_TITLE) {
                lines.push(format!("[HARNESS AGENTS.md] {}", clip(&text, obs_trunc)));
            } else if !text.trim().is_empty() {
                lines.push(format!("[USER] {}", clip(&text, obs_trunc)));
            }
        }
        "agent_message" => {
            let text = text_of(payload);
            if !text.trim().is_empty() {
                lines.push(format!("[ASSISTANT] {}", clip(&text, obs_trunc)));
            }
        }
        "reasoning" => {
            let text = text_of(payload);
            if !text.trim().is_empty() {
                lines.push(format!("[REASONING] {}", clip(&text, obs_trunc)));
            }
        }
        _ => {}
    }
}

/// Render a codex exec or rollout stream into the shared grammar.
///
/// `obs_trunc` and `max_chars` come from the cell's `BenchSpec`. The tool input is clipped
/// at `args_trunc`, a codex-substrate default that `BenchSpec` does not carry.
pub fn render_events(path: &Path, obs_trunc: usize, max_chars: usize, args_trunc: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for event in parse_items(path) {
        if event.kind == "_read_error" {
            return "(failed to read trajectory)".to_string();
        }
        if let Some(item) = &event.item {
            render_item(item, &mut lines, obs_trunc, args_trunc);
            continue;
        }
        if let Some(payload) = &event.payload {
            render_payload(payload, &mut lines, obs_trunc, args_trunc);
            continue;
        }
        if event.kind == "turn.completed" {
            if let Some(usage) = &event.usage {
                let field = |name: &str| {
                    usage
                        .get(name)
                        .and_then(Value::as_u64)
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "?".to_string())
                };
                lines.push(format!(
                    "[HARNESS] turn completed | tokens in={} cached={} out={} reasoning={}",
                    field("input_tokens"),
                    field("cached_input_tokens"),
                    field("output_tokens"),
                    field("reasoning_output_tokens")
                ));
            }
            continue;
        }
        if event.kind == "turn.failed" || event.kind == "error" || event.error.is_some() {
            let message = event
                .error
                .as_ref()
                .map(|error| {
                    let text = text_of(error);
                    if text.trim().is_empty() {
                        serde_json::to_string(error).unwrap_or_default()
                    } else {
                        text
                    }
                })
                .unwrap_or_default();
            lines.push(format!("[ERROR] {}", clip(&message, 1000)));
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

/// The last non-empty agent message: the deliverable summary before `turn.completed`.
pub fn final_message(path: &Path) -> String {
    let mut last = String::new();
    for event in parse_items(path) {
        if let Some(item) = &event.item {
            if item.get("type").and_then(Value::as_str) == Some("agent_message") {
                let text = item.get("text").and_then(Value::as_str).unwrap_or_default();
                if !text.trim().is_empty() {
                    last = text.to_string();
                }
            }
            continue;
        }
        if let Some(payload) = &event.payload {
            let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
            if kind == "agent_message" {
                let text = text_of(payload);
                if !text.trim().is_empty() {
                    last = text;
                }
            } else if kind == "task_complete" {
                let text = text_of(payload.get("last_agent_message").unwrap_or(&Value::Null));
                if !text.trim().is_empty() {
                    last = text;
                }
            }
        }
    }
    last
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
fn short_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_nanos())
        .unwrap_or(0);
    format!("{count:x}{nanos:x}")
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
    fn the_argv_carries_the_contract() {
        let substrate = CodexSubstrate::new("/bin/codex", "/home/codex", "/tmp");
        let argv = substrate.exec_argv("do the thing", Path::new("/work"), "gpt-5");
        assert!(argv.contains(&"exec".to_string()));
        assert!(argv.contains(&"--ephemeral".to_string()));
        assert!(argv.contains(&"--json".to_string()));
        assert!(argv.contains(&"--dangerously-bypass-hook-trust".to_string()));
        assert!(argv.contains(&"/work".to_string()));
        assert!(argv.contains(&"model_reasoning_effort=\"high\"".to_string()));
    }

    #[test]
    fn the_environment_comes_from_the_codex_home() {
        let substrate = CodexSubstrate::new("/bin/codex", "/home/codex", "/tmp");
        let mut base = BTreeMap::new();
        base.insert(
            "OPENAI_BASE_URL".to_string(),
            "http://elsewhere".to_string(),
        );
        base.insert("PATH".to_string(), "/usr/bin".to_string());
        let env = substrate.exec_env(&base);
        assert!(!env.contains_key("OPENAI_BASE_URL"));
        assert_eq!(env.get("CODEX_HOME").unwrap(), "/home/codex");
        assert!(env.get("PATH").unwrap().starts_with("/home/codex"));
    }

    #[test]
    fn the_renderer_reads_the_shared_grammar() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir.path().join("stream.jsonl");
        std::fs::write(
            &stream,
            concat!(
                r#"{"type":"item","item":{"id":"i1","type":"command_execution","command":"ls -la","aggregated_output":"total 0","exit_code":0}}"#,
                "\n",
                r#"{"type":"item","item":{"id":"i2","type":"agent_message","text":"all done"}}"#,
                "\n",
                r##"{"type":"item","item":{"id":"i3","type":"user_message","text":"# AGENTS.md instructions\nbe careful"}}"##,
                "\n",
            ),
        )
        .unwrap();
        let rendered = render_events(&stream, 50_000, 200_000, 2000);
        assert!(rendered.contains("[ACTION] shell: ls -la"));
        assert!(rendered.contains("[OBSERVATION] total 0"));
        assert!(rendered.contains("[ASSISTANT] all done"));
        assert!(rendered.contains("[HARNESS AGENTS.md]"));
    }

    #[test]
    fn a_retried_item_appears_once() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir.path().join("stream.jsonl");
        std::fs::write(
            &stream,
            concat!(
                r#"{"type":"item","item":{"id":"i1","type":"agent_message","text":"first"}}"#,
                "\n",
                r#"{"type":"item","item":{"id":"i2","type":"command_execution","command":"x"}}"#,
                "\n",
                r#"{"type":"item","item":{"id":"i1","type":"agent_message","text":"second"}}"#,
                "\n",
            ),
        )
        .unwrap();
        let rendered = render_events(&stream, 50_000, 200_000, 2000);
        assert!(rendered.contains("[ASSISTANT] second"));
        assert!(!rendered.contains("[ASSISTANT] first"));
        assert_eq!(rendered.matches("[ASSISTANT]").count(), 1);
    }

    #[test]
    fn the_final_message_is_the_last_agent_message() {
        let dir = tempfile::tempdir().unwrap();
        let stream = dir.path().join("stream.jsonl");
        std::fs::write(
            &stream,
            concat!(
                r#"{"type":"item","item":{"id":"i1","type":"agent_message","text":"first"}}"#,
                "\n",
                r#"{"type":"item","item":{"id":"i2","type":"agent_message","text":"the deliverable"}}"#,
                "\n",
            ),
        )
        .unwrap();
        assert_eq!(final_message(&stream), "the deliverable");
    }
}
