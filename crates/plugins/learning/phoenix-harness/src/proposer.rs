//! Improving sessions with file access in an isolated context workspace.
//!
//! A session is an agentic loop: the model reads the evidence, edits the harness tree in
//! place, and replies with its notes. Its edits on disk *are* the proposal; there is no
//! separate format to reproduce them in.
//!
//! Every session is audited and content-addressed, so a rerun of the same evidence serves
//! the cached reply instead of paying for it again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use async_trait::async_trait;
use phoenix_core::{Message, ToolCall};
use phoenix_models::{ChatRequest, ModelRouter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{HarnessError, Result};
use crate::tree::HarnessTree;

/// One session: what came back, what it cost, and where the audit trail is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Reply {
    /// The label the session is known by.
    pub label: String,
    /// What the model said.
    pub text: String,
    /// Whether the session produced a usable reply.
    pub ok: bool,
    /// What the session cost.
    pub cost_usd: f64,
    /// How long the session took.
    pub wall_s: f64,
    /// How many invocations it took.
    pub attempts: usize,
    /// Whether the reply was served from the audit cache.
    pub cached: bool,
    /// The channel the session ran on.
    pub channel: String,
    /// Why it failed, when it did.
    pub error: String,
    /// Where the response was written.
    pub audit: Option<PathBuf>,
    /// The harvested workspace: the edited tree, copied out before the session died.
    pub workspace: Option<PathBuf>,
}

/// How one call should be made.
#[derive(Debug, Clone, Default)]
pub struct CallOptions {
    /// The system prompt to run under.
    pub system: String,
    /// The wall-clock budget, in seconds.
    pub timeout: Option<u64>,
    /// How many transport attempts to make.
    pub max_attempts: Option<u32>,
    /// A subpath of the session directory to copy out before it is destroyed.
    pub harvest: Option<String>,
}

/// Runs one improving session.
#[async_trait]
pub trait Proposer: Send + Sync {
    /// Run one session.
    ///
    /// `harvest` names a subpath of the session's working directory to copy out before that
    /// directory is destroyed -- `context/harness`, which is how an edited tree comes back.
    async fn call(
        &self,
        mission: &str,
        context_dir: Option<&Path>,
        label: &str,
        options: CallOptions,
    ) -> Result<Reply>;

    /// The model id the session resolves to, when the channel can name one.
    ///
    /// The run identity records it so a runs directory refuses to mix two configurations.
    fn model_id(&self) -> Option<String> {
        None
    }
}

/// The Phoenix proposer: an agentic session over the Phoenix tool registry, rooted at the
/// session's own workspace.
#[derive(Clone)]
pub struct PhoenixProposer {
    router: ModelRouter,
    model: Option<String>,
    session_root: PathBuf,
    audit_dir: Option<PathBuf>,
    attempts: u32,
    max_steps: usize,
    system_prompt: String,
    timeout_secs: u64,
}

