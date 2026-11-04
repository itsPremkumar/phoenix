//! Cooperative resource ownership for one linked plugin instance.

use std::{future::Future, sync::Mutex, time::Duration};

use futures_util::FutureExt;
use tokio::{task::JoinHandle, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::{Cleanup, PluginError, PluginTask};

/// Host ceilings, independent of plugin-requested permissions.
#[derive(Debug, Clone)]
pub struct PluginHostLimits {
    pub max_owned_tasks: usize,
    pub max_cleanup_hooks: usize,
    pub shutdown_timeout: Duration,
}

impl Default for PluginHostLimits {
    fn default() -> Self {
        Self {
            max_owned_tasks: 256,
            max_cleanup_hooks: 256,
            shutdown_timeout: Duration::from_secs(5),
        }
    }
}

impl PluginHostLimits {
    pub(crate) fn validate(&self) -> Result<(), PluginError> {
        if !(1..=4096).contains(&self.max_owned_tasks)
            || !(1..=4096).contains(&self.max_cleanup_hooks)
            || self.shutdown_timeout.is_zero()
            || self.shutdown_timeout > Duration::from_secs(600)
        {
            return Err(PluginError::InvalidManifest(
                "invalid plugin host resource limits".into(),
            ));
        }
        Ok(())
    }
}

struct Resources {
    accepting: bool,
    closed: bool,
    cleanups: Vec<Cleanup>,
    tasks: Vec<JoinHandle<Result<(), String>>>,
    task_failure: Option<String>,
}

pub(crate) struct PluginScope {
    owner: String,
    limits: PluginHostLimits,
    cancellation: CancellationToken,
    resources: Mutex<Resources>,
}

impl PluginScope {
    pub(crate) fn new(owner: String, limits: PluginHostLimits) -> Self {
        Self {
            owner,
            limits,
            cancellation: CancellationToken::new(),
            resources: Mutex::new(Resources {
                accepting: true,
                closed: false,
                cleanups: Vec::new(),
                tasks: Vec::new(),
                task_failure: None,
            }),
        }
    }

    fn inactive(&self) -> PluginError {
        PluginError::ContextInactive {
            plugin: self.owner.clone(),
        }
    }

    /// Only registry mutations run under this gate, never plugin callbacks or awaits.
    pub(crate) fn with_active<T>(
        &self,
        action: impl FnOnce() -> Result<T, PluginError>,
    ) -> Result<T, PluginError> {
        let resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !resources.accepting {
            return Err(self.inactive());
        }
        action()
    }

    pub(crate) fn with_readable<T>(
        &self,
        action: impl FnOnce() -> Result<T, PluginError>,
    ) -> Result<T, PluginError> {
        let resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if resources.closed {
            return Err(self.inactive());
        }
        action()
    }

    pub(crate) fn cancellation(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    pub(crate) fn on_shutdown(&self, cleanup: Cleanup) -> Result<(), PluginError> {
        let mut resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !resources.accepting {
            return Err(self.inactive());
        }
        if resources.cleanups.len() >= self.limits.max_cleanup_hooks {
            return Err(PluginError::ResourceLimit {
                plugin: self.owner.clone(),
                resource: "cleanup hooks",
            });
        }
        resources.cleanups.push(cleanup);
        Ok(())
    }

    pub(crate) fn spawn_task(&self, task: PluginTask) -> Result<(), PluginError> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| {
            PluginError::InvalidManifest("owned plugin tasks require a Tokio runtime".into())
        })?;
        let mut resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !resources.accepting {
            return Err(self.inactive());
        }
        let previous = std::mem::take(&mut resources.tasks);
        for mut handle in previous {
            if !handle.is_finished() {
                resources.tasks.push(handle);
                continue;
            }
            // Polling a completed join handle does not poll plugin code under this lock.
            let failure = match (&mut handle).now_or_never() {
                Some(Ok(Ok(()))) => None,
                Some(Ok(Err(message))) => Some(message),
                Some(Err(_)) => Some("owned plugin task failed".into()),
                None => {
                    resources.tasks.push(handle);
                    None
                }
            };
            if resources.task_failure.is_none() {
                resources.task_failure = failure;
            }
        }
        if resources.tasks.len() >= self.limits.max_owned_tasks {
            return Err(PluginError::ResourceLimit {
                plugin: self.owner.clone(),
                resource: "owned tasks",
            });
        }
        let cancellation = self.cancellation.clone();
        resources.tasks.push(runtime.spawn(async move {
            std::panic::AssertUnwindSafe(async move {
                tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => {},
                    _ = task => {},
                }
            })
            .catch_unwind()
            .await
            .map_err(|_| "owned plugin task panicked".to_string())
        }));
        Ok(())
    }

    pub(crate) fn begin_shutdown(&self) {
        let mut resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        resources.accepting = false;
        self.cancellation.cancel();
    }

    /// Drop-time/cancel-time safety net; explicit shutdown still awaits cleanup.
    pub(crate) fn abort_tasks(&self) {
        self.begin_shutdown();
        let resources = self
            .resources
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        for task in &resources.tasks {
            task.abort();
        }
    }

    /// Break callback/context ownership cycles if an owner is dropped without awaiting shutdown.
    pub(crate) fn discard(&self) {
        let (tasks, cleanups) = {
            let mut resources = self
                .resources
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            resources.accepting = false;
            resources.closed = true;
            self.cancellation.cancel();
            (
                std::mem::take(&mut resources.tasks),
                std::mem::take(&mut resources.cleanups),
            )
        };
        for task in tasks {
            task.abort();
        }
        // User-owned Drop implementations must never run while our registry/scope lock is held.
        drop(cleanups);
    }

    pub(crate) async fn shutdown(&self, deadline: Instant) -> Vec<String> {
        self.begin_shutdown();
        let (tasks, cleanups, task_failure) = {
            let mut resources = self
                .resources
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            (
                std::mem::take(&mut resources.tasks),
                std::mem::take(&mut resources.cleanups),
                resources.task_failure.take(),
            )
        };
        for task in &tasks {
            task.abort();
        }
        let mut errors = task_failure.into_iter().collect::<Vec<_>>();
        for task in tasks {
            match tokio::time::timeout_at(deadline, task).await {
                Ok(Ok(Ok(()))) => {}
                Ok(Ok(Err(message))) => errors.push(message),
                Ok(Err(error)) if error.is_cancelled() => {}
                Ok(Err(_)) => errors.push("owned plugin task failed".into()),
                Err(_) => errors.push("owned plugin task exceeded shutdown deadline".into()),
            }
        }
        // Ordered async disposal is deliberate; later registrations depend on earlier ones.
        for cleanup in cleanups.into_iter().rev() {
            match bounded_callback(deadline, cleanup).await {
                Ok(()) => {}
                Err(message) => errors.push(format!("owned cleanup failed: {message}")),
            }
        }
        self.resources
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .closed = true;
        errors
    }
}

impl Drop for PluginScope {
    fn drop(&mut self) {
        self.cancellation.cancel();
        let resources = self
            .resources
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        for task in &resources.tasks {
            task.abort();
        }
    }
}

pub(crate) async fn bounded_callback(
    deadline: Instant,
    callback: impl Future<Output = Result<(), String>> + Send,
) -> Result<(), String> {
    match tokio::time::timeout_at(
        deadline,
        std::panic::AssertUnwindSafe(callback).catch_unwind(),
    )
    .await
    {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("plugin lifecycle callback panicked".into()),
        Err(_) => Err("plugin lifecycle callback exceeded shutdown deadline".into()),
    }
}
