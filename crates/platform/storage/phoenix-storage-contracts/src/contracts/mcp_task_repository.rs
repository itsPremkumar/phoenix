#[derive(Clone, Debug)]
pub struct McpTaskRow {
    pub id: String,
    pub owner_id: String,
    pub thread_id: String,
    pub run_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub server_id: String,
    pub driver_name: String,
    pub remote_task_id: String,
    pub task_name: String,
    pub status: String,
    pub poll_tool: String,
    pub cancel_tool: Option<String>,
    pub result_json: Option<String>,
    pub result_preview: Option<String>,
    pub result_truncated: bool,
    pub result_artifact_json: Option<String>,
    pub input_required_json: Option<String>,
    pub driver_data_json: String,
    pub error: Option<String>,
    pub cancel_requested: bool,
    pub last_polled_at: Option<String>,
    pub last_poll_error: Option<String>,
    pub poll_attempt_count: u32,
    pub consecutive_poll_error_count: u32,
    pub next_poll_at: Option<String>,
    pub cancel_attempt_count: u32,
    pub last_cancel_error: Option<String>,
    pub next_cancel_at: Option<String>,
    pub notification_status: String,
    pub notification_error: Option<String>,
    pub notification_attempt_count: u32,
    pub notification_run_id: Option<String>,
    pub notification_next_at: Option<String>,
    pub notification_lease_owner: Option<String>,
    pub notification_lease_expires_at: Option<String>,
    pub notification_dispatch_attempt: u32,
    pub notification_capacity_wait_count: u32,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub completed_at: Option<String>,
    pub created_at: String,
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

/// Poll outcome snapshot applied to a claimed MCP task.
#[derive(Debug, Clone)]
pub struct SnapshotApplyRequest<'a> {
    pub task_id: &'a str,
    pub lease_owner: &'a str,
    pub status: &'a str,
    pub result_json: Option<&'a str>,
    pub result_preview: Option<&'a str>,
    pub result_truncated: bool,
    pub result_artifact_json: Option<&'a str>,
    pub input_required_json: Option<&'a str>,
    pub error: Option<&'a str>,
    pub next_poll_at: Option<&'a str>,
    pub polled_at: &'a str,
}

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
    async fn apply_snapshot(&self, request: SnapshotApplyRequest<'_>)
        -> phoenix_core::Result<bool>;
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
