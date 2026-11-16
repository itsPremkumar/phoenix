use super::error::Result;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginTarget {
    pub channel: &'static str,
    pub chat_id: String,
    pub thread: Option<i32>,
}

impl OriginTarget {
    pub fn deliver_to(&self) -> String {
        match self.thread {
            Some(t) if t != crate::channels::telegram::session_resolve::GENERAL_TOPIC_ID => {
                format!("{}:{}:{}", self.channel, self.chat_id, t)
            }
            _ => format!("{}:{}", self.channel, self.chat_id),
        }
    }
}

#[derive(Clone)]
pub struct ToolExecutionContext {
    pub session_id: Uuid,

    pub working_directory: std::path::PathBuf,

    pub env_vars: HashMap<String, String>,

    pub auto_approve: bool,

    pub timeout_secs: u64,

    pub sudo_callback: Option<crate::agent::SudoCallback>,

    pub ssh_callback: Option<crate::agent::SshPasswordCallback>,

    pub shared_working_directory: Option<Arc<std::sync::RwLock<std::path::PathBuf>>>,

    pub service_context: Option<crate::services::ServiceContext>,

    pub progress_callback: Option<crate::agent::ProgressCallback>,

    pub background_manager:
        Option<Arc<crate::agent::service::background_tasks::BackgroundTaskManager>>,

    pub plan_session_override: Option<Uuid>,

    pub subagent_manager: Option<Arc<crate::tools::subagent::SubAgentManager>>,

    pub session_provider: Option<String>,

    pub origin_target: Option<Arc<OriginTarget>>,

    pub world: Option<Arc<dyn crate::channels::target_resolver::TargetResolution + Send + Sync>>,

    pub parent_tool_registry: Option<Arc<crate::tools::ToolRegistry>>,

    pub headless: bool,

    pub turn_tool_calls: usize,

    pub plan_gate_exempt: bool,

    pub session_notify_enabled: bool,

    pub provider_override: Option<Arc<dyn crate::provider::Provider>>,

    pub guest_scope: bool,
}

impl std::fmt::Debug for ToolExecutionContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolExecutionContext")
            .field("session_id", &self.session_id)
            .field("working_directory", &self.working_directory)
            .field("auto_approve", &self.auto_approve)
            .field("timeout_secs", &self.timeout_secs)
            .field("sudo_callback", &self.sudo_callback.is_some())
            .field("ssh_callback", &self.ssh_callback.is_some())
            .finish()
    }
}

impl ToolExecutionContext {
    pub fn new(session_id: Uuid) -> Self {
        Self {
            session_id,
            working_directory: crate::utils::cwd::launch_cwd(),
            env_vars: HashMap::new(),
            auto_approve: false,
            timeout_secs: 120,
            sudo_callback: None,
            ssh_callback: None,
            shared_working_directory: None,
            service_context: None,
            progress_callback: None,
            background_manager: None,
            plan_session_override: None,
            subagent_manager: None,
            session_provider: None,
            origin_target: None,
            world: None,
            parent_tool_registry: None,
            headless: false,
            turn_tool_calls: 0,
            plan_gate_exempt: false,
            session_notify_enabled: false,
            provider_override: None,
            guest_scope: false,
        }
    }

    pub fn with_guest_scope(mut self, guest_scope: bool) -> Self {
        self.guest_scope = guest_scope;
        self
    }

    pub fn is_guest(&self) -> bool {
        self.guest_scope
    }

    pub fn with_provider_override(
        mut self,
        provider: Arc<dyn crate::provider::Provider>,
    ) -> Self {
        self.provider_override = Some(provider);
        self
    }

    pub fn with_session_notify_enabled(mut self, enabled: bool) -> Self {
        self.session_notify_enabled = enabled;
        self
    }

    pub fn with_working_directory(mut self, dir: std::path::PathBuf) -> Self {
        self.working_directory = dir;
        self
    }

    pub fn with_auto_approve(mut self, auto_approve: bool) -> Self {
        self.auto_approve = auto_approve;
        self
    }

    pub fn with_timeout(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs;
        self
    }

    pub fn working_dir(&self) -> std::path::PathBuf {
        if let Some(ref shared) = self.shared_working_directory {
            shared
                .read()
                .ok()
                .map(|g| (*g).clone())
                .unwrap_or_else(|| self.working_directory.clone())
        } else {
            self.working_directory.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub success: bool,

    pub output: String,

    pub error: Option<String>,

    pub metadata: HashMap<String, String>,

    pub images: Vec<(String, String)>,
}

impl ToolResult {
    pub fn success(output: String) -> Self {
        Self {
            success: true,
            output,
            error: None,
            metadata: HashMap::new(),
            images: Vec::new(),
        }
    }

    pub fn error(error: String) -> Self {
        Self {
            success: false,
            output: String::new(),
            error: Some(error),
            metadata: HashMap::new(),
            images: Vec::new(),
        }
    }

    pub fn with_images(mut self, images: Vec<(String, String)>) -> Self {
        self.images = images;
        self
    }

    pub fn with_metadata(mut self, key: String, value: String) -> Self {
        self.metadata.insert(key, value);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCapability {
    ReadFiles,
    WriteFiles,
    ExecuteShell,
    Network,
    SystemModification,
    PlanManagement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolHints {
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

impl Default for ToolHints {
    fn default() -> Self {
        Self {
            read_only: false,
            destructive: true,
            idempotent: false,
            open_world: true,
        }
    }
}

impl ToolHints {
    pub fn from_capabilities(capabilities: &[ToolCapability]) -> Self {
        let destructive = super::classify::is_destructive(capabilities);
        Self {
            read_only: !destructive,
            destructive,
            idempotent: false,
            open_world: capabilities.contains(&ToolCapability::Network),
        }
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;

    fn description(&self) -> &str;

    fn input_schema(&self) -> Value;

    fn capabilities(&self) -> Vec<ToolCapability>;

    fn halts_turn(&self) -> bool {
        false
    }

    fn hints(&self) -> ToolHints {
        ToolHints::from_capabilities(&self.capabilities())
    }

    fn requires_approval(&self) -> bool {
        super::classify::is_destructive_hints(&self.hints())
    }

    fn requires_approval_for_input(&self, _input: &Value) -> bool {
        self.requires_approval()
    }

    async fn execute(&self, input: Value, context: &ToolExecutionContext) -> Result<ToolResult>;

    fn validate_input(&self, _input: &Value) -> Result<()> {
        Ok(())
    }

    fn write_target(
        &self,
        _input: &Value,
        _working_directory: &std::path::Path,
    ) -> Option<std::path::PathBuf> {
        None
    }
}

pub(crate) fn write_target_from_path_arg(
    input: &Value,
    working_directory: &std::path::Path,
) -> Option<std::path::PathBuf> {
    input
        .get("path")
        .and_then(|v| v.as_str())
        .filter(|p| !p.trim().is_empty())
        .map(|p| super::error::resolve_tool_path(p, working_directory))
}
