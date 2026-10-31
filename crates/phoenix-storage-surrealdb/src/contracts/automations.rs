//! Automation definitions, execution receipts, and repository contract.

use async_trait::async_trait;
use phoenix_core::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRow {
    pub id: String,
    pub name: String,
    pub schedule_json: String,
    pub payload_json: String,
    pub session_target: String,
    pub thread_id: Option<String>,
    pub enabled: bool,
    pub keep_after_run: bool,
    pub tools: String,
    pub model: Option<String>,
    pub delivery: String,
    pub delivery_url: Option<String>,
    pub owner_id: Option<String>,
    pub state_json: String,
    pub pacing_json: Option<String>,
    pub spec_json: Option<String>,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    pub last_status: Option<String>,
    pub consecutive_errors: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRunRow {
    pub id: String,
    pub job_id: String,
    pub status: String,
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub output: Option<String>,
    pub error: Option<String>,
    pub silent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationReceiptRow {
    pub id: String,
    pub job_id: String,
    pub occurrence_at: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

#[async_trait]
pub trait AutomationRepository: Send + Sync {
    async fn insert_automation(&self, job: &AutomationRow) -> Result<()>;
    async fn get_automation(&self, id: &str) -> Result<Option<AutomationRow>>;
    async fn list_automations(
        &self,
        owner: Option<&str>,
        include_disabled: bool,
        limit: usize,
    ) -> Result<Vec<AutomationRow>>;
    async fn update_automation(&self, job: &AutomationRow) -> Result<bool>;
    async fn delete_automation(&self, id: &str) -> Result<bool>;
    async fn claim_due_automations(&self, now: &str, limit: usize) -> Result<Vec<AutomationRow>>;
    async fn insert_automation_run(&self, run: &AutomationRunRow) -> Result<()>;
    async fn update_automation_run(&self, run: &AutomationRunRow) -> Result<bool>;
    async fn list_automation_runs(
        &self,
        job_id: &str,
        limit: usize,
    ) -> Result<Vec<AutomationRunRow>>;
    async fn list_automation_runs_recent(&self, limit: usize) -> Result<Vec<AutomationRunRow>>;
    async fn take_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<AutomationReceiptRow>;
    async fn complete_automation_receipt(&self, id: &str) -> Result<bool>;
    async fn get_automation_receipt(
        &self,
        job_id: &str,
        occurrence_at: &str,
    ) -> Result<Option<AutomationReceiptRow>>;
}
