#![forbid(unsafe_code)]
pub mod process;

pub use process::ProcessEnv;

use std::sync::Arc;

use phoenix_durable_core::{EnvFactory, EnvSpec, ExecutionEnv};

#[derive(Debug)]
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
            exec_timeout_ms: process::DEFAULT_EXEC_TIMEOUT_MS,
        }
    }

    #[must_use]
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
