use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use phoenix_agent::{AgentRunner, AgentStreamEvent};
use phoenix_config::Config;
use phoenix_core::ThreadId;
use phoenix_models::ModelRouter;
use phoenix_storage_surrealdb::Store;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::{HarnessError, Result};
use crate::spec::{Install, RunOutcome, RunRequest, Substrate};
use crate::surface::phoenix_surface;
use crate::tree::{self, HarnessTree, SurfaceSpec};

pub struct PhoenixSubstrate {
    config: Config,
    store: Arc<Store>,
    models: ModelRouter,
    surface: SurfaceSpec,
    workspace_root: PathBuf,
    model: Option<String>,
}

impl PhoenixSubstrate {
    /// AL-06: `None` means no price was known, which is different from a
    /// measured `Some(0.0)` free run. A failed totals read is unknown too.
    async fn rollout_cost(&self, agent_run_id: Option<&str>) -> Option<f64> {
        let run_id = agent_run_id?;
        match self.store.usage_totals(Some(run_id.to_string())).await {
            Ok(totals) if totals.cost_unknown && totals.cost_micros == 0 => None,
            Ok(totals) => Some(totals.cost_micros as f64 / 1_000_000.0),
            Err(error) => {
                tracing::warn!(run_id, %error, "harness rollout cost is unknown");
                None
            }
        }
    }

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

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    pub fn surface(&self) -> &SurfaceSpec {
        &self.surface
    }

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
        self.workspace_root.join("runs").join(sanitize(run_id))
    }

    async fn execute(&self, request: &RunRequest, install: &Install) -> Result<RunOutcome> {
        let started = std::time::Instant::now();
        let run_dir = self.run_root(&request.run_id);
        std::fs::create_dir_all(&run_dir)?;

        let workspace = run_dir.join("workspace");
        std::fs::create_dir_all(&workspace)?;

        // The durable record of this rollout's outcome. It is written even
        // when the caller stops waiting, so a disconnected client cannot leave
        // a run that looks indefinitely in progress.
        let mut status = RunStatusGuard::begin(&run_dir, &request.run_id)?;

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
        let mut agent_run_id: Option<String> = None;
        let cancellation = CancellationToken::new();
        let mut cancellation_guard = TurnCancellationGuard::new(cancellation.clone());
        let mut events = runner.execute_turn_stream_cancellable(
            thread_id,
            request.task_ref.clone(),
            cancellation.clone(),
        );
        let turn_result = match tokio::time::timeout(
            Duration::from_secs(request.timeout),
            collect_turn_events(
                &mut events,
                &mut trajectory,
                &mut deliverable,
                &mut agent_run_id,
            ),
        )
        .await
        {
            Ok(result) => result,
            Err(_) => {
                cancellation.cancel();
                Err(HarnessError::Substrate(format!(
                    "the Phoenix agent turn exceeded its {} second timeout",
                    request.timeout
                )))
            }
        };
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
        for entry in walkdir::WalkDir::new(&workspace).sort_by_file_name() {
            let entry = entry.map_err(|error| {
                HarnessError::Substrate(format!(
                    "could not enumerate generated workspace files: {error}"
                ))
            })?;
            if entry.file_type().is_file() {
                files.push(entry.path().to_path_buf());
            }
        }
        let file_paths = files
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect::<Vec<_>>();
        std::fs::write(
            run_dir.join("files.json"),
            serde_json::to_string_pretty(&file_paths)?,
        )?;

        match &turn_result {
            Ok(()) => status.finish(RunState::Completed, None)?,
            Err(error) => {
                if let Err(status_error) = status.finish(RunState::Failed, Some(error.to_string()))
                {
                    tracing::error!(
                        run_id = %request.run_id,
                        %status_error,
                        "could not persist the failed run status"
                    );
                }
            }
        }
        turn_result?;
        cancellation_guard.disarm();

        let cost = self.rollout_cost(agent_run_id.as_deref()).await;
        Ok(RunOutcome {
            run_dir,
            deliverable,
            trajectory: rendered,
            files,
            cost_usd: cost.unwrap_or(0.0),
            cost_unknown: cost.is_none(),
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

/// File holding the durable outcome of one rollout.
const RUN_STATUS_FILE: &str = "status.json";

const RUN_STATUS_VERSION: u32 = 1;

/// How a rollout ended, as persisted in [`RUN_STATUS_FILE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RunState {
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RunStatus {
    version: u32,
    run_id: String,
    state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    at_unix: f64,
}

impl RunStatus {
    fn new(run_id: &str, state: RunState, detail: Option<String>) -> Self {
        Self {
            version: RUN_STATUS_VERSION,
            run_id: run_id.to_string(),
            state,
            detail,
            at_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |since| since.as_secs_f64()),
        }
    }
}

fn run_status_path(run_dir: &Path) -> PathBuf {
    run_dir.join(RUN_STATUS_FILE)
}

/// The stored status of a run, or `None` when it has no record yet.
///
/// A malformed record is a typed error, not an absent record: callers must
/// never overwrite evidence they could not read.
fn read_run_status(run_dir: &Path) -> Result<Option<RunStatus>> {
    let path = run_status_path(run_dir);
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let status = serde_json::from_str::<RunStatus>(&body).map_err(|error| {
        HarnessError::Substrate(format!(
            "the run status at {} is malformed: {error}",
            path.display()
        ))
    })?;
    Ok(Some(status))
}

fn write_run_status(run_dir: &Path, status: &RunStatus) -> Result<()> {
    let path = run_status_path(run_dir);
    // Write-then-rename so a crash mid-write cannot leave a truncated record
    // that a later reader would have to treat as malformed.
    let temporary = run_dir.join(format!("{RUN_STATUS_FILE}.tmp"));
    std::fs::write(&temporary, serde_json::to_vec_pretty(status)?)?;
    std::fs::rename(&temporary, &path)?;
    Ok(())
}

/// Keeps the durable run status terminal even when the future is dropped.
///
/// [`RunStatusGuard::begin`] refuses to run over an unreadable record.
/// [`RunStatusGuard::finish`] writes the terminal state and disarms the drop
/// path; an armed guard dropped mid-run records `cancelled`, which is what a
/// disconnected client (or an outer timeout) leaves behind.
#[derive(Debug)]
struct RunStatusGuard {
    run_dir: PathBuf,
    run_id: String,
    armed: bool,
}

impl RunStatusGuard {
    fn begin(run_dir: &Path, run_id: &str) -> Result<Self> {
        // A record we cannot read is evidence we must not overwrite. A
        // readable record from an earlier invocation is superseded: the
        // completion marker is not durable, so the same run id can
        // legitimately execute again.
        if let Some(previous) = read_run_status(run_dir)? {
            tracing::debug!(
                run_id = %previous.run_id,
                state = ?previous.state,
                "superseding an earlier run status"
            );
        }
        write_run_status(run_dir, &RunStatus::new(run_id, RunState::Running, None))?;
        Ok(Self {
            run_dir: run_dir.to_path_buf(),
            run_id: run_id.to_string(),
            armed: true,
        })
    }

    fn finish(&mut self, state: RunState, detail: Option<String>) -> Result<()> {
        self.armed = false;
        write_run_status(&self.run_dir, &RunStatus::new(&self.run_id, state, detail))
    }
}

impl Drop for RunStatusGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let detail = Some("the run was dropped before it recorded a terminal state".to_string());
        let status = RunStatus::new(&self.run_id, RunState::Cancelled, detail);
        if let Err(error) = write_run_status(&self.run_dir, &status) {
            tracing::warn!(
                run_id = %self.run_id,
                %error,
                "could not persist the cancelled run status"
            );
        }
    }
}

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

