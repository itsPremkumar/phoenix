//! Background job runtime (phoenix.jobs).
//!
//! A job is a long-running producer that outlives one tool call. The registry is
//! kind-agnostic: bash commands, PTY sends and anything else share one id space
//! and one lifecycle. Status is a closed set; a settled job never returns to
//! running, and a kill on a settled job is refused rather than reported as done.
//!
//! Output is bounded. A producer keeps writing; the registry keeps a cap and
//! reports truncation, so a chatty process cannot grow memory without limit.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use phoenix_core::{RiskLevel, ToolOutput, ToolSource, ToolSpec};
use phoenix_plugin_sdk::{
    PhoenixPlugin, PhoenixTool, PhoenixToolContext, PluginCategory, PluginContext, PluginManifest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;

/// The service name.
pub const JOBS_SERVICE: &str = "jobs.registry";
/// The list tool.
pub const LIST_TOOL: &str = "job_list";
/// The output tool.
pub const READ_TOOL: &str = "job_output";
/// The kill tool.
pub const KILL_TOOL: &str = "job_kill";
/// Default retained output, in bytes.
pub const DEFAULT_OUTPUT_CAP: usize = 256 * 1024;
/// The scope used when the host supplies no identity.
pub const UNBOUND_SCOPE: &str = "session:unbound";

/// A job identity: kind plus 16 lowercase hex characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JobId(String);

impl JobId {
    /// Mint an id for one producer kind.
    pub fn mint(kind: &str) -> Self {
        let hex: String = uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(16)
            .collect();
        Self(format!("{kind}-{hex}"))
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for JobId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    /// Producing.
    Running,
    /// A stop was requested; the producer has not settled.
    Stopping,
    /// Finished normally.
    Completed,
    /// Stopped on request.
    Killed,
    /// Finished with an error.
    Failed,
}

impl JobStatus {
    /// Whether no further transition is possible.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Killed | Self::Failed)
    }
}

/// One job as a consumer sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobView {
    /// Job id.
    pub id: String,
    /// Owning scope.
    pub owner: String,
    /// Producer kind.
    pub kind: String,
    /// Producer label.
    pub label: String,
    /// Lifecycle state.
    pub status: JobStatus,
    /// Registration time.
    pub started_at_ms: u64,
    /// Settlement time, when settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    /// Producer detail after settlement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Retained bytes.
    pub output_bytes: usize,
    /// Whether older output was dropped.
    pub truncated: bool,
}

/// One read of a job's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobOutput {
    /// The job.
    pub view: JobView,
    /// Output from the requested offset.
    pub output: String,
    /// Offset to pass to the next read.
    pub next_offset: usize,
    /// Whether this read hit its own byte limit.
    pub truncated: bool,
}

/// Why an operation failed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum JobError {
    /// No job owns that id.
    #[error("job {0} is unknown")]
    Unknown(String),
    /// The job already settled.
    #[error("job {0} already settled as {1:?}")]
    Settled(String, JobStatus),
    /// The output request was malformed.
    #[error("invalid job request: {0}")]
    Invalid(String),
}

#[derive(Debug)]
struct Job {
    view: JobView,
    buffer: Vec<u8>,
    cap: usize,
}

/// The registry.
#[derive(Debug)]
pub struct JobRegistry {
    jobs: Mutex<BTreeMap<String, Job>>,
    cap: usize,
}

impl JobRegistry {
    /// Build a registry with a per-job output cap.
    pub fn new(cap: usize) -> Self {
        Self {
            jobs: Mutex::new(BTreeMap::new()),
            cap: cap.max(1024),
        }
    }

    /// Register a job and return its id.
    pub fn start(&self, owner: &str, kind: &str, label: &str) -> JobId {
        let id = JobId::mint(kind);
        let view = JobView {
            id: id.to_string(),
            owner: owner.to_string(),
            kind: kind.to_string(),
            label: label.to_string(),
            status: JobStatus::Running,
            started_at_ms: now_ms(),
            finished_at_ms: None,
            detail: None,
            output_bytes: 0,
            truncated: false,
        };
        let job = Job {
            view,
            buffer: Vec::new(),
            cap: self.cap,
        };
        self.jobs
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(id.to_string(), job);
        id
    }

