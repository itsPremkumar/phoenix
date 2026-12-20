//! Window and element enumeration built on the safe `xcap` window list.
//!
//! Top-level windows are enumerable; child-control enumeration and giving a
//! window focus are raw `Win32` operations and report
//! [`DesktopError::Unsupported`] until an FFI boundary is approved.

use phoenix_desktop_types::{Accessibility, DesktopError, ObservedElement, WindowInfo};

use super::capture::{window_info, windows};

/// Maximum label length, matching the earlier Windows computer backend.
const ELEMENT_LABEL_LIMIT: usize = 120;

/// The Windows accessibility backend.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ElementSource;

/// Keep at most `max` characters of `text`.
fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

impl Accessibility for ElementSource {
    fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        windows()?.iter().map(window_info).collect()
    }

    fn elements(&self, window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError> {
        for candidate in windows()? {
            let info = window_info(&candidate)?;
            if info.title == window.title && info.bounds == window.bounds {
                return Ok(vec![ObservedElement {
                    index: 0,
                    role: "window".into(),
                    label: truncate_chars(&info.title, ELEMENT_LABEL_LIMIT),
                    actionable: true,
                }]);
            }
        }
        Err(DesktopError::InvalidInput(format!(
            "window `{}` is no longer present",
            window.title
        )))
    }

    fn focus(&self, window: &WindowInfo) -> Result<(), DesktopError> {
        Err(DesktopError::Unsupported(format!(
            "focusing window `{}` needs the Win32 `SetForegroundWindow` boundary, which is not approved yet",
            window.title
        )))
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{Accessibility, DesktopError, Rect, WindowInfo};

    use super::{truncate_chars, ElementSource, ELEMENT_LABEL_LIMIT};

    fn absent_window() -> WindowInfo {
        WindowInfo {
            title: "a window that cannot exist 9f3a".into(),
            bounds: Rect {
                x: -12345,
                y: -12345,
                width: 1,
                height: 1,
            },
            focused: false,
        }
    }

    #[test]
    fn labels_are_truncated_by_characters_never_bytes() {
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(truncate_chars("abc", 10), "abc");
        assert_eq!(truncate_chars("a🚀b", 2), "a🚀");
        assert!(
            truncate_chars(&"x".repeat(500), ELEMENT_LABEL_LIMIT)
                .chars()
                .count()
                <= ELEMENT_LABEL_LIMIT
        );
    }

    #[test]
    fn element_indices_are_contiguous_and_roles_are_present() -> Result<(), DesktopError> {
        let source = ElementSource;
        let windows = match source.windows() {
            Ok(windows) => windows,
            Err(DesktopError::Unsupported(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        for window in windows.iter().take(3) {
            match source.elements(window) {
                Ok(elements) => {
                    for (position, element) in elements.iter().enumerate() {
                        assert_eq!(element.index, position);
                        assert_ne!(element.role, "");
                        assert!(!element.label.is_empty() || window.title.is_empty());
                    }
                }
                // The window closed between enumeration and the query.
                Err(DesktopError::InvalidInput(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    #[test]
    fn a_window_that_is_not_present_is_a_typed_error() {
        assert!(matches!(
            ElementSource.elements(&absent_window()),
            Err(DesktopError::InvalidInput(_) | DesktopError::Unsupported(_))
        ));
    }

    #[test]
    fn focusing_is_reported_as_unsupported() {
        assert!(matches!(
            ElementSource.focus(&absent_window()),
            Err(DesktopError::Unsupported(_))
        ));
    }
}