impl PhoenixProposer {
    /// Build a proposer.
    ///
    /// The model is resolved from the router's default when none is given. The session root
    /// holds the throwaway workspaces; the audit directory holds the durable record.
    pub fn new(
        router: ModelRouter,
        model: Option<String>,
        session_root: impl Into<PathBuf>,
        audit_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            router,
            model,
            session_root: session_root.into(),
            audit_dir,
            attempts: 2,
            max_steps: 24,
            system_prompt: String::new(),
            timeout_secs: 3600,
        }
    }

    /// How many transport attempts one call gets.
    pub fn with_attempts(mut self, attempts: u32) -> Self {
        self.attempts = attempts.max(1);
        self
    }

    /// How many steps one session may take.
    pub fn with_max_steps(mut self, max_steps: usize) -> Self {
        self.max_steps = max_steps.max(1);
        self
    }

    /// The system prompt the session runs under.
    pub fn with_system_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.system_prompt = prompt.into();
        self
    }

    /// The model the sessions use.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// The wall-clock budget of one session, in seconds.
    pub fn with_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs.max(1);
        self
    }

    /// The model this proposer uses.
    pub fn model(&self) -> String {
        self.model
            .clone()
            .or_else(|| self.router.default_model().map(str::to_string))
            .unwrap_or_default()
    }

    /// The audit directory, when one is configured.
    pub fn audit_dir(&self) -> Option<&Path> {
        self.audit_dir.as_deref()
    }

    /// The paths one call writes into the audit directory.
    fn audit_paths(&self, label: &str, cache_key: &str) -> Option<BTreeMap<String, PathBuf>> {
        let dir = self.audit_dir.as_ref()?;
        let safe = sanitize(label);
        let stem = if cache_key.is_empty() {
            safe
        } else {
            format!("{safe}.{cache_key}")
        };
        let mut paths = BTreeMap::new();
        for kind in ["mission", "system", "response"] {
            paths.insert(kind.to_string(), dir.join(format!("{stem}.{kind}.md")));
        }
        paths.insert("meta".to_string(), dir.join(format!("{stem}.meta.json")));
        paths.insert(
            "workspace".to_string(),
            dir.join(format!("{stem}.workspace")),
        );
        Some(paths)
    }

    /// Run the agentic loop over one session workspace.
    async fn run_session(
        &self,
        workspace: &Path,
        mission: &str,
        system: &str,
    ) -> (String, f64, usize) {
        let tools = match phoenix_tools::ToolRegistry::new(&[workspace.to_path_buf()], false, &[]) {
            Ok(tools) => tools,
            Err(_) => return (String::new(), 0.0, 0),
        };
        let specs = tools.specs();
        let model = self.model();
        if model.is_empty() {
            return (String::new(), 0.0, 0);
        }

        let mut messages: Vec<Message> = vec![
            Message::system(if system.is_empty() {
                "You edit an agent harness. Use the file tools to read and edit the tree in \
                 `context/harness/`, then reply with one `<notes>` block."
                    .to_string()
            } else {
                system.to_string()
            }),
            Message::user(mission.to_string()),
        ];
        let mut cost = 0.0f64;
        let mut steps = 0usize;
        // Two consecutive transport failures mean the channel is down, not that the model is
        // thinking: burning the rest of the step budget on a dead channel turns a clean
        // retryable error into a step-limit string, and the retry above us pays for nothing.
        let mut consecutive_failures = 0usize;
        let deadline = Instant::now() + std::time::Duration::from_secs(self.timeout_secs.max(1));

        for _ in 0..self.max_steps {
            if Instant::now() >= deadline {
                return (
                    format!(
                        "the session exceeded its wall-clock budget of {}s",
                        self.timeout_secs
                    ),
                    cost,
                    steps,
                );
            }
            let request =
                ChatRequest::new(model.clone(), messages.clone()).with_tools(specs.clone());
            let response = match self.router.complete_with(&request, None).await {
                Ok(response) => {
                    consecutive_failures = 0;
                    response
                }
                Err(error) => {
                    consecutive_failures += 1;
                    if consecutive_failures >= 2 {
                        return (
                            format!("the model call failed twice in a row: {error}"),
                            cost,
                            steps,
                        );
                    }
                    messages.push(Message::user(format!(
                        "The model call failed: {error}. Continue from what you have."
                    )));
                    continue;
                }
            };
            if let Some(usd) = response.usage.cost_usd() {
                cost += usd;
            }
            steps += 1;
            if response.tool_calls.is_empty() {
                return (response.content, cost, steps);
            }
            messages.push(Message::assistant_tool_calls(
                response.tool_calls.clone(),
                response.content.clone(),
            ));
            for call in &response.tool_calls {
                let outcome = tools
                    .invoke(phoenix_tools::lifecycle::ToolInvocation::new(
                        call.id.clone(),
                        call.name.clone(),
                        call.arguments.clone(),
                    ))
                    .await;
                let output = outcome.output();
                let text = if output.is_error {
                    format!("ERROR: {}", output.content)
                } else {
                    output.content
                };
                messages.push(Message::tool_result(
                    call.id.clone(),
                    call.name.clone(),
                    text,
                ));
            }
        }
        (
            "The session reached its step limit before replying.".to_string(),
            cost,
            steps,
        )
    }
}

