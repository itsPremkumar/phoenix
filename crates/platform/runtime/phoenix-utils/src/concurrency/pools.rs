use std::sync::Arc;
use tokio::sync::{Semaphore, SemaphorePermit};

#[derive(Debug, Clone)]
pub struct WorkerPoolConfig {
    pub cpu_workers: usize,
    pub io_concurrency: usize,
    pub openai_concurrency: usize,
    pub anthropic_concurrency: usize,
    pub local_concurrency: usize,
}

impl Default for WorkerPoolConfig {
    fn default() -> Self {
        let num_cpus = num_cpus();
        Self {
            cpu_workers: num_cpus.saturating_sub(1).max(1),
            io_concurrency: 128,
            openai_concurrency: 10,
            anthropic_concurrency: 8,
            local_concurrency: 2,
        }
    }
}

fn num_cpus() -> usize {
    std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get)
}

#[derive(Clone, Debug)]
pub struct WorkerPoolManager {
    cpu: Arc<Semaphore>,
    io: Arc<Semaphore>,
    openai: Arc<Semaphore>,
    anthropic: Arc<Semaphore>,
    local_model: Arc<Semaphore>,
}

impl WorkerPoolManager {
    #[expect(clippy::needless_pass_by_value, reason = "public API; by-reference constructor ripples across the workspace and is tracked as a follow-up")]
    #[must_use]
    pub fn new(config: WorkerPoolConfig) -> Self {
        Self {
            cpu: Arc::new(Semaphore::new(config.cpu_workers)),
            io: Arc::new(Semaphore::new(config.io_concurrency)),
            openai: Arc::new(Semaphore::new(config.openai_concurrency)),
            anthropic: Arc::new(Semaphore::new(config.anthropic_concurrency)),
            local_model: Arc::new(Semaphore::new(config.local_concurrency)),
        }
    }

    /// # Panics
    ///
    /// Panics if the CPU semaphore has been closed.
    #[expect(clippy::expect_used, reason = "the semaphore is owned here and never closed; a Result return would ripple across the workspace and is tracked as a follow-up")]
    pub async fn acquire_cpu_permit(&self) -> SemaphorePermit<'_> {
        self.cpu.acquire().await.expect("Semaphore valid")
    }

    /// # Panics
    ///
    /// Panics if the I/O semaphore has been closed.
    #[expect(clippy::expect_used, reason = "the semaphore is owned here and never closed; a Result return would ripple across the workspace and is tracked as a follow-up")]
    pub async fn acquire_io_permit(&self) -> SemaphorePermit<'_> {
        self.io.acquire().await.expect("Semaphore valid")
    }

    /// # Panics
    ///
    /// Panics if the model semaphore has been closed.
    #[expect(clippy::expect_used, reason = "the semaphore is owned here and never closed; a Result return would ripple across the workspace and is tracked as a follow-up")]
    pub async fn acquire_model_permit(&self, provider: &str) -> SemaphorePermit<'_> {
        match provider {
            "anthropic" => self.anthropic.acquire().await.expect("Valid"),
            "local" => self.local_model.acquire().await.expect("Valid"),
            _ => self.openai.acquire().await.expect("Valid"),
        }
    }

    /// # Panics
    ///
    /// Panics if the blocking task is cancelled because the runtime is shutting
    /// down or the CPU semaphore has been closed.
    #[expect(clippy::expect_used, reason = "spawn_blocking only fails when the runtime is shutting down; a Result return would ripple across the workspace and is tracked as a follow-up")]
    pub async fn run_cpu<F, T>(&self, task: F) -> T
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let _permit = self.acquire_cpu_permit().await;
        tokio::task::spawn_blocking(task)
            .await
            .expect("spawn_blocking succeeded")
    }

    #[must_use]
    pub fn stats(&self) -> WorkerPoolStats {
        WorkerPoolStats {
            cpu: self.cpu.available_permits(),
            io: self.io.available_permits(),
            openai: self.openai.available_permits(),
            anthropic: self.anthropic.available_permits(),
            local_model: self.local_model.available_permits(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkerPoolStats {
    #[serde(rename = "available_cpu")]
    pub cpu: usize,
    #[serde(rename = "available_io")]
    pub io: usize,
    #[serde(rename = "available_openai")]
    pub openai: usize,
    #[serde(rename = "available_anthropic")]
    pub anthropic: usize,
    #[serde(rename = "available_local_model")]
    pub local_model: usize,
}
