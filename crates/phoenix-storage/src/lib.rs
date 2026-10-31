//! Backend-neutral storage contracts for Phoenix.
//!
//! Concrete primary repositories belong to `phoenix-storage-surrealdb`.
//! Contracts must not open a database or import its engine into configuration,
//! protocol, and plugin consumers.
//!
//! The compatibility surface in this checkout is still incomplete: `Store` below
//! is a key/value trait, not the concrete legacy Store expected by some callers.
//! Do not mistake these declarations for complete application storage parity.

/// Core storage trait for key-value operations
///
/// This is a simplified store trait used by various Phoenix components
/// for configuration, feature flags, and lightweight data persistence.
/// For SurrealDB-backed operations, see the repository types in
/// `phoenix_storage_surrealdb`.
pub trait Store {
    fn get(&self, key: &str) -> std::result::Result<Option<Vec<u8>>, anyhow::Error>;
    fn set(&self, key: &str, value: &[u8]) -> std::result::Result<(), anyhow::Error>;
    fn delete(&self, key: &str) -> std::result::Result<(), anyhow::Error>;
}

/// Conversation repository trait
pub trait ConversationRepository {
    fn save(&self, conversation: &str) -> anyhow::Result<()>;
    fn load(&self, id: &str) -> anyhow::Result<Option<String>>;
}

/// Task repository trait
pub trait TaskRepository {
    fn save_task(&self, task: &str) -> anyhow::Result<()>;
    fn load_task(&self, id: &str) -> anyhow::Result<Option<String>>;
}

/// Graph repository trait
pub trait GraphRepository {
    fn save_graph(&self, data: &str) -> anyhow::Result<()>;
    fn load_graph(&self, id: &str) -> anyhow::Result<Option<String>>;
}

/// Identity repository trait
pub trait IdentityRepository {
    fn save_identity(&self, id: &str, data: &[u8]) -> anyhow::Result<()>;
    fn load_identity(&self, id: &str) -> anyhow::Result<Option<Vec<u8>>>;
}

/// Memory repository trait
pub trait MemoryRepository {
    fn store_memory(&self, key: &str, value: &[u8]) -> anyhow::Result<()>;
    fn retrieve_memory(&self, key: &str) -> anyhow::Result<Option<Vec<u8>>>;
}

/// Capability ledger repository trait
pub trait CapabilityLedger {
    fn record_capability(&self, id: &str, data: &[u8]) -> anyhow::Result<()>;
    fn get_capability(&self, id: &str) -> anyhow::Result<Option<Vec<u8>>>;
}

/// Companies repository trait
pub trait CompaniesRepository {
    fn create_company(&self, name: &str) -> anyhow::Result<()>;
    fn get_company(&self, id: &str) -> anyhow::Result<Option<String>>;
}

/// Mod action constants
pub mod mods {
    /// Mod action: deny
    pub const ACTION_DENY: &str = "deny";
    /// Mod action: hold
    pub const ACTION_HOLD: &str = "hold";
    /// Mod action: note
    pub const ACTION_NOTE: &str = "note";
}

/// MCP task row type (for phoenix-mcp and similar)
/// Maps to a SurrealDB task record row type
///
/// This struct mirrors the fields needed by phoenix-mcp for MCP task records.
/// For SurrealDB-backed operations, use the `SurrealMcpTaskRepository` from
/// `phoenix_storage_surrealdb`.
#[derive(Clone, Debug)]
pub struct McpTaskRow {
    /// The task's unique identifier
    pub id: String,
    /// The owner of the task
    pub owner_id: String,
    /// The thread ID the task belongs to
    pub thread_id: String,
    /// The run ID associated with the task
    pub run_id: Option<String>,
    /// The tool call identifier
    pub tool_call_id: Option<String>,
    /// The server/agent name
    pub server_id: String,
    /// The driver name
    pub driver_name: String,
    /// The remote task ID from the driver
    pub remote_task_id: String,
    /// The task name
    pub task_name: String,
    /// The current status
    pub status: String,
    /// The poll tool name
    pub poll_tool: String,
    /// The cancel tool name
    pub cancel_tool: Option<String>,
    /// The result JSON (optional)
    pub result_json: Option<String>,
    /// The result preview (optional)
    pub result_preview: Option<String>,
    /// Whether the result was truncated
    pub result_truncated: bool,
    /// The result artifact JSON (optional)
    pub result_artifact_json: Option<String>,
    /// The input required JSON (optional)
    pub input_required_json: Option<String>,
    /// The driver data JSON
    pub driver_data_json: String,
    /// The error string (optional)
    pub error: Option<String>,
    /// Whether cancel was requested
    pub cancel_requested: bool,
    /// Last polled at (optional)
    pub last_polled_at: Option<String>,
    /// Last poll error (optional)
    pub last_poll_error: Option<String>,
    /// Poll attempt count
    pub poll_attempt_count: u32,
    /// Consecutive poll error count
    pub consecutive_poll_error_count: u32,
    /// Next poll at time (optional)
    pub next_poll_at: Option<String>,
    /// Cancel attempt count
    pub cancel_attempt_count: u32,
    /// Last cancel error (optional)
    pub last_cancel_error: Option<String>,
    /// Next cancel at time (optional)
    pub next_cancel_at: Option<String>,
    /// Notification status
    pub notification_status: String,
    /// Notification error (optional)
    pub notification_error: Option<String>,
    /// Notification attempt count
    pub notification_attempt_count: u32,
    /// Notification run ID (optional)
    pub notification_run_id: Option<String>,
    /// Notification next at time (optional)
    pub notification_next_at: Option<String>,
    /// Notification lease owner (optional)
    pub notification_lease_owner: Option<String>,
    /// Notification lease expires at (optional)
    pub notification_lease_expires_at: Option<String>,
    /// Notification dispatch attempt
    pub notification_dispatch_attempt: u32,
    /// Notification capacity wait count
    pub notification_capacity_wait_count: u32,
    /// Lease owner (optional)
    pub lease_owner: Option<String>,
    /// Lease expires at (optional)
    pub lease_expires_at: Option<String>,
    /// Completed at time (optional)
    pub completed_at: Option<String>,
    /// Created at time
    pub created_at: String,
    /// Updated at time
    pub updated_at: String,
}