#[async_trait]
impl Proposer for PhoenixProposer {
    async fn call(
        &self,
        mission: &str,
        context_dir: Option<&Path>,
        label: &str,
        options: CallOptions,
    ) -> Result<Reply> {
        let cache_key = call_fingerprint(label, mission, &options.system, context_dir);
        if let Some(cached) = self.cached(label, &cache_key, options.harvest.is_some()) {
            return Ok(cached);
        }

        let started = Instant::now();
        let tries = options.max_attempts.unwrap_or(self.attempts).max(1) as usize;
        let mut last_error = String::new();
        let mut spent = 0.0f64;
        let mut used_attempts = 0usize;

        for attempt in 1..=tries {
            used_attempts = attempt;
            let session =
                self.session_root
                    .join(format!("session-{}-{}", sanitize(label), cache_key));
            let _ = std::fs::remove_dir_all(&session);
            std::fs::create_dir_all(&session)?;

            if let Some(context_dir) = context_dir {
                if context_dir.is_dir() {
                    copy_tree(context_dir, &session.join("context"))?;
                }
            }
            let mission_body = if options.system.is_empty() {
                mission.to_string()
            } else {
                format!(
                    "# SYSTEM INSTRUCTIONS\n\n{}\n\n# END\n\n{}",
                    options.system, mission
                )
            };
            std::fs::write(session.join("MISSION.md"), &mission_body)?;

            let (text, cost, _steps) = self
                .run_session(&session, &mission_body, &options.system)
                .await;
            spent += cost;

            if text.trim().is_empty() {
                last_error = "empty reply".to_string();
                let _ = std::fs::remove_dir_all(&session);
                continue;
            }

            let mut reply = Reply {
                label: label.to_string(),
                text: text.clone(),
                ok: true,
                cost_usd: spent,
                wall_s: started.elapsed().as_secs_f64(),
                attempts: used_attempts,
                cached: false,
                channel: "phoenix".to_string(),
                error: String::new(),
                audit: None,
                workspace: None,
            };

            if let Some(harvest) = &options.harvest {
                let source = session.join(harvest);
                if source.is_dir() {
                    // The harvest lands on the path the cache looks for, so a rerun of the
                    // same evidence serves the cached reply instead of paying for it again.
                    let destination = match self.audit_paths(label, &cache_key) {
                        Some(paths) => paths.get("workspace").cloned().unwrap(),
                        None => {
                            session_root_temp().join(format!("{}.{}", sanitize(label), cache_key))
                        }
                    };
                    let _ = std::fs::remove_dir_all(&destination);
                    if let Some(parent) = destination.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    copy_tree(&source, &destination)?;
                    reply.workspace = Some(destination);
                } else {
                    let _ = std::fs::remove_dir_all(&session);
                    continue;
                }
            }

            self.write_audit(&reply, mission, &options.system, &cache_key);
            let _ = std::fs::remove_dir_all(&session);
            return Ok(reply);
        }

        let reply = Reply {
            label: label.to_string(),
            text: String::new(),
            ok: false,
            cost_usd: spent,
            wall_s: started.elapsed().as_secs_f64(),
            attempts: used_attempts,
            cached: false,
            channel: "phoenix".to_string(),
            error: last_error.clone(),
            audit: None,
            workspace: None,
        };
        self.write_audit(&reply, mission, &options.system, &cache_key);
        Err(HarnessError::Proposer(format!(
            "[{label}] phoenix/{}: {last_error}",
            self.model()
        )))
    }

    fn model_id(&self) -> Option<String> {
        let model = self.model();
        if model.is_empty() {
            None
        } else {
            Some(model)
        }
    }
}

impl PhoenixProposer {
    /// The cached reply for a call, when the audit directory holds one.
    fn cached(&self, label: &str, cache_key: &str, require_workspace: bool) -> Option<Reply> {
        let paths = self.audit_paths(label, cache_key)?;
        let response = paths.get("response")?;
        if !response.is_file() {
            return None;
        }
        let text = std::fs::read_to_string(response).ok()?;
        if text.trim().is_empty() {
            return None;
        }
        let workspace = paths.get("workspace").filter(|path| path.is_dir()).cloned();
        if require_workspace && workspace.is_none() {
            return None;
        }
        Some(Reply {
            label: label.to_string(),
            text,
            ok: true,
            cost_usd: 0.0,
            wall_s: 0.0,
            attempts: 0,
            cached: true,
            channel: "phoenix".to_string(),
            error: String::new(),
            audit: Some(response.clone()),
            workspace,
        })
    }

