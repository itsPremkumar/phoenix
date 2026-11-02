//! Execution environments for Phoenix Durable.
#![allow(unused_imports, unused_variables, dead_code)]
//!
//! Tools never touch the host directly — they go through the conversation's
//! execution environment. `ProcessEnv` is the local implementation (the
//! `NodeExecutionEnv` analog): direct child processes (argv only, no shell),
//! bounded output capture, gitignore-aware directory listing, and a path jail
//! so `cwd` changes are never a security boundary.

pub mod process;

pub use process::ProcessEnv;

use std::sync::Arc;

use phoenix_durable_core::{EnvFactory, EnvSpec, ExecutionEnv};

/// Factory that builds one [`ProcessEnv`] per conversation rooted at
/// `root_root/<conversation_id>` when the directory exists, falling back to
/// the shared root. Compose with `phoenix-sandbox`/`phoenix-execpolicy` for
/// real isolation policy.
pub struct ProcessEnvFactory {
    root: std::path::PathBuf,
    max_output_bytes: usize,
    exec_timeout_ms: u64,
}

impl ProcessEnvFactory {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            root: root.into(),
            max_output_bytes: 256 * 1024,
            exec_timeout_ms: 120_000,
        }
    }

    pub fn with_limits(mut self, max_output_bytes: usize, exec_timeout_ms: u64) -> Self {
        self.max_output_bytes = max_output_bytes;
        self.exec_timeout_ms = exec_timeout_ms;
        self
    }
}

#[async_trait::async_trait]
impl EnvFactory for ProcessEnvFactory {
    async fn build(
        &self,
        spec: EnvSpec,
        _ctx: &phoenix_durable_core::Ctx,
    ) -> Result<Arc<dyn ExecutionEnv>, phoenix_durable_core::HarnessError> {
        Ok(Arc::new(ProcessEnv::new(
            self.root.clone(),
            spec.cwd,
            self.max_output_bytes,
            self.exec_timeout_ms,
        )))
    }
}
