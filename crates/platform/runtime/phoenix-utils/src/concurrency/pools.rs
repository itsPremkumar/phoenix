use std::sync::Arc;
use tokio::sync::{Semaphore, SemaphorePermit};

#[derive(Debug, Clone)]
pub struct WorkerPoolConfig {
    pub max_cpu_workers: usize,
    pub max_io_concurrency: usize,
    pub max_model_concurrency_openai: usize,
    pub max_model_concurrency_anthropic: usize,
    pub max_model_concurrency_local: usize,
}

impl Default for WorkerPoolConfig {
    fn default() -> Self {
        let num_cpus = num_cpus();
        Self {
            max_cpu_workers: num_cpus.saturating_sub(1).max(1),
            max_io_concurrency: 128,
            max_model_concurrency_openai: 10,
            max_model_concurrency_anthropic: 8,
            max_model_concurrency_local: 2,
        }
    }
}

fn num_cpus() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
}

#[derive(Clone)]
pub struct WorkerPoolManager {
    config: WorkerPoolConfig,
    cpu_semaphore: Arc<Semaphore>,
    io_semaphore: Arc<Semaphore>,
    openai_semaphore: Arc<Semaphore>,
    anthropic_semaphore: Arc<Semaphore>,
    local_model_semaphore: Arc<Semaphore>,
}

impl WorkerPoolManager {
    pub fn new(config: WorkerPoolConfig) -> Self {
        Self {
            cpu_semaphore: Arc::new(Semaphore::new(config.max_cpu_workers)),
            io_semaphore: Arc::new(Semaphore::new(config.max_io_concurrency)),
            openai_semaphore: Arc::new(Semaphore::new(config.max_model_concurrency_openai)),
            anthropic_semaphore: Arc::new(Semaphore::new(config.max_model_concurrency_anthropic)),
            local_model_semaphore: Arc::new(Semaphore::new(config.max_model_concurrency_local)),
            config,
        }
    }

    pub async fn acquire_cpu_permit(&self) -> SemaphorePermit<'_> {
        self.cpu_semaphore.acquire().await.expect("Semaphore valid")
    }

    pub async fn acquire_io_permit(&self) -> SemaphorePermit<'_> {
        self.io_semaphore.acquire().await.expect("Semaphore valid")
    }

    pub async fn acquire_model_permit(&self, provider: &str) -> SemaphorePermit<'_> {
        match provider {
            "anthropic" => self.anthropic_semaphore.acquire().await.expect("Valid"),
            "local" => self.local_model_semaphore.acquire().await.expect("Valid"),
            _ => self.openai_semaphore.acquire().await.expect("Valid"),
        }
    }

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

    pub fn stats(&self) -> WorkerPoolStats {
        WorkerPoolStats {
            available_cpu: self.cpu_semaphore.available_permits(),
            available_io: self.io_semaphore.available_permits(),
            available_openai: self.openai_semaphore.available_permits(),
            available_anthropic: self.anthropic_semaphore.available_permits(),
            available_local_model: self.local_model_semaphore.available_permits(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkerPoolStats {
    pub available_cpu: usize,
    pub available_io: usize,
    pub available_openai: usize,
    pub available_anthropic: usize,
    pub available_local_model: usize,
}