    /// Write the audit trail of one call.
    fn write_audit(&self, reply: &Reply, mission: &str, system: &str, cache_key: &str) {
        let Some(paths) = self.audit_paths(&reply.label, cache_key) else {
            return;
        };
        if let Some(parent) = paths["meta"].parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&paths["mission"], mission);
        if !system.is_empty() {
            let _ = std::fs::write(&paths["system"], system);
        }
        let _ = std::fs::write(&paths["response"], &reply.text);
        let meta = serde_json::json!({
            "label": reply.label,
            "ok": reply.ok,
            "channel": reply.channel,
            "model": self.model(),
            "attempts": reply.attempts,
            "wall_s": reply.wall_s,
            "cost_usd": reply.cost_usd,
            "error": reply.error,
        });
        let _ = std::fs::write(
            &paths["meta"],
            serde_json::to_string_pretty(&meta).unwrap_or_default(),
        );
    }
}

/// A deterministic proposer: it writes a fixed tree and replies with fixed notes.
///
/// It exists so the whole pipeline -- recursion, ledger, selection, library -- can be
/// exercised end to end without a model and without a network.
#[derive(Debug, Clone, Default)]
pub struct OfflineProposer {
    /// The tree each label writes, keyed by a label prefix.
    pub trees: BTreeMap<String, HarnessTree>,
    /// The reply each label returns, keyed by a label prefix.
    pub replies: BTreeMap<String, String>,
    /// The reply returned when no label matches.
    pub default_reply: String,
}

impl OfflineProposer {
    /// A proposer that always replies with the same notes and never edits anything.
    pub fn constant(reply: impl Into<String>) -> Self {
        Self {
            trees: BTreeMap::new(),
            replies: BTreeMap::new(),
            default_reply: reply.into(),
        }
    }

    /// The tree a label writes, if one was configured.
    pub fn tree_for(&self, label: &str) -> Option<&HarnessTree> {
        self.trees
            .iter()
            .find(|(prefix, _)| label.starts_with(prefix.as_str()))
            .map(|(_, tree)| tree)
    }

    /// The reply a label returns.
    pub fn reply_for(&self, label: &str) -> String {
        self.replies
            .iter()
            .find(|(prefix, _)| label.starts_with(prefix.as_str()))
            .map(|(_, reply)| reply.clone())
            .unwrap_or_else(|| self.default_reply.clone())
    }
}

#[async_trait]
impl Proposer for OfflineProposer {
    async fn call(
        &self,
        _mission: &str,
        context_dir: Option<&Path>,
        label: &str,
        options: CallOptions,
    ) -> Result<Reply> {
        let text = self.reply_for(label);
        let mut workspace = None;
        if let Some(harvest) = &options.harvest {
            if let Some(context_dir) = context_dir {
                let target = context_dir.join(harvest);
                std::fs::create_dir_all(&target)?;
                if let Some(tree) = self.tree_for(label) {
                    crate::tree::write_tree(
                        &crate::surface::phoenix_surface(),
                        tree,
                        &target,
                        false,
                    )?;
                }
                workspace = Some(target);
            }
        }
        Ok(Reply {
            label: label.to_string(),
            text,
            ok: true,
            cost_usd: 0.0,
            wall_s: 0.0,
            attempts: 1,
            cached: false,
            channel: "offline".to_string(),
            error: String::new(),
            audit: None,
            workspace,
        })
    }
}

/// The Claude CLI channel: a session run by the `claude` binary.
///
/// The mission is fed on stdin and the CLI's JSON envelope carries the reply, the cost and
/// the error. An empty reply is an error, never a silent empty string.
pub struct ClaudeCliProposer {
    /// The `claude` binary.
    pub claude: PathBuf,
    /// The reasoning effort.
    pub effort: String,
    /// The model, when the deployment pins one.
    pub model: Option<String>,
    /// Where the audit trail is written.
    pub audit_dir: Option<PathBuf>,
    /// How many transport attempts one call gets.
    pub attempts: u32,
}

impl ClaudeCliProposer {
    /// Build the proposer.
    pub fn new(claude: impl Into<PathBuf>, audit_dir: Option<PathBuf>) -> Self {
        Self {
            claude: claude.into(),
            effort: "high".to_string(),
            model: None,
            audit_dir,
            attempts: 2,
        }
    }

