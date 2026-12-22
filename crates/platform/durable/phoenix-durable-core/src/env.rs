use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::HarnessError;
use crate::Ctx;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvSpec {
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

#[async_trait]
pub trait ExecutionEnv: Send + Sync {
    fn id(&self) -> &str;

    async fn exec(
        &self,
        argv: Vec<String>,
        cwd: Option<String>,
        ctx: &Ctx,
    ) -> Result<ExecOutcome, HarnessError>;

    async fn read_file(&self, path: &str, ctx: &Ctx) -> Result<Vec<u8>, HarnessError>;

    async fn write_file(&self, path: &str, bytes: &[u8], ctx: &Ctx) -> Result<(), HarnessError>;

    async fn list_files(&self, root: &str, ctx: &Ctx) -> Result<FileListing, HarnessError>;

    async fn cleanup(&self, ctx: &Ctx) {
        let _ = ctx;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ExecOutcome {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    /// True when the execution deadline killed the child; the captured output
    /// is then whatever it produced before it was killed.
    pub timed_out: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileListing {
    pub entries: Vec<FileEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub path: String,
    pub is_dir: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

#[async_trait]
pub trait EnvFactory: Send + Sync {
    async fn build(&self, spec: EnvSpec, ctx: &Ctx) -> Result<Arc<dyn ExecutionEnv>, HarnessError>;
}

pub struct SharedEnvFactory {
    env: Arc<dyn ExecutionEnv>,
}

impl std::fmt::Debug for SharedEnvFactory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedEnvFactory").finish_non_exhaustive()
    }
}

impl SharedEnvFactory {
    pub fn new(env: Arc<dyn ExecutionEnv>) -> Self {
        Self { env }
    }
}

#[async_trait]
impl EnvFactory for SharedEnvFactory {
    async fn build(
        &self,
        _spec: EnvSpec,
        _ctx: &Ctx,
    ) -> Result<Arc<dyn ExecutionEnv>, HarnessError> {
        Ok(self.env.clone())
    }
}
