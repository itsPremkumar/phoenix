//! Assistant compatibility mappings over Phoenix conversations and runs.

use crate::assistants::{AssistantCompatRow, CompatRunRow, CompatThreadRow};
use async_trait::async_trait;
use phoenix_core::Result;
use std::sync::Arc;

#[async_trait]
pub trait AssistantRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn AssistantRepository>;
    async fn create_assistant(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        instructions: Option<&str>,
    ) -> Result<AssistantCompatRow>;
    async fn list_assistants(&self, limit: usize) -> Result<Vec<AssistantCompatRow>>;
    async fn get_assistant(&self, compat_id: &str) -> Result<Option<AssistantCompatRow>>;
    async fn delete_assistant(&self, compat_id: &str) -> Result<bool>;
    async fn open_compat_thread(&self, assistant_id: Option<&str>) -> Result<CompatThreadRow>;
    async fn get_compat_thread(&self, compat_id: &str) -> Result<Option<CompatThreadRow>>;
    async fn list_compat_threads(&self, limit: usize) -> Result<Vec<CompatThreadRow>>;
    async fn add_compat_message(
        &self,
        thread_id: &str,
        role: &str,
        text: &str,
    ) -> Result<(String, String)>;
    async fn list_compat_messages(
        &self,
        thread_id: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>>;
    async fn open_compat_run(
        &self,
        thread_id: &str,
        assistant_id: Option<&str>,
        input: &str,
    ) -> Result<CompatRunRow>;
    async fn list_compat_runs(&self, thread_id: &str, limit: usize) -> Result<Vec<CompatRunRow>>;
    async fn compat_run_state(&self, compat_id: &str) -> Result<Option<(CompatRunRow, String)>>;
}