    /// The reasoning effort.
    pub fn with_effort(mut self, effort: impl Into<String>) -> Self {
        self.effort = effort.into();
        self
    }

    /// The model.
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// The argv of one session.
    pub fn argv(&self, system: &str) -> Vec<String> {
        let mut argv = vec![
            self.claude.to_string_lossy().into_owned(),
            "--dangerously-skip-permissions".to_string(),
            "-p".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--effort".to_string(),
            self.effort.clone(),
        ];
        if let Some(model) = &self.model {
            argv.push("--model".to_string());
            argv.push(model.clone());
        }
        if !system.is_empty() {
            if system.len() > SYSTEM_ARG_MAX {
                // Too long for an argument: it goes in the mission instead, with a pointer.
                argv.push("--append-system-prompt".to_string());
                argv.push(
                    "Follow the SYSTEM INSTRUCTIONS block at the top of the message.".to_string(),
                );
            } else {
                argv.push("--append-system-prompt".to_string());
                argv.push(system.to_string());
            }
        }
        argv
    }
}

/// Parse the Claude CLI's one JSON object, tolerating banners and trailing noise around it.
pub fn parse_cli_json(stdout: &str) -> serde_json::Value {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return serde_json::Value::Null;
    }
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return value;
    }
    for line in trimmed.lines().rev() {
        let line = line.trim();
        if line.starts_with('{') && line.ends_with('}') {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                return value;
            }
        }
    }
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if start < end {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&trimmed[start..=end]) {
                return value;
            }
        }
    }
    serde_json::Value::String(trimmed.to_string())
}

#[async_trait]
impl Proposer for ClaudeCliProposer {
    async fn call(
        &self,
        mission: &str,
        context_dir: Option<&Path>,
        label: &str,
        options: CallOptions,
    ) -> Result<Reply> {
        let started = Instant::now();
        let system = options.system.clone();
        let stdin_body = if system.is_empty() {
            mission.to_string()
        } else if system.len() > SYSTEM_ARG_MAX {
            format!("# SYSTEM INSTRUCTIONS\n\n{system}\n\n# END\n\n{mission}")
        } else {
            mission.to_string()
        };

        // The context is handed over as a directory the session may read.
        let session = self
            .audit_dir
            .as_ref()
            .map(|dir| dir.join("sessions").join(sanitize(label)))
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("phoenix-harness-claude")
                    .join(sanitize(label))
            });
        let _ = std::fs::remove_dir_all(&session);
        std::fs::create_dir_all(&session)?;
        if let Some(context_dir) = context_dir {
            if context_dir.is_dir() {
                copy_tree(context_dir, &session.join("context"))?;
            }
        }
        std::fs::write(session.join("MISSION.md"), &stdin_body)?;

        let argv = self.argv(&system);
        let mut child = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(&session)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|error| {
                HarnessError::Proposer(format!("could not start the claude CLI: {error}"))
            })?;
        if let Some(stdin) = child.stdin.as_mut() {
            use std::io::Write;
            let _ = stdin.write_all(stdin_body.as_bytes());
        }
        let output = child
            .wait_with_output()
            .map_err(|error| HarnessError::Proposer(format!("the claude CLI failed: {error}")))?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let payload = parse_cli_json(&stdout);
        let text = payload
            .get("result")
            .and_then(serde_json::Value::as_str)
            .or_else(|| payload.get("text").and_then(serde_json::Value::as_str))
            .unwrap_or_default()
            .to_string();
        let cost = payload
            .get("total_cost_usd")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0);
        let mut error = String::new();
        let is_error = payload
            .get("is_error")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let subtype = payload.get("subtype").and_then(serde_json::Value::as_str);
        if is_error || subtype.map(|value| value != "success").unwrap_or(false) {
            error = format!(
                "CLI error: {} {}",
                subtype.unwrap_or("unknown"),
                text.chars().take(200).collect::<String>()
            );
        } else if !output.status.success() && text.trim().is_empty() {
            error = format!(
                "rc={}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .rev()
                    .take(300)
                    .collect::<String>()
            );
        }

        let workspace = if options.harvest.is_some() {
            let source = session.join(options.harvest.as_deref().unwrap_or("context/harness"));
            if source.is_dir() {
                let destination = session.join("harvest");
                let _ = std::fs::remove_dir_all(&destination);
                copy_tree(&source, &destination)?;
                Some(destination)
            } else {
                None
            }
        } else {
            None
        };

        if text.trim().is_empty() && error.is_empty() {
            error = "empty reply".to_string();
        }
        let ok = !text.trim().is_empty() && error.is_empty();
        let reply = Reply {
            label: label.to_string(),
            text: if ok { text } else { String::new() },
            ok,
            cost_usd: cost,
            wall_s: started.elapsed().as_secs_f64(),
            attempts: 1,
            cached: false,
            channel: "claude_cli".to_string(),
            error,
            audit: Some(session.join("response.md")),
            workspace,
        };
        let _ = std::fs::write(session.join("response.md"), &reply.text);
        if !ok {
            return Err(HarnessError::Proposer(format!(
                "[{label}] claude_cli: {}",
                reply.error
            )));
        }
        Ok(reply)
    }

    fn model_id(&self) -> Option<String> {
        self.model.clone().filter(|model| !model.is_empty())
    }
}