    /// Append producer output. Returns the retained byte count.
    pub fn append(&self, id: &str, bytes: &[u8]) -> Result<usize, JobError> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        let job = jobs
            .get_mut(id)
            .ok_or_else(|| JobError::Unknown(id.to_string()))?;
        if job.view.status.is_terminal() {
            return Err(JobError::Settled(id.to_string(), job.view.status));
        }
        for byte in bytes {
            if job.buffer.len() >= job.cap {
                job.view.truncated = true;
                break;
            }
            job.buffer.push(*byte);
        }
        job.view.output_bytes = job.buffer.len();
        Ok(job.buffer.len())
    }

    /// Settle a job once.
    pub fn settle(
        &self,
        id: &str,
        status: JobStatus,
        detail: Option<String>,
    ) -> Result<JobView, JobError> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        let job = jobs
            .get_mut(id)
            .ok_or_else(|| JobError::Unknown(id.to_string()))?;
        if job.view.status.is_terminal() {
            return Err(JobError::Settled(id.to_string(), job.view.status));
        }
        if !status.is_terminal() {
            return Err(JobError::Invalid(
                "settle requires a terminal status".into(),
            ));
        }
        job.view.status = status;
        job.view.finished_at_ms = Some(now_ms());
        job.view.detail = detail;
        Ok(job.view.clone())
    }

    /// Request a stop. A settled job is refused.
    pub fn kill(&self, id: &str) -> Result<JobView, JobError> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        let job = jobs
            .get_mut(id)
            .ok_or_else(|| JobError::Unknown(id.to_string()))?;
        if job.view.status.is_terminal() {
            return Err(JobError::Settled(id.to_string(), job.view.status));
        }
        job.view.status = JobStatus::Killed;
        job.view.finished_at_ms = Some(now_ms());
        job.view.detail = Some("stopped on request".into());
        Ok(job.view.clone())
    }

    /// Every job owned by one scope, newest first.
    pub fn list(&self, owner: &str) -> Vec<JobView> {
        let jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        let mut views: Vec<JobView> = jobs
            .values()
            .filter(|job| job.view.owner == owner)
            .map(|job| job.view.clone())
            .collect();
        views.sort_by_key(|view| std::cmp::Reverse(view.started_at_ms));
        views
    }

    /// One job.
    pub fn view(&self, id: &str) -> Result<JobView, JobError> {
        let jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        jobs.get(id)
            .map(|job| job.view.clone())
            .ok_or_else(|| JobError::Unknown(id.to_string()))
    }

    /// Read retained output from a byte offset.
    pub fn output(&self, id: &str, offset: usize, max_bytes: usize) -> Result<JobOutput, JobError> {
        let jobs = self.jobs.lock().unwrap_or_else(|error| error.into_inner());
        let job = jobs
            .get(id)
            .ok_or_else(|| JobError::Unknown(id.to_string()))?;
        if offset > job.buffer.len() {
            return Err(JobError::Invalid(format!(
                "offset {offset} is past the retained {} bytes",
                job.buffer.len()
            )));
        }
        let budget = max_bytes.max(1);
        let end = (offset + budget).min(job.buffer.len());
        let slice = &job.buffer[offset..end];
        let output = String::from_utf8_lossy(slice).into_owned();
        Ok(JobOutput {
            view: job.view.clone(),
            output,
            next_offset: end,
            truncated: end < job.buffer.len(),
        })
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn owner_from(context: &PhoenixToolContext) -> String {
    context
        .thread_id
        .map(|thread| thread.to_string())
        .unwrap_or_else(|| UNBOUND_SCOPE.to_string())
}

/// The list tool.
pub struct JobListTool {
    registry: std::sync::Arc<JobRegistry>,
}

impl JobListTool {
    /// Build the tool.
    pub fn new(registry: std::sync::Arc<JobRegistry>) -> Self {
        Self { registry }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            LIST_TOOL,
            "List this session's background jobs with their status and retained output size.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(10_000)
        .with_categories(&["jobs"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: JobsPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for JobListTool {
    fn plugin_id(&self) -> &str {
        JobsPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, _arguments: &Value) -> ToolOutput {
        self.execute_with_context(&Value::Null, &PhoenixToolContext::default())
            .await
    }

    async fn execute_with_context(
        &self,
        _arguments: &Value,
        context: &PhoenixToolContext,
    ) -> ToolOutput {
        let jobs = self.registry.list(&owner_from(context));
        let mut content = format!("{} job(s)", jobs.len());
        for job in &jobs {
            content.push_str(&format!(
                "\n- {} [{}] {} ({} bytes)",
                job.id, job.kind, job.label, job.output_bytes
            ));
        }
        ToolOutput::ok(content).with_structured(serde_json::to_value(&jobs).unwrap_or(Value::Null))
    }
}

/// The output tool.
pub struct JobOutputTool {
    registry: std::sync::Arc<JobRegistry>,
}

impl JobOutputTool {
    /// Build the tool.
    pub fn new(registry: std::sync::Arc<JobRegistry>) -> Self {
        Self { registry }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            READ_TOOL,
            "Read a background job's retained output from a byte offset. Pass next_offset to continue.",
            json!({
                "type": "object",
                "properties": {
                    "job_id": {"type": "string"},
                    "offset": {"type": "integer", "minimum": 0},
                    "max_bytes": {"type": "integer", "minimum": 1, "maximum": 262144}
                },
                "required": ["job_id"],
                "additionalProperties": false
            }),
            RiskLevel::ReadOnly,
        )
        .with_timeout_ms(15_000)
        .with_max_output_bytes(DEFAULT_OUTPUT_CAP)
        .with_categories(&["jobs"])
        .with_idempotent(true)
        .with_source(ToolSource::Plugin {
            plugin: JobsPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for JobOutputTool {
    fn plugin_id(&self) -> &str {
        JobsPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(job_id) = arguments.get("job_id").and_then(Value::as_str) else {
            return ToolOutput::error("job_id is required");
        };
        let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let max_bytes = arguments
            .get("max_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(32 * 1024) as usize;
        match self.registry.output(job_id, offset, max_bytes) {
            Ok(read) => {
                let mut content = read.output.clone();
                if read.truncated {
                    content.push_str(&format!(
                        "\n[more output available; next offset {}]",
                        read.next_offset
                    ));
                }
                ToolOutput::ok(content)
                    .with_structured(serde_json::to_value(&read).unwrap_or(Value::Null))
            }
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The kill tool.
pub struct JobKillTool {
    registry: std::sync::Arc<JobRegistry>,
}

impl JobKillTool {
    /// Build the tool.
    pub fn new(registry: std::sync::Arc<JobRegistry>) -> Self {
        Self { registry }
    }

    fn spec() -> ToolSpec {
        ToolSpec::new(
            KILL_TOOL,
            "Stop a running background job. A job that already settled is refused.",
            json!({
                "type": "object",
                "properties": {"job_id": {"type": "string"}},
                "required": ["job_id"],
                "additionalProperties": false
            }),
            RiskLevel::Mutating,
        )
        .with_timeout_ms(15_000)
        .with_categories(&["jobs"])
        .with_idempotent(false)
        .with_source(ToolSource::Plugin {
            plugin: JobsPlugin::ID.to_string(),
        })
    }
}

#[async_trait::async_trait]
impl PhoenixTool for JobKillTool {
    fn plugin_id(&self) -> &str {
        JobsPlugin::ID
    }

    fn spec(&self) -> ToolSpec {
        Self::spec()
    }

    async fn execute(&self, arguments: &Value) -> ToolOutput {
        let Some(job_id) = arguments.get("job_id").and_then(Value::as_str) else {
            return ToolOutput::error("job_id is required");
        };
        match self.registry.kill(job_id) {
            Ok(view) => ToolOutput::ok(format!("job {} is {}", view.id, "killed"))
                .with_structured(serde_json::to_value(&view).unwrap_or(Value::Null)),
            Err(error) => ToolOutput::error(error.to_string()),
        }
    }
}

/// The plugin (phoenix.jobs).
pub struct JobsPlugin {
    manifest: PluginManifest,
    registry: std::sync::Arc<JobRegistry>,
}

impl JobsPlugin {
    /// The plugin identity.
    pub const ID: &'static str = "phoenix.jobs";

    /// Build the plugin.
    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("scheduling", "jobs"));
        manifest.capabilities.extend([
            "jobs.background".to_string(),
            "jobs.output.bounded".to_string(),
        ]);
        manifest.requested_permissions.extend([
            "services.register".to_string(),
            "tools.register".to_string(),
        ]);
        Self {
            manifest,
            registry: std::sync::Arc::new(JobRegistry::new(DEFAULT_OUTPUT_CAP)),
        }
    }

    /// The shared registry.
    pub fn registry(&self) -> std::sync::Arc<JobRegistry> {
        self.registry.clone()
    }
}

impl Default for JobsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for JobsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(JOBS_SERVICE, self.registry.clone())
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(JobListTool::new(self.registry.clone())))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(JobOutputTool::new(
                self.registry.clone(),
            )))
            .map_err(|error| error.to_string())?;
        context
            .register_tool(std::sync::Arc::new(JobKillTool::new(self.registry.clone())))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> JobRegistry {
        JobRegistry::new(8)
    }

    #[test]
    fn a_job_lists_under_its_owner_only() {
        let registry = registry();
        let mine = registry.start("thread-a", "bash", "build");
        registry.start("thread-b", "bash", "other");
        let listed = registry.list("thread-a");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, mine.to_string());
    }

    #[test]
    fn output_reads_advance_by_offset() {
        let registry = registry();
        let id = registry.start("a", "bash", "log");
        registry.append(&id.to_string(), b"hello world").unwrap();
        let first = registry.output(&id.to_string(), 0, 5).unwrap();
        assert_eq!(first.output, "hello");
        assert!(first.truncated);
        assert_eq!(first.next_offset, 5);
        let second = registry.output(&id.to_string(), 5, 100).unwrap();
        assert_eq!(second.output, " world");
        assert!(!second.truncated);
    }

    #[test]
    fn retained_output_is_capped() {
        let registry = JobRegistry::new(1024);
        let id = registry.start("a", "bash", "chatty");
        registry.append(&id.to_string(), &vec![b'x'; 4096]).unwrap();
        let view = registry.view(&id.to_string()).unwrap();
        assert_eq!(view.output_bytes, 1024);
        assert!(view.truncated);
    }

    #[test]
    fn killed_jobs_are_terminal_and_cannot_be_killed_twice() {
        let registry = registry();
        let id = registry.start("a", "bash", "run");
        registry.kill(&id.to_string()).unwrap();
        let error = registry.kill(&id.to_string()).unwrap_err();
        assert!(matches!(error, JobError::Settled(_, JobStatus::Killed)));
        assert!(registry.append(&id.to_string(), b"late").is_err());
    }

    #[test]
    fn settling_requires_a_terminal_status() {
        let registry = registry();
        let id = registry.start("a", "bash", "run");
        assert!(registry
            .settle(&id.to_string(), JobStatus::Running, None)
            .is_err());
        let view = registry
            .settle(&id.to_string(), JobStatus::Completed, Some("ok".into()))
            .unwrap();
        assert_eq!(view.status, JobStatus::Completed);
        assert!(view.finished_at_ms.is_some());
    }

    #[test]
    fn an_unknown_job_is_reported() {
        let registry = registry();
        assert!(matches!(
            registry.view("bash-missing"),
            Err(JobError::Unknown(_))
        ));
    }

    #[test]
    fn an_offset_past_the_end_is_refused() {
        let registry = registry();
        let id = registry.start("a", "bash", "x");
        registry.append(&id.to_string(), b"abc").unwrap();
        assert!(matches!(
            registry.output(&id.to_string(), 99, 10),
            Err(JobError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn the_tools_share_one_registry() {
        let plugin = JobsPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        grants.insert("tools.register".to_string());
        let context = PluginContext::for_test(JobsPlugin::ID, grants);
        plugin.activate(context.clone()).await.unwrap();
        let names = context.tool_names();
        for tool in [LIST_TOOL, READ_TOOL, KILL_TOOL] {
            assert!(names.contains(&tool.to_string()), "{tool}");
        }
        let id = plugin.registry().start("thread-a", "bash", "demo");
        let list = JobListTool::new(plugin.registry());
        let output = list
            .execute_with_context(
                &Value::Null,
                &PhoenixToolContext {
                    thread_id: None,
                    ..PhoenixToolContext::default()
                },
            )
            .await;
        assert!(!output.is_error);
        assert!(plugin.registry().view(&id.to_string()).is_ok());
    }
}
