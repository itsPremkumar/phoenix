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
    #[must_use]
    pub fn new(config: &WorkerPoolConfig) -> Self {
        Self {
            cpu: Arc::new(Semaphore::new(config.cpu_workers)),
            io: Arc::new(Semaphore::new(config.io_concurrency)),
            openai: Arc::new(Semaphore::new(config.openai_concurrency)),
            anthropic: Arc::new(Semaphore::new(config.anthropic_concurrency)),
            local_model: Arc::new(Semaphore::new(config.local_concurrency)),
        }
    }

    /// Acquires one CPU worker permit.
    ///
    /// # Errors
    ///
    /// Returns [`tokio::sync::AcquireError`] when the CPU pool has been closed.
    pub async fn acquire_cpu_permit(
        &self,
    ) -> Result<SemaphorePermit<'_>, tokio::sync::AcquireError> {
        self.cpu.acquire().await
    }

    /// Acquires one I/O worker permit.
    ///
    /// # Errors
    ///
    /// Returns [`tokio::sync::AcquireError`] when the I/O pool has been closed.
    pub async fn acquire_io_permit(
        &self,
    ) -> Result<SemaphorePermit<'_>, tokio::sync::AcquireError> {
        self.io.acquire().await
    }

    /// Acquires one model permit for `provider`.
    ///
    /// # Errors
    ///
    /// Returns [`tokio::sync::AcquireError`] when the provider's pool has been
    /// closed.
    pub async fn acquire_model_permit(
        &self,
        provider: &str,
    ) -> Result<SemaphorePermit<'_>, tokio::sync::AcquireError> {
        match provider {
            "anthropic" => self.anthropic.acquire().await,
            "local" => self.local_model.acquire().await,
            _ => self.openai.acquire().await,
        }
    }

    /// Runs blocking CPU work on the blocking pool while holding one CPU
    /// permit.
    ///
    /// The permit is released when the blocking work finishes, even if the
    /// caller is cancelled while waiting for it.
    ///
    /// # Errors
    ///
    /// Returns [`WorkerPoolError::Closed`] when the CPU pool has been closed,
    /// and [`WorkerPoolError::Join`] when the blocking task was cancelled or
    /// panicked.
    pub async fn run_cpu<F, T>(&self, task: F) -> Result<T, WorkerPoolError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let permit = Arc::clone(&self.cpu)
            .acquire_owned()
            .await
            .map_err(|_| WorkerPoolError::Closed)?;
        let handle = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            task()
        });
        join_worker(handle).await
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

#[derive(Debug, thiserror::Error)]
pub enum WorkerPoolError {
    #[error("worker pool was closed")]
    Closed,
    #[error("CPU worker task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
}

async fn join_worker<T>(handle: tokio::task::JoinHandle<T>) -> Result<T, WorkerPoolError> {
    handle.await.map_err(WorkerPoolError::Join)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn closed_semaphores_return_errors() {
        let pools = WorkerPoolManager::new(&WorkerPoolConfig::default());
        pools.cpu.close();
        pools.io.close();
        pools.anthropic.close();
        pools.local_model.close();
        pools.openai.close();

        assert!(pools.acquire_cpu_permit().await.is_err());
        assert!(pools.acquire_io_permit().await.is_err());
        assert!(pools.acquire_model_permit("anthropic").await.is_err());
        assert!(pools.acquire_model_permit("local").await.is_err());
        assert!(pools.acquire_model_permit("openai").await.is_err());
        assert!(matches!(
            pools.run_cpu(|| 1).await,
            Err(WorkerPoolError::Closed)
        ));
    }

    #[tokio::test]
    async fn cpu_work_returns_its_result() {
        let pools = WorkerPoolManager::new(&WorkerPoolConfig::default());
        assert!(matches!(pools.run_cpu(|| 42).await, Ok(42)));
    }

    #[tokio::test]
    async fn cancelled_worker_task_returns_a_join_error() {
        let handle = tokio::spawn(async { std::future::pending::<()>().await });
        handle.abort();
        assert!(matches!(
            join_worker(handle).await,
            Err(WorkerPoolError::Join(error)) if error.is_cancelled()
        ));
    }

    #[tokio::test]
    async fn cancelled_caller_keeps_cpu_permit_until_blocking_work_finishes() {
        let config = WorkerPoolConfig {
            cpu_workers: 1,
            ..WorkerPoolConfig::default()
        };
        let pools = Arc::new(WorkerPoolManager::new(&config));
        let (started_sender, started_receiver) = tokio::sync::oneshot::channel();
        let (finish_sender, finish_receiver) = tokio::sync::oneshot::channel();
        let worker_pools = Arc::clone(&pools);
        let caller = tokio::spawn(async move {
            worker_pools
                .run_cpu(move || {
                    if started_sender.send(()).is_err() {
                        return false;
                    }
                    finish_receiver.blocking_recv().is_ok()
                })
                .await
        });

        let started =
            tokio::time::timeout(std::time::Duration::from_secs(2), started_receiver).await;
        caller.abort();
        let caller_cancelled = matches!(caller.await, Err(error) if error.is_cancelled());
        let available_before_worker_finish = pools.stats().cpu;
        let finish_sent = finish_sender.send(()).is_ok();

        let permit_returned = tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while pools.stats().cpu == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;

        assert!(
            matches!(started, Ok(Ok(()))),
            "blocking worker did not start"
        );
        assert!(caller_cancelled, "the async caller was not cancelled");
        assert_eq!(available_before_worker_finish, 0);
        assert!(finish_sent, "blocking worker had already stopped");
        assert!(permit_returned.is_ok());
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