/// The OpenCode channel: a session run by the OpenCode CLI.
///
/// The mission is written to `MISSION.md` in the session's working directory and the prompt
/// asks the agent to read it and save its answer verbatim, so the reply is available both
/// as the final message and as a file.
pub struct OpenCodeProposer {
    /// The upstream OpenCode checkout, run from source through bun.
    pub opencode_dir: PathBuf,
    /// The bun binary.
    pub bun: PathBuf,
    /// The model the sessions use.
    pub model: String,
    /// The model variant.
    pub variant: Option<String>,
    /// Where the audit trail is written.
    pub audit_dir: Option<PathBuf>,
}

impl OpenCodeProposer {
    /// Build the proposer.
    pub fn new(
        opencode_dir: impl Into<PathBuf>,
        bun: impl Into<PathBuf>,
        model: impl Into<String>,
        audit_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            opencode_dir: opencode_dir.into(),
            bun: bun.into(),
            model: model.into(),
            variant: None,
            audit_dir,
        }
    }

    /// The model variant.
    pub fn with_variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// The argv of one session.
    pub fn argv(&self, session: &Path) -> Vec<String> {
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
            "Read MISSION.md first. Do what it asks. Reply with the requested output as your \
             final message AND save it verbatim to output/answer.md."
                .to_string(),
            "--dir".to_string(),
            session.to_string_lossy().into_owned(),
            "--model".to_string(),
            self.model.clone(),
            "--format".to_string(),
            "json".to_string(),
        ];
        if let Some(variant) = &self.variant {
            argv.push("--variant".to_string());
            argv.push(variant.clone());
        }
        argv
    }
}

/// Fold an OpenCode JSONL stream into the final assistant text and the error text.
pub fn fold_opencode_stdout(stdout: &str) -> (String, String) {
    let mut texts: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut saw_json = false;
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if !event.is_object() {
            continue;
        }
        saw_json = true;
        let part = event
            .get("part")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| event.clone());
        let part_type = part
            .get("type")
            .and_then(serde_json::Value::as_str)
            .or_else(|| event.get("type").and_then(serde_json::Value::as_str))
            .unwrap_or("");
        if part_type == "text" {
            if let Some(text) = part.get("text").and_then(serde_json::Value::as_str) {
                if !text.trim().is_empty() {
                    texts.push(text.to_string());
                }
            }
        } else if part_type == "error" {
            let error = event.get("error");
            let message = match error {
                Some(serde_json::Value::Object(map)) => map
                    .get("data")
                    .and_then(|data| data.get("message"))
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| map.get("name").and_then(serde_json::Value::as_str))
                    .unwrap_or_default()
                    .to_string(),
                Some(serde_json::Value::String(body)) => body.clone(),
                _ => String::new(),
            };
            if !message.trim().is_empty() {
                errors.push(message);
            }
        }
    }
    if !saw_json {
        return (stdout.trim().to_string(), String::new());
    }
    (
        texts.join("\n\n"),
        errors
            .join("; ")
            .chars()
            .rev()
            .take(300)
            .collect::<String>()
            .chars()
            .rev()
            .collect(),
    )
}