struct TurnCancellationGuard {
    cancellation: CancellationToken,
    armed: bool,
}

impl TurnCancellationGuard {
    fn new(cancellation: CancellationToken) -> Self {
        Self {
            cancellation,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TurnCancellationGuard {
    fn drop(&mut self) {
        if self.armed {
            self.cancellation.cancel();
        }
    }
}

async fn collect_turn_events(
    events: &mut tokio::sync::mpsc::Receiver<AgentStreamEvent>,
    trajectory: &mut Vec<String>,
    deliverable: &mut String,
    agent_run_id: &mut Option<String>,
) -> Result<()> {
    loop {
        match events.recv().await {
            Some(AgentStreamEvent::Started { run_id }) => {
                *agent_run_id = Some(run_id);
            }
            Some(AgentStreamEvent::TextDelta { text, .. }) => {
                deliverable.push_str(&text);
            }
            Some(AgentStreamEvent::ToolCallStarted {
                tool, arguments, ..
            }) => {
                let arguments = serde_json::to_string(&arguments)?;
                trajectory.push(format!("[ACTION] {tool}({arguments})"));
            }
            Some(AgentStreamEvent::ToolCallCompleted {
                tool,
                is_error,
                output,
                ..
            }) => {
                let tag = if is_error {
                    "OBSERVATION ERROR"
                } else {
                    "OBSERVATION"
                };
                trajectory.push(format!("[{tag}] {tool}: {output}"));
            }
            Some(AgentStreamEvent::Error {
                message, cancelled, ..
            }) => {
                let disposition = if cancelled { "was cancelled" } else { "failed" };
                trajectory.push(format!("[ERROR] {message}"));
                return Err(HarnessError::Substrate(format!(
                    "the Phoenix agent turn {disposition}: {message}"
                )));
            }
            Some(AgentStreamEvent::Completed { .. }) => return Ok(()),
            Some(_) => {}
            None => {
                return Err(HarnessError::Substrate(
                    "the Phoenix agent event stream ended without a terminal event".into(),
                ));
            }
        }
    }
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

    #[tokio::test]
    async fn completed_agent_streams_are_accepted() {
        let (sender, mut events) = tokio::sync::mpsc::channel(2);
        let sent = sender
            .send(AgentStreamEvent::Completed {
                message_id: "message-1".into(),
                run_id: "run-1".into(),
            })
            .await;
        assert!(sent.is_ok());
        let mut trajectory = Vec::new();
        let mut deliverable = String::new();
        let mut run_id = None;

        let outcome =
            collect_turn_events(&mut events, &mut trajectory, &mut deliverable, &mut run_id).await;

        assert!(outcome.is_ok());
    }

    #[tokio::test]
    async fn agent_stream_errors_fail_the_rollout() {
        let (sender, mut events) = tokio::sync::mpsc::channel(1);
        let sent = sender
            .send(AgentStreamEvent::Error {
                message: "provider unavailable".into(),
                cancelled: false,
            })
            .await;
        assert!(sent.is_ok());
        let mut trajectory = Vec::new();
        let mut deliverable = String::new();
        let mut run_id = None;

        let outcome =
            collect_turn_events(&mut events, &mut trajectory, &mut deliverable, &mut run_id).await;

        assert!(matches!(
            outcome,
            Err(HarnessError::Substrate(message)) if message.contains("provider unavailable")
        ));
    }

    #[tokio::test]
    async fn a_stream_closed_without_a_terminal_event_fails_the_rollout() {
        let (sender, mut events) = tokio::sync::mpsc::channel(1);
        drop(sender);
        let mut trajectory = Vec::new();
        let mut deliverable = String::new();
        let mut run_id = None;

        let outcome =
            collect_turn_events(&mut events, &mut trajectory, &mut deliverable, &mut run_id).await;

        assert!(matches!(outcome, Err(HarnessError::Substrate(_))));
    }

    #[test]
    fn dropping_an_active_turn_guard_cancels_the_agent() {
        let cancellation = CancellationToken::new();
        let guard = TurnCancellationGuard::new(cancellation.clone());
        drop(guard);

        assert!(cancellation.is_cancelled());
    }

    #[test]
    fn a_run_without_a_status_file_has_no_record() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_run_status(dir.path()).unwrap().is_none());
    }

    #[test]
    fn a_finished_run_status_survives_the_guard_drop() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard = RunStatusGuard::begin(dir.path(), "run-1").unwrap();
        assert_eq!(
            read_run_status(dir.path()).unwrap().unwrap().state,
            RunState::Running
        );
        guard.finish(RunState::Completed, None).unwrap();
        drop(guard);

        let status = read_run_status(dir.path()).unwrap().unwrap();
        assert_eq!(status.state, RunState::Completed);
        assert_eq!(status.run_id, "run-1");
        assert_eq!(status.version, RUN_STATUS_VERSION);
    }

