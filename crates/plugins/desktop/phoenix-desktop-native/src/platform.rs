//! Selection of the backend for the target platform.

use std::sync::Arc;

use phoenix_desktop_types::{Accessibility, Driver};

/// The driver for the target platform.
///
/// Windows and Linux X11 have native implementations; every other target gets
/// a driver that reports its operations as unsupported.
pub(crate) fn driver() -> Arc<dyn Driver> {
    #[cfg(windows)]
    {
        Arc::new(crate::windows::DesktopDriver::new())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(crate::linux::DesktopDriver::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(crate::unsupported::UnsupportedDriver)
    }
}

/// The accessibility backend for the target platform.
pub(crate) fn accessibility() -> Arc<dyn Accessibility> {
    #[cfg(windows)]
    {
        Arc::new(crate::windows::ElementSource)
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(crate::linux::ElementSource::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(crate::unsupported::UnsupportedAccessibility)
    }
}