/// Sum `part.cost` over the step-finish events of an OpenCode JSONL stream.
pub fn opencode_cost(stdout: &str) -> f64 {
    let mut total = 0.0f64;
    for line in stdout.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if !event.is_object() {
            continue;
        }
        let part = event
            .get("part")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| event.clone());
        let part_type = part
            .get("type")
            .and_then(serde_json::Value::as_str)
            .or_else(|| event.get("type").and_then(serde_json::Value::as_str))
            .unwrap_or("");
        if matches!(part_type, "step-finish" | "step_finish") {
            if let Some(cost) = part.get("cost").and_then(serde_json::Value::as_f64) {
                total += cost;
            }
        }
    }
    (total * 1_000_000.0).round() / 1_000_000.0
}

#[async_trait]
impl Proposer for OpenCodeProposer {
    async fn call(
        &self,
        mission: &str,
        context_dir: Option<&Path>,
        label: &str,
        options: CallOptions,
    ) -> Result<Reply> {
        let started = Instant::now();
        let session = self
            .audit_dir
            .as_ref()
            .map(|dir| dir.join("sessions").join(sanitize(label)))
            .unwrap_or_else(|| {
                std::env::temp_dir()
                    .join("phoenix-harness-opencode")
                    .join(sanitize(label))
            });
        let _ = std::fs::remove_dir_all(&session);
        std::fs::create_dir_all(&session)?;
        if let Some(context_dir) = context_dir {
            if context_dir.is_dir() {
                copy_tree(context_dir, &session.join("context"))?;
            }
        }
        let body = if options.system.is_empty() {
            mission.to_string()
        } else {
            format!(
                "# SYSTEM INSTRUCTIONS\n\n{}\n\n# END\n\n{}",
                options.system, mission
            )
        };
        std::fs::write(session.join("MISSION.md"), &body)?;
        std::fs::create_dir_all(session.join("output"))?;

        let argv = self.argv(&session);
        let mut env: BTreeMap<String, String> = std::env::vars().collect();
        let mut allow = serde_json::Map::new();
        allow.insert(
            "*".to_string(),
            serde_json::Value::String("deny".to_string()),
        );
        allow.insert(
            session.to_string_lossy().into_owned(),
            serde_json::Value::String("allow".to_string()),
        );
        allow.insert(
            format!("{}/**", session.to_string_lossy()),
            serde_json::Value::String("allow".to_string()),
        );
        env.insert(
            "OPENCODE_PERMISSION".to_string(),
            serde_json::to_string(&serde_json::Value::Object(allow)).unwrap_or_default(),
        );
        env.insert(
            "XDG_DATA_HOME".to_string(),
            session.join(".ocdata").to_string_lossy().into_owned(),
        );
        env.insert(
            "XDG_STATE_HOME".to_string(),
            session.join(".ocstate").to_string_lossy().into_owned(),
        );

        let output = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .current_dir(&session)
            .envs(&env)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .map_err(|error| {
                HarnessError::Proposer(format!("could not start OpenCode: {error}"))
            })?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let cost = opencode_cost(&stdout);

        let answer_path = session.join("output").join("answer.md");
        let mut text = std::fs::read_to_string(&answer_path).unwrap_or_default();
        let (folded, mut error) = fold_opencode_stdout(&stdout);
        if text.trim().is_empty() {
            text = folded;
        }
        if text.trim().is_empty() && error.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            error = format!(
                "rc={}: {}",
                output.status,
                stderr.lines().rev().take(3).collect::<Vec<_>>().join(" | ")
            );
        }

        let workspace = if options.harvest.is_some() {
            let source = session.join(options.harvest.as_deref().unwrap_or("context/harness"));
            if source.is_dir() {
                let destination = session.join("harvest");
                let _ = std::fs::remove_dir_all(&destination);
                copy_tree(&source, &destination)?;
                Some(destination)
            } else {
                None
            }
        } else {
            None
        };

        let ok = !text.trim().is_empty() && error.is_empty();
        let reply = Reply {
            label: label.to_string(),
            text: if ok { text } else { String::new() },
            ok,
            cost_usd: cost,
            wall_s: started.elapsed().as_secs_f64(),
            attempts: 1,
            cached: false,
            channel: "opencode".to_string(),
            error,
            audit: Some(session.join("response.md")),
            workspace,
        };
        let _ = std::fs::write(session.join("response.md"), &reply.text);
        if !ok {
            return Err(HarnessError::Proposer(format!(
                "[{label}] opencode: {}",
                reply.error
            )));
        }
        Ok(reply)
    }

    fn model_id(&self) -> Option<String> {
        if self.model.is_empty() {
            None
        } else {
            Some(self.model.clone())
        }
    }
}

