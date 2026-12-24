pub mod backoff;
pub mod datastore;
pub mod health;
pub mod journal;
pub mod logs;
pub mod process;
pub mod recovery;
pub mod report;
pub mod service;
pub mod state;
pub mod supervisor;

pub use backoff::BackoffPolicy;
pub use datastore::{LazyStore, StoreOpenFuture, StoreOpener};
pub use health::{HealthProbe, HealthReport, HealthState};
pub use journal::{CrashLoop, ExitRecord, KillSwitchEngagement, SupervisorJournal};
pub use logs::{RotatingLog, RotatingWriter};
pub use process::{CommandSpec, Exit, ManagedChild};
pub use recovery::{CheckpointAdapter, Recovery, RecoveryAction, RecoveryOutcome, RecoveryReport};
pub use report::{ServiceReport, ServiceState};
pub use service::{Registration, ServiceManager, ServiceSpec};
pub use state::{InstanceLock, PidRecord, ServicePaths, StopRequest};
pub use supervisor::{
    Supervisor, SupervisorConfig, SupervisorError, SupervisorOutcome, SIDECAR_PID_FILE,
};

/// Exit code a server uses for a terminal schema/configuration
/// incompatibility (the database and the binary disagree). The supervisor does
/// not restart on this code: a restart cannot change either side.
pub const EXIT_SCHEMA_INCOMPATIBLE: i32 = 78;

pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};

        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "the termination handler could not be registered");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        let mut interrupt = match signal(SignalKind::interrupt()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "the interrupt handler could not be registered");
                let _ = terminate.recv().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    }

    #[cfg(windows)]
    {
        let mut ctrl_break = match tokio::signal::windows::ctrl_break() {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "the control-break handler could not be registered");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = ctrl_break.recv() => {}
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
