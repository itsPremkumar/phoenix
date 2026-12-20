//! Native HUD window surface implementing [`Hud`].
//!
//! [`HudSurface`] is the platform overlay window: it presents the draw
//! commands laid out by [`crate::render`] (painted through [`crate::paint()`]),
//! reports real keyboard and mouse input as [`HudEvent`]s
//! through a bounded channel, and hides itself for screen capture.
//!
//! # Threading
//!
//! The window and its winit event loop live on one dedicated thread. Callers
//! hold a [`HudSurface`] handle whose methods post commands to that thread and
//! wait a bounded time for an answer, so a wedged window can never block the
//! control session forever. Each method documents its wait; the timeout is a
//! few seconds and a timeout is a typed
//! [`OverlayError::Platform`]
//! error. Dropping the handle is bounded too: it asks the event loop to stop,
//! waits a documented deadline, and detaches the thread with an error log
//! instead of hanging deactivation when the loop is wedged.
//!
//! # Event subscription
//!
//! The bounded event stream never loses a stop request and never queues the
//! same review decision twice. The contracts crate documents
//! [`Hud::events`] as returning a fresh stream and closing the previous one on
//! every call; this surface deliberately deviates because replacing the sender
//! would silently disable the owner's stream. The first subscriber keeps the
//! live stream, and a later call gets an already-closed stream plus an error
//! log. The contracts crate is not changed.
//!
//! # What the platform cannot guarantee
//!
//! On Windows the overlay is a transparent, undecorated, always-on-top window
//! positioned on the scene bounds. Three desktop-overlay properties have no
//! safe expression through `winit` 0.30 and `softbuffer` 0.4 alone; each would
//! need a Win32 FFI boundary that this crate does not have (it forbids unsafe
//! code):
//!
//! - **No-activate**: `winit` exposes no `WS_EX_NOACTIVATE` attribute. The
//!   window is created inactive and this crate never focuses it, but a click
//!   during a review still activates it like any other window.
//! - **Hit-testing is whole-window**: click-through is toggled for the whole
//!   window, so while a review is shown every click on the overlay is caught,
//!   not only clicks on the Confirm and Cancel buttons; clicks outside the
//!   buttons are ignored. Per-region hit-testing would need `WM_NCHITTEST`
//!   handling in Win32.
//! - **Per-pixel transparency**: `softbuffer` presents a `0RGB` buffer through
//!   GDI, which drops the alpha channel. The window itself is transparent, but
//!   fully transparent pixels in a presented frame arrive as opaque black; the
//!   overlay therefore cannot punch holes in its own frame without
//!   `UpdateLayeredWindow` or `DirectComposition`.
//! - **Capture exclusion**: `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`
//!   is a Win32 call. Hiding the window for the capture and waiting for the
//!   platform is the portable substitute; the bounded wait returns even when
//!   the platform reports nothing.
//!
//! Input provenance is also limited: `winit` marks only its own synthetic key
//! events, so this surface cannot tell OS-injected input from physical input.
//! The driver owns that classification, and the model-facing tools can never
//! reach this surface's event channel.

use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::hud::{Hud, HudEvent, HudScene};
use tokio::sync::mpsc;

#[cfg(windows)]
mod events;
#[cfg(not(windows))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(not(windows))]
pub use unsupported::HudSurface;
#[cfg(windows)]
pub use windows::HudSurface;

/// What a capture hide observed while waiting for the platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HideReport {
    /// Whether the platform reported the window hidden before the bounded
    /// wait elapsed.
    ///
    /// `false` still means the hide request was executed: the window was made
    /// invisible synchronously before the wait began. It only records that the
    /// platform sent no occlusion report, which is what happens on Windows.
    pub platform_confirmed: bool,
}

/// The overlay backend of this platform, as a typed error.
pub(crate) fn unsupported(operation: &str) -> OverlayError {
    OverlayError::Unsupported(format!(
        "{operation} needs the native HUD window, which targets Windows; this host is {}",
        std::env::consts::OS
    ))
}

/// Fail-closed HUD registered on platforms without a native overlay window.
///
/// The window surface is a Windows deliverable; elsewhere the HUD plugin still
/// registers a service so consumers get one uniform lookup, and this
/// placeholder answers every operation with the typed
/// [`OverlayError::Unsupported`] instead of pretending a window exists. It is
/// compiled on every platform so its contract is checked by the same tests as
/// the rest of the crate.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedHud;

impl UnsupportedHud {
    /// Create the placeholder.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Hud for UnsupportedHud {
    fn present(&self, _scene: HudScene) -> Result<(), OverlayError> {
        Err(unsupported("presenting a scene"))
    }

    fn events(&self) -> mpsc::Receiver<HudEvent> {
        // Nothing can draw or accept input, so the stream closes immediately.
        let (sender, receiver) = mpsc::channel(1);
        drop(sender);
        receiver
    }

    fn hide_for_capture(&self) -> Result<(), OverlayError> {
        Err(unsupported("hiding the overlay"))
    }

    fn restore_after_capture(&self) -> Result<(), OverlayError> {
        Err(unsupported("restoring the overlay"))
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::error::OverlayError;
    use phoenix_desktop_types::geometry::Rect;
    use phoenix_desktop_types::hud::{Hud, HudContext, HudScene};

    use super::UnsupportedHud;

    #[test]
    fn the_unsupported_hud_fails_closed_with_typed_errors() {
        let hud = UnsupportedHud::new();
        let scene = HudScene {
            bounds: Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            shapes: Vec::new(),
            context: HudContext::default(),
        };
        assert!(matches!(
            hud.present(scene),
            Err(OverlayError::Unsupported(_))
        ));
        assert!(matches!(
            hud.hide_for_capture(),
            Err(OverlayError::Unsupported(_))
        ));
        assert!(matches!(
            hud.restore_after_capture(),
            Err(OverlayError::Unsupported(_))
        ));
        let mut events = hud.events();
        assert!(matches!(
            events.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
        ));
    }
}
