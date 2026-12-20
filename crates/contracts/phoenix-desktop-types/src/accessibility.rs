//! Accessibility-tree queries: windows, elements and focus.

use serde::{Deserialize, Serialize};

use crate::error::DesktopError;
use crate::observation::WindowInfo;

/// One element of a window's accessibility tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedElement {
    /// Zero-based position in the element list of its window.
    pub index: usize,
    /// Accessibility role such as `button` or `edit`.
    pub role: String,
    /// Human-readable label, name or text of the element.
    pub label: String,
    /// Whether the element accepts an action such as a click.
    pub actionable: bool,
}

/// Accessibility-tree operations the control session needs.
///
/// Implementations live in platform plugin crates; this crate defines the
/// contract and a test fake only. Element indices identify the elements an
/// [`crate::action::Target::Element`] refers to.
pub trait Accessibility: Send + Sync {
    /// Top-level windows currently on the desktop.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::Unsupported`] when the platform has no
    /// accessibility backend and [`DesktopError::PermissionDenied`] when the
    /// operating system refuses access to the tree.
    fn windows(&self) -> Result<Vec<WindowInfo>, DesktopError>;

    /// Elements of `window`, indexed contiguously from zero.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the window is gone or the platform
    /// refuses access to its tree.
    fn elements(&self, window: &WindowInfo) -> Result<Vec<ObservedElement>, DesktopError>;

    /// Give keyboard focus to `window`.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the window is gone or the platform
    /// refuses the focus request.
    fn focus(&self, window: &WindowInfo) -> Result<(), DesktopError>;
}

#[cfg(test)]
mod tests {
    use super::ObservedElement;

    #[test]
    fn observed_element_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let element = ObservedElement {
            index: 3,
            role: "button".into(),
            label: "Save".into(),
            actionable: true,
        };
        let json = serde_json::to_string(&element)?;
        let back: ObservedElement = serde_json::from_str(&json)?;
        assert_eq!(back, element);
        Ok(())
    }
}
