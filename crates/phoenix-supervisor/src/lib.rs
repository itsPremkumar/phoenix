//! The always-on service: supervision, self-healing and registration.
//!
//! Phoenix is an agent that has to answer at any hour. That is a different problem
//! from answering well once: the process has to survive the network going away, the
//! disk filling up, a provider being unreachable for an hour, and the operator
//! rebooting the machine.
//!
//! This crate is the part of Phoenix that makes that possible.
//!
//! * [`supervisor`] owns the server process: it starts it, watches it, restarts it
//!   with a growing and jittered delay, and stops restarting when the failures stop
//!   being a pattern and start being a condition.
//! * [`health`] probes the server over HTTP, so a server that is alive but no longer
//!   able to work is noticed.
//! * [`recovery`] repairs the state a crash leaves behind: runs that were in flight,
//!   task leases that expired, a write-ahead log that grew without bound.
//! * [`journal`] remembers what happened, across reboots, so a crash is not a
//!   mystery.
//! * [`service`] registers the supervisor with the operating system, so it comes back
//!   by itself.
//!
//! The rule the whole crate follows: a repair that cannot be explained is not a
//! repair. Every action is recorded, every bound is checked at load time, and a
//! failure that cannot be fixed automatically is reported to a human rather than
//! retried forever.

pub mod backoff;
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
pub use health::{HealthProbe, HealthReport, HealthState};
pub use journal::{CrashLoop, ExitRecord, SupervisorJournal};
pub use logs::RotatingLog;
pub use process::{CommandSpec, Exit, ManagedChild};
pub use recovery::{Recovery, RecoveryAction, RecoveryOutcome, RecoveryReport};
pub use report::{ServiceReport, ServiceState};
pub use service::{Registration, ServiceManager, ServiceSpec};
pub use state::{InstanceLock, PidRecord, ServicePaths};
pub use supervisor::{Supervisor, SupervisorConfig, SupervisorError, SupervisorOutcome};

/// Wait for the signal that asks the service to stop.
///
/// Ctrl+C and Ctrl+Break on Windows, SIGTERM and SIGINT everywhere else. The service
/// has to answer the same signal the operating system sends when it stops a unit, so
/// the server gets to finish the work it has in flight.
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
