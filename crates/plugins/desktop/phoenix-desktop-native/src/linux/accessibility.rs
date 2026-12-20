//! Window enumeration over X11 and the AT-SPI gap.
//!
//! Window enumeration is served by the X11 core protocol and needs no
//! accessibility framework. Element queries and focusing would need AT-SPI,
//! which is not a dependency of this crate; they return a typed
//! [`DesktopError::Unsupported`] instead of pretending the tree is empty.

use std::sync::Arc;

use phoenix_desktop_types::{Accessibility, DesktopError, ObservedElement, WindowInfo};

use super::capture;
use super::connection::X11Connection;

/// The X11 accessibility backend.
#[derive(Debug)]
pub(crate) struct ElementSource {
    connection: Arc<X11Connection>,
}

impl ElementSource {
    /// Create a backend on the process-wide X11 connection.
    pub(crate) fn new() -> Self {
        Self {
            connection: X11Connection::shared(),
        }
    }
}

impl Default for ElementSource {
    fn default() -> Self {
        Self::new()
    }
}

impl Accessibility for ElementSource {
    fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        self.connection.with_client(capture::top_level_windows)
    }

    fn elements(&self, window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError> {
        Err(DesktopError::Unsupported(format!(
            "accessibility elements for `{}` need AT-SPI, which is not linked into this build; \
             enable the session's AT-SPI bridge and use a build with an AT-SPI backend",
            window.title
        )))
    }

    fn focus(&self, window: &WindowInfo) -> Result<(), DesktopError> {
        Err(DesktopError::Unsupported(format!(
            "focusing window `{}` is not implemented for X11; use a window-manager \
             request or the AT-SPI backend once it exists",
            window.title
        )))
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{Accessibility, DesktopError, Rect, WindowInfo};

    use super::ElementSource;

    fn sample_window() -> WindowInfo {
        WindowInfo {
            title: "sample".into(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 10,
                height: 10,
            },
            focused: false,
        }
    }

    #[test]
    fn element_queries_report_the_atspi_gap() {
        let error = ElementSource::new().elements(&sample_window());
        assert!(
            matches!(error, Err(DesktopError::Unsupported(ref message)) if message.contains("AT-SPI"))
        );
    }

    #[test]
    fn focusing_reports_unsupported() {
        assert!(matches!(
            ElementSource::new().focus(&sample_window()),
            Err(DesktopError::Unsupported(_))
        ));
    }

    #[test]
    fn window_enumeration_is_typed() -> Result<(), DesktopError> {
        match ElementSource::new().windows() {
            Ok(windows) => {
                for window in windows {
                    assert!(window.bounds.is_valid());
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
