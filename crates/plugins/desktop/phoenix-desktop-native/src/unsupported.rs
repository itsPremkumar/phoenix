//! Fallback backend for targets without a native implementation.

use phoenix_desktop_types::{
    Accessibility, Capabilities, CaptureRequest, DesktopError, Driver, InputSignal, MonitorInfo,
    Observation, ObservedElement, PointerState, Primitive, WindowInfo,
};
use tokio::sync::mpsc;

/// The error every fallback operation returns.
fn unsupported(operation: &str) -> DesktopError {
    DesktopError::Unsupported(format!("{operation} is not available on this platform"))
}

/// A driver that reports every operation as unsupported.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct UnsupportedDriver;

impl Driver for UnsupportedDriver {
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError> {
        Err(unsupported("monitor enumeration"))
    }

    fn capture(&self, _request: CaptureRequest) -> Result<Observation, DesktopError> {
        Err(unsupported("screen capture"))
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError> {
        Err(unsupported("active-window queries"))
    }

    fn pointer(&self) -> Result<Option<PointerState>, DesktopError> {
        Err(unsupported("pointer queries"))
    }

    fn perform(&self, _primitive: Primitive) -> Result<(), DesktopError> {
        Err(unsupported("synthetic input"))
    }

    fn input_events(&self) -> mpsc::Receiver<InputSignal> {
        crate::events::lost_listener("no input listener exists on this platform")
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
    }
}

/// An accessibility backend that reports every operation as unsupported.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct UnsupportedAccessibility;

impl Accessibility for UnsupportedAccessibility {
    fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        Err(unsupported("window enumeration"))
    }

    fn elements(&self, _window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError> {
        Err(unsupported("accessibility elements"))
    }

    fn focus(&self, _window: &WindowInfo) -> Result<(), DesktopError> {
        Err(unsupported("window focus"))
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{
        Accessibility, CaptureRequest, DesktopError, Driver, InputSignal, Primitive, WindowInfo,
    };

    use super::{UnsupportedAccessibility, UnsupportedDriver};

    #[test]
    fn every_fallback_operation_is_a_typed_unsupported_error() {
        let driver = UnsupportedDriver;
        assert!(matches!(
            driver.monitors(),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            driver.capture(CaptureRequest::default()),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            driver.active_window(),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            driver.pointer(),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            driver.perform(Primitive::Wheel { delta: 1 }),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(!driver.capabilities().capture());

        let window = WindowInfo {
            title: "window".into(),
            bounds: phoenix_desktop_types::Rect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            focused: false,
        };
        let accessibility = UnsupportedAccessibility;
        assert!(matches!(
            accessibility.windows(),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            accessibility.elements(&window),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            accessibility.focus(&window),
            Err(DesktopError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn the_fallback_input_stream_reports_a_lost_listener() {
        let mut stream = UnsupportedDriver.input_events();
        assert!(matches!(
            stream.recv().await,
            Some(InputSignal::ListenerLost { .. })
        ));
    }
}
