//! Overlay surface for platforms without a native HUD window backend.
//!
//! The window surface is a Windows deliverable built on `winit` and
//! `softbuffer`; every other platform gets this stub, which fails every
//! operation with [`OverlayError::Unsupported`].

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::Rect;
use phoenix_desktop_types::hud::{Hud, HudEvent, HudScene};
use tokio::sync::mpsc;

/// Placeholder HUD surface for platforms without a window backend.
///
/// It can never be constructed: [`HudSurface::open`] always returns the typed
/// unsupported error, so the [`Hud`] methods below are only a total
/// implementation of the contract.
#[derive(Debug)]
pub struct HudSurface {
    /// Never constructed.
    _private: (),
}

impl HudSurface {
    /// Always fails: this platform has no HUD window backend.
    ///
    /// # Errors
    ///
    /// Always returns [`OverlayError::Unsupported`].
    pub fn open(_bounds: Rect) -> Result<Self, OverlayError> {
        Err(super::unsupported("opening the overlay"))
    }

    /// Always false: this platform never runs an overlay window.
    #[must_use]
    pub fn is_running(&self) -> bool {
        false
    }
}

impl Hud for HudSurface {
    fn present(&self, _scene: HudScene) -> Result<(), OverlayError> {
        Err(super::unsupported("presenting a scene"))
    }

    fn events(&self) -> mpsc::Receiver<HudEvent> {
        // No window can emit events; the channel closes immediately.
        let (_sender, receiver) = mpsc::channel(1);
        receiver
    }

    fn hide_for_capture(&self) -> Result<(), OverlayError> {
        Err(super::unsupported("hiding the overlay"))
    }

    fn restore_after_capture(&self) -> Result<(), OverlayError> {
        Err(super::unsupported("restoring the overlay"))
    }
}
