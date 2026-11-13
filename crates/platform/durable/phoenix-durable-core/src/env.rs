//! Execution environment contracts. The trait lives in core so tools and the
//! harness can depend on it; concrete environments (process, container) live
//! in `phoenix-durable-env` and beyond. Changing a working directory is *not*
//! a security boundary — jail/egress policy layers are.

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
    /// Equal ids share file-state bookkeeping; `edit`/`write` serialize per
    /// (env id, path).
    fn id(&self) -> &str;

    /// Execute a program. No shell: `argv` is passed directly. Output is
    /// captured per stream and bounded by the environment's limits.
    async fn exec(
        &self,
        argv: Vec<String>,
        cwd: Option<String>,
        ctx: &Ctx,
    ) -> Result<ExecOutcome, HarnessError>;

    async fn read_file(&self, path: &str, ctx: &Ctx) -> Result<Vec<u8>, HarnessError>;

    async fn write_file(&self, path: &str, bytes: &[u8], ctx: &Ctx) -> Result<(), HarnessError>;

    /// Gitignore-aware, bounded directory listing.
    async fn list_files(&self, root: &str, ctx: &Ctx) -> Result<FileListing, HarnessError>;

    /// Called once on harness shutdown.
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

/// Builds the environment per call/section from the conversation id and cwd —
/// e.g. one container per conversation. A factory error becomes the call's
/// error result.
#[async_trait]
pub trait EnvFactory: Send + Sync {
    async fn build(&self, spec: EnvSpec, ctx: &Ctx) -> Result<Arc<dyn ExecutionEnv>, HarnessError>;
}

/// A factory that hands back one shared process environment (the default when
/// the host does not need isolation).
pub struct SharedEnvFactory {
    env: Arc<dyn ExecutionEnv>,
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
