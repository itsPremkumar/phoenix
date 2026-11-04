//! Process lifecycle helpers shared by Phoenix entry points, plus the
//! application-level runtime family: the former `phoenix-roaming` (peer-to-peer
//! roaming transport), `phoenix-update-core` (self-update),
//! `phoenix-install-context` (installation discovery) and `phoenix-build-info`
//! (build metadata) crates now live here as [`roaming`], [`update_core`],
//! [`install_context`] and [`build_info`] (see `docs/CRATE_CONSOLIDATION_PLAN.md`,
//! next-list N2); the old crate names remain as compatibility shims.
//! `phoenix-environments` stays its own crate: `phoenix-config` consumes it and
//! this crate depends on `phoenix-config`, so absorbing it here would create a
//! package cycle.

pub mod apply;
pub mod absolute_path;
pub mod build_info;
pub mod home_dir;
pub mod install_context;
pub mod review;
pub mod roaming;
pub mod turn_diff;
pub mod update_core;

use std::future::Future;
use std::time::Duration;

use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// The server did not finish draining within the configured shutdown grace period.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("service did not shut down within {grace:?}")]
pub struct ShutdownTimeout {
    pub grace: Duration,
}

/// Race a service future against a shutdown signal, then give the service a bounded
/// period to drain after its cancellation token is cancelled.
pub async fn supervise<F, S>(
    service: F,
    shutdown_signal: S,
    cancellation: CancellationToken,
    grace: Duration,
) -> Result<F::Output, ShutdownTimeout>
where
    F: Future,
    S: Future<Output = ()>,
{
    tokio::pin!(service);
    tokio::pin!(shutdown_signal);

    tokio::select! {
        output = &mut service => Ok(output),
        _ = &mut shutdown_signal => {
            cancellation.cancel();
            tokio::time::timeout(grace, &mut service)
                .await
                .map_err(|_| ShutdownTimeout { grace })
        }
    }
}

/// Wait for Ctrl+C on every platform and SIGTERM on Unix.
pub async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};

        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "failed to register SIGTERM handler; Ctrl+C remains available");
                if let Err(error) = tokio::signal::ctrl_c().await {
                    tracing::error!(%error, "failed to await Ctrl+C");
                }
                return;
            }
        };
        tokio::select! {
            result = tokio::signal::ctrl_c() => {
                if let Err(error) = result {
                    tracing::error!(%error, "failed to await Ctrl+C");
                }
            }
            _ = terminate.recv() => {}
        }
    }

    #[cfg(windows)]
    {
        let mut ctrl_break = match tokio::signal::windows::ctrl_break() {
            Ok(signal) => signal,
            Err(error) => {
                tracing::warn!(%error, "failed to register Ctrl+Break handler; Ctrl+C remains available");
                if let Err(error) = tokio::signal::ctrl_c().await {
                    tracing::error!(%error, "failed to await Ctrl+C");
                }
                return;
            }
        };
        tokio::select! {
            result = tokio::signal::ctrl_c() => {
                if let Err(error) = result {
                    tracing::error!(%error, "failed to await Ctrl+C");
                }
            }
            _ = ctrl_break.recv() => {}
        }
    }

    #[cfg(not(any(unix, windows)))]
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::error!(%error, "failed to await Ctrl+C");
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    use std::future::pending;

    #[tokio::test]
    async fn service_completion_before_signal_returns_normally() {
        let cancellation = CancellationToken::new();
        let result = supervise(
            async { 42 },
            pending::<()>(),
            cancellation.clone(),
            Duration::from_millis(50),
        )
        .await
        .unwrap();
        assert_eq!(result, 42);
        assert!(!cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn shutdown_cancels_then_allows_service_to_drain() {
        let cancellation = CancellationToken::new();
        let service_token = cancellation.clone();
        let result = supervise(
            async move {
                service_token.cancelled().await;
                "drained"
            },
            async {},
            cancellation.clone(),
            Duration::from_millis(100),
        )
        .await
        .unwrap();
        assert_eq!(result, "drained");
        assert!(cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn shutdown_timeout_is_reported_if_service_does_not_drain() {
        let cancellation = CancellationToken::new();
        let result = supervise(
            pending::<()>(),
            async {},
            cancellation.clone(),
            Duration::from_millis(5),
        )
        .await;
        assert_eq!(
            result.unwrap_err(),
            ShutdownTimeout {
                grace: Duration::from_millis(5)
            }
        );
        assert!(cancellation.is_cancelled());
    }
}