/// The maximum length of a system prompt that may be passed as an argument.
const SYSTEM_ARG_MAX: usize = 120_000;

/// Make a label safe to use as a path segment.
pub fn sanitize(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("session");
    }
    out
}

/// Content-address one call, including its evidence and its mode/task workspace path.
///
/// The resolved path is part of the key: two modes can have byte-identical evidence and must
/// still be independent draws.
pub fn call_fingerprint(
    label: &str,
    mission: &str,
    system: &str,
    context_dir: Option<&Path>,
) -> String {
    let mut hasher = Sha256::new();
    for value in [label, mission, system] {
        hasher.update(value.as_bytes());
        hasher.update([0u8]);
    }
    if let Some(root) = context_dir {
        hasher.update(root.to_string_lossy().as_bytes());
        hasher.update([0u8]);
        if root.is_dir() {
            let mut files: Vec<(PathBuf, PathBuf)> = walkdir::WalkDir::new(root)
                .sort_by_file_name()
                .into_iter()
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().is_file())
                .filter_map(|entry| {
                    let rel = entry.path().strip_prefix(root).ok()?;
                    Some((rel.to_path_buf(), entry.path().to_path_buf()))
                })
                .collect();
            files.sort();
            for (rel, path) in files {
                if rel.components().any(|c| c.as_os_str() == "__pycache__") {
                    continue;
                }
                hasher.update(rel.to_string_lossy().as_bytes());
                hasher.update([0u8]);
                match std::fs::read(&path) {
                    Ok(bytes) => hasher.update(&bytes),
                    Err(error) => {
                        hasher.update(format!("<unreadable:{error}>").as_bytes());
                    }
                }
                hasher.update([0u8]);
            }
        }
    }
    hex::encode(&hasher.finalize()[..8])
}

/// Copy a tree, creating the destination.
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

/// A temporary directory for a harvested workspace that had no audit directory.
fn session_root_temp() -> PathBuf {
    std::env::temp_dir().join("phoenix-harness-harvest")
}

/// Extract the notes from a reply, if it carries a `<notes>` block.
pub fn extract_notes(text: &str) -> Option<String> {
    let start = text.find("<notes>")? + "<notes>".len();
    let end = text[start..].find("</notes>")? + start;
    Some(text[start..end].trim().to_string())
}

/// Build the tool call a session issues, for tests and for offline replays.
pub fn tool_call(name: &str, arguments: serde_json::Value) -> ToolCall {
    ToolCall::new(name, arguments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_stable_and_content_addressed() {
        let dir = tempfile::tempdir().unwrap();
        let first = call_fingerprint("a", "mission", "system", Some(dir.path()));
        let second = call_fingerprint("a", "mission", "system", Some(dir.path()));
        assert_eq!(first, second);
        let different = call_fingerprint("a", "mission", "system", None);
        assert_ne!(first, different);
    }

    #[test]
    fn notes_are_extracted_from_a_reply() {
        let reply = "some prose\n<notes>\nkept -> x -> because\n</notes>\nmore";
        assert_eq!(
            extract_notes(reply).as_deref(),
            Some("kept -> x -> because")
        );
        assert!(extract_notes("no notes here").is_none());
    }

    #[tokio::test]
    async fn the_offline_proposer_writes_its_tree() {
        let dir = tempfile::tempdir().unwrap();
        let context = dir.path().join("context");
        std::fs::create_dir_all(&context).unwrap();
        let proposer = OfflineProposer {
            trees: BTreeMap::from([(
                "inv".to_string(),
                HarnessTree::from([(
                    "systemprompt.md".to_string(),
                    "You are Phoenix.".to_string(),
                )]),
            )]),
            replies: BTreeMap::new(),
            default_reply: "<notes>done</notes>".to_string(),
        };
        let reply = proposer
            .call(
                "mission",
                Some(&context),
                "inv1",
                CallOptions {
                    harvest: Some("harness".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(reply.ok);
        let workspace = reply.workspace.unwrap();
        assert!(workspace.join("systemprompt.md").is_file());
    }
}
