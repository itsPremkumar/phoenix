/// Phoenix Storage - Compatibility shim for SurrealDB
///
/// This crate provides storage types and traits that allow the project
/// to compile using SurrealDB as the durable store.
///
/// All types and traits now resolve to their SurrealDB implementations
/// via the `phoenix_storage_surrealdb` crate.
///
/// To use the original SQLite backend, this crate was the storage layer.
/// It has been restored as a compatibility shim with type mappings to SurrealDB.
///
/// # Type Mappings
///
/// This crate defines type aliases and traits that map to SurrealDB types.
/// For the actual SurrealDB implementations, use `phoenix_storage_surrealdb`.
///
/// # Examples
///
/// ```ignore
/// use phoenix_storage::Store;
/// use phoenix_storage::McpTaskRow;
///
/// // McpTaskRow maps to surrealdb::types::Value
/// let row: McpTaskRow = surrealdb::types::Value::Null;
/// ```
///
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
    pub run_id: String,
    /// The tool call identifier
    pub tool_call_id: String,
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
    pub cancel_tool: String,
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
    pub poll_attempt_count: i32,
    /// Consecutive poll error count
    pub consecutive_poll_error_count: i32,
    /// Next poll at time (optional)
    pub next_poll_at: Option<String>,
    /// Cancel attempt count
    pub cancel_attempt_count: i32,
    /// Last cancel error (optional)
    pub last_cancel_error: Option<String>,
    /// Next cancel at time (optional)
    pub next_cancel_at: Option<String>,
    /// Notification status
    pub notification_status: String,
    /// Notification error (optional)
    pub notification_error: Option<String>,
    /// Notification attempt count
    pub notification_attempt_count: i32,
    /// Notification run ID (optional)
    pub notification_run_id: Option<String>,
    /// Notification next at time (optional)
    pub notification_next_at: Option<String>,
    /// Notification lease owner (optional)
    pub notification_lease_owner: Option<String>,
    /// Notification lease expires at (optional)
    pub notification_lease_expires_at: Option<String>,
    /// Notification dispatch attempt
    pub notification_dispatch_attempt: i32,
    /// Notification capacity wait count
    pub notification_capacity_wait_count: i32,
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
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.driver_data_json.is_empty() {
            anyhow::bail!("MCP task driver_data_json must not be empty");
        }

        if self.id.is_empty() {
            anyhow::bail!("MCP task id must not be empty");
        }
        if self.owner_id.is_empty() {
            anyhow::bail!("MCP task owner_id must not be empty");
        }
        if self.thread_id.is_empty() {
            anyhow::bail!("MCP task thread_id must not be empty");
        }
        if self.server_id.is_empty() {
            anyhow::bail!("MCP task server_id must not be empty");
        }
        if self.task_name.is_empty() {
            anyhow::bail!("MCP task task_name must not be empty");
        }
        if self.status.is_empty() {
            anyhow::bail!("MCP task status must not be empty");
        }
        if self.poll_tool.is_empty() {
            anyhow::bail!("MCP task poll_tool must not be empty");
        }
        if self.cancel_tool.is_empty() {
            anyhow::bail!("MCP task cancel_tool must not be empty");
        }
        Ok(())
    }
}

pub trait McpTaskRepository: Send + Sync + 'static {
    fn list_worker_owners(&self) -> anyhow::Result<Vec<String>>;
    fn insert(&self, task: &McpTaskRow) -> anyhow::Result<()>;
    fn get(&self, thread_id: &str, task_id: &str) -> anyhow::Result<Option<McpTaskRow>>;
    fn list(&self, thread_id: &str, limit: usize) -> anyhow::Result<Vec<McpTaskRow>>;
    fn update_status(
        &self,
        thread_id: &str,
        task_id: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
    ) -> anyhow::Result<bool>;
    fn request_cancel(
        &self,
        thread_id: &str,
        task_id: &str,
    ) -> anyhow::Result<bool>;
    fn list_pollable(&self, limit: usize) -> anyhow::Result<Vec<McpTaskRow>>;
    fn claim_notification_work(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<McpTaskRow>>;
    fn mark_notification_dispatched(
        &self,
        task_id: &str,
        lease_owner: &str,
        run_id: &str,
        next_notification_at: &str,
        dispatched_at: &str,
    ) -> anyhow::Result<bool>;
    fn finish_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        delivered: bool,
        next_notification_at: Option<&str>,
        error: Option<&str>,
        observed_at: &str,
    ) -> anyhow::Result<bool>;
    fn defer_notification_run(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        observed_at: &str,
    ) -> anyhow::Result<bool>;
    fn release_notification_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: Option<&str>,
        count_failure: bool,
    ) -> anyhow::Result<bool>;
    fn defer_notification_capacity(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_notification_at: &str,
        error: &str,
        deferred_at: &str,
    ) -> anyhow::Result<bool>;
    fn dead_letter_notification(
        &self,
        task_id: &str,
        lease_owner: &str,
        error: &str,
        count_failure: bool,
        dead_lettered_at: &str,
    ) -> anyhow::Result<bool>;
    fn claim_due_tasks(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<McpTaskRow>>;
    fn apply_snapshot(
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
    ) -> anyhow::Result<bool>;
    fn release_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_poll_at: &str,
        error: &str,
    ) -> anyhow::Result<bool>;
    fn claim_cancel_requests(
        &self,
        now: &str,
        lease_owner: &str,
        lease_expires_at: &str,
        limit: usize,
    ) -> anyhow::Result<Vec<McpTaskRow>>;
    fn apply_cancel_snapshot(
        &self,
        task_id: &str,
        lease_owner: &str,
        status: &str,
        result_json: Option<&str>,
        error: Option<&str>,
        completed_at: &str,
    ) -> anyhow::Result<bool>;
    fn release_cancel_claim(
        &self,
        task_id: &str,
        lease_owner: &str,
        next_cancel_at: &str,
        error: &str,
    ) -> anyhow::Result<bool>;
}