    #[test]
    fn a_dropped_run_is_recorded_as_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        {
            let _guard = RunStatusGuard::begin(dir.path(), "run-2").unwrap();
        }
        let status = read_run_status(dir.path()).unwrap().unwrap();
        assert_eq!(status.state, RunState::Cancelled);
        assert!(
            status
                .detail
                .as_deref()
                .unwrap_or_default()
                .contains("dropped"),
            "{status:?}"
        );
    }

    #[test]
    fn a_failed_run_keeps_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard = RunStatusGuard::begin(dir.path(), "run-3").unwrap();
        guard
            .finish(RunState::Failed, Some("provider unavailable".into()))
            .unwrap();
        drop(guard);

        let status = read_run_status(dir.path()).unwrap().unwrap();
        assert_eq!(status.state, RunState::Failed);
        assert_eq!(status.detail.as_deref(), Some("provider unavailable"));
    }

    #[test]
    fn a_previous_readable_status_is_superseded() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard = RunStatusGuard::begin(dir.path(), "run-4").unwrap();
        guard.finish(RunState::Completed, None).unwrap();
        drop(guard);

        // The completion marker is not durable across processes, so the same
        // run id may execute again; its status is replaced, not duplicated.
        let mut second = RunStatusGuard::begin(dir.path(), "run-4").unwrap();
        assert_eq!(
            read_run_status(dir.path()).unwrap().unwrap().state,
            RunState::Running
        );
        second
            .finish(RunState::Failed, Some("the second attempt failed".into()))
            .unwrap();
        drop(second);
        let status = read_run_status(dir.path()).unwrap().unwrap();
        assert_eq!(status.state, RunState::Failed);
        assert_eq!(status.detail.as_deref(), Some("the second attempt failed"));
    }

    #[test]
    fn a_malformed_stored_status_is_refused_and_preserved() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(RUN_STATUS_FILE), "{not json").unwrap();

        let outcome = RunStatusGuard::begin(dir.path(), "run-5");
        assert!(
            matches!(&outcome, Err(HarnessError::Substrate(message)) if message.contains("malformed")),
            "{outcome:?}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join(RUN_STATUS_FILE)).unwrap(),
            "{not json"
        );
    }

    #[test]
    fn a_retry_after_a_failed_run_is_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let mut guard = RunStatusGuard::begin(dir.path(), "run-6").unwrap();
        guard.finish(RunState::Failed, Some("boom".into())).unwrap();
        drop(guard);

        let retry = RunStatusGuard::begin(dir.path(), "run-6");
        assert!(matches!(&retry, Ok(_)), "{retry:?}");
    }
}