impl McpTaskRow {
    pub fn validate(&self) -> phoenix_core::Result<()> {
        if self.driver_data_json.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task driver_data_json must not be empty".into(),
            ));
        }

        if self.id.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task id must not be empty".into(),
            ));
        }
        if self.owner_id.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task owner_id must not be empty".into(),
            ));
        }
        if self.thread_id.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task thread_id must not be empty".into(),
            ));
        }
        if self.server_id.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task server_id must not be empty".into(),
            ));
        }
        if self.task_name.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task task_name must not be empty".into(),
            ));
        }
        if self.status.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task status must not be empty".into(),
            ));
        }
        if self.poll_tool.is_empty() {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task poll_tool must not be empty".into(),
            ));
        }
        if self.cancel_tool.as_deref().is_some_and(str::is_empty) {
            return Err(phoenix_core::PhoenixError::Invalid(
                "MCP task cancel_tool must not be empty when provided".into(),
            ));
        }
        Ok(())
    }
}

/// Async, owner-scoped contract implemented by the primary SurrealDB adapter.
/// Scoping must produce a real restricted repository view, never a no-op fallback.
#[async_trait::async_trait]
pub trait McpTaskRepository: Send + Sync + 'static {
    fn scoped_to(&self, owner_id: &str) -> std::sync::Arc<dyn McpTaskRepository>;
    async fn list_worker_owners(&self) -> phoenix_core::Result<Vec<String>>;
    async fn insert(&self, task: &McpTaskRow) -> phoenix_core::Result<()>;
    async fn get(&self, thread_id: &str, task_id: &str)
        -> phoenix_core::Result<Option<McpTaskRow>>;
    async fn list(&self, thread_id: &str, limit: usize) -> phoenix_core::Result<Vec<McpTaskRow>>;
    async fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> phoenix_core::Result<bool>;
    async fn request_cancel(&self, thread_id: &str, task_id: &str) -> phoenix_core::Result<bool>;
    async fn list_pollable(&self, limit: usize) -> phoenix_core::Result<Vec<McpTaskRow>>;
    async fn claim_notification_work(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<McpTaskRow>>;
    async fn mark_notification_dispatched(
        &self,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        next_notification_at: &str,
        dispatched_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn finish_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        delivered: bool,
        next_notification_at: Option<&str>,
        error: Option<&str>,
        observed_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn defer_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        observed_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn release_notification_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: Option<&str>,
        count_failure: bool,
    ) -> phoenix_core::Result<bool>;
    async fn defer_notification_capacity(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: &str,
        deferred_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn dead_letter_notification(
        &self,
        task_id: &str,
        lease_owner: &str,
        error: &str,
        count_failure: bool,
        dead_lettered_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<McpTaskRow>>;
    async fn apply_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        result_preview: Option<&str>,
        result_truncated: bool,
        result_artifact_json: Option<&str>,
        input_required_json: Option<&str>,
        error: Option<&str>,
        next_poll_at: Option<&str>,
        polled_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool>;
    async fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<McpTaskRow>>;
    async fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> phoenix_core::Result<bool>;
    async fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> phoenix_core::Result<bool>;
}
