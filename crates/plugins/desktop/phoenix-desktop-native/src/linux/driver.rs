//! The X11 driver: one shared connection plus the driver contract.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};

use phoenix_desktop_types::{
    Capabilities, CaptureRequest, DesktopError, Driver, InputSignal, MonitorInfo, Observation,
    PointerState, Primitive, WindowInfo,
};
use tokio::sync::mpsc;

use super::capture;
use super::connection::X11Connection;
use super::held::HeldInputs;
use super::input;

/// The Linux X11 implementation of the driver contracts.
#[derive(Debug)]
pub(crate) struct DesktopDriver {
    connection: Arc<X11Connection>,
    next_observation: AtomicU64,
    held: Mutex<HeldInputs>,
}

impl DesktopDriver {
    /// Create a driver backed by the process-wide X11 connection.
    pub(crate) fn new() -> Self {
        Self {
            connection: X11Connection::shared(),
            next_observation: AtomicU64::new(1),
            held: Mutex::new(HeldInputs::default()),
        }
    }
}

impl Default for DesktopDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DesktopDriver {
    fn drop(&mut self) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let mut sink = input::XtestSink::new(&self.connection);
        if let Err(error) = held.release_all(&mut sink) {
            tracing::warn!(%error, "held inputs could not all be released while shutting down");
        }
    }
}

impl Driver for DesktopDriver {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        self.connection.with_client(capture::monitors)
    }

    fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError> {
        self.connection
            .with_client(|client| capture::grab(client, &self.next_observation, &request))
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
        self.connection.with_client(capture::active_window)
    }

    fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
        self.connection.with_client(capture::pointer)
    }

    fn perform(&self, primitive: Primitive) -> Result<(), DesktopError> {
        input::perform(&self.connection, &self.held, primitive)
    }

    fn input_events(&self) -> mpsc::Receiver<InputSignal> {
        input::input_events()
    }

    fn capabilities(&self) -> Capabilities {
        self.connection.capabilities()
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{DesktopError, Driver, InputSignal};

    use super::DesktopDriver;

    #[test]
    fn capabilities_are_consistent_with_the_connection() {
        let capabilities = DesktopDriver::new().capabilities();
        // Input injection shares the server connection with capture, so it
        // can never be reported without capture.
        if capabilities.input() {
            assert!(capabilities.capture());
        }
        if std::env::var_os("DISPLAY").is_none() {
            assert!(!capabilities.capture());
            assert!(!capabilities.input());
        }
    }

    #[tokio::test]
    async fn the_input_stream_reports_a_lost_listener() {
        let mut stream = DesktopDriver::new().input_events();
        assert!(matches!(
            stream.recv().await,
            Some(InputSignal::ListenerLost { .. })
        ));
    }

    #[test]
    fn monitor_queries_are_typed() -> Result<(), DesktopError> {
        match DesktopDriver::new().monitors() {
            Ok(monitors) => {
                assert_ne!(monitors, Vec::new());
                for monitor in monitors {
                    assert_ne!(monitor.id, "");
                    assert!(monitor.bounds.is_valid());
                    assert!(monitor.scale > 0.0);
                }
            }
            Err(
                DesktopError::Unsupported(_)
                | DesktopError::Io(_)
                | DesktopError::PermissionDenied(_),
            ) => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }
}
