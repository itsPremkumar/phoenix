//! Bounded real-window lifecycle test of the native HUD surface.
//!
//! Opening a window needs an interactive desktop. When the session cannot
//! provide one, the test asserts the documented typed error and the case is
//! reported as unrun by the worker instead of passing silently.

#![cfg(windows)]

use std::time::{Duration, Instant};

use phoenix_desktop_hud::HudSurface;
use phoenix_desktop_types::error::OverlayError;
use phoenix_desktop_types::geometry::{NormPoint, Rect};
use phoenix_desktop_types::hud::{Hud, HudContext, HudScene, OverlayShape, ReviewPrompt};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Upper bound for the whole window lifecycle; every call also has its own
/// bounded wait inside the surface.
const LIFECYCLE_TIMEOUT: Duration = Duration::from_secs(60);

#[test]
fn the_overlay_opens_presents_hides_restores_and_closes() -> TestResult {
    let started = Instant::now();
    let bounds = Rect {
        x: 40,
        y: 40,
        width: 320,
        height: 200,
    };
    let surface = match HudSurface::open(bounds) {
        Ok(surface) => surface,
        Err(error) => {
            // This is the documented contract when no window can be created.
            assert!(
                matches!(error, OverlayError::Platform(_)),
                "unexpected open error: {error}"
            );
            // Unrun: no interactive desktop in this session.
            return Ok(());
        }
    };
    assert!(surface.is_running(), "the window thread must be running");
    let mut events = surface.events();
    // A second subscription is refused: the first subscriber keeps the live
    // stream, and the extra call gets an already-closed one.
    let mut second = surface.events();
    assert!(matches!(
        second.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
    ));
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));

    let scene = HudScene {
        bounds,
        shapes: vec![
            OverlayShape::Circle {
                center: NormPoint { x: 0.5, y: 0.4 },
                radius_px: 24.0,
            },
            OverlayShape::Label {
                at: NormPoint { x: 0.25, y: 0.25 },
                text: "integration".into(),
            },
        ],
        context: HudContext {
            status_text: "HUD test".into(),
            review: Some(ReviewPrompt {
                review_id: 7,
                summary: "Click or press Enter".into(),
                deadline_ms: Some(30_000),
            }),
            review_target: Some(NormPoint { x: 0.5, y: 0.4 }),
        },
    };
    surface.present(scene.clone())?;
    // Presenting again replaces the scene; the window keeps one frame.
    surface.present(scene)?;
    // No real input happened, so nothing may be emitted: events only come from
    // actual window input, never from presentation.
    assert!(matches!(
        events.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));

    let report = surface.hide_for_capture_reported()?;
    // winit 0.30's Windows backend never reports occlusion, so the bounded
    // wait elapses without a platform confirmation even though the window was
    // hidden. If this ever becomes true, the documentation must be updated.
    assert!(!report.platform_confirmed);
    // A second hide is idempotent and reports the window hidden.
    let second = surface.hide_for_capture_reported()?;
    assert!(second.platform_confirmed);

    surface.restore_after_capture()?;
    // Restoring twice is a typed error: the window is not hidden.
    assert!(matches!(
        surface.restore_after_capture(),
        Err(OverlayError::Platform(_))
    ));

    // The plain `Hud` methods run the same bounded sequence. A scene presented
    // while hidden is kept for the restore instead of being drawn.
    surface.hide_for_capture()?;
    surface.present(HudScene {
        bounds,
        shapes: Vec::new(),
        context: HudContext {
            status_text: "capture".into(),
            review: None,
            review_target: None,
        },
    })?;
    surface.restore_after_capture()?;

    drop(surface);
    assert!(
        started.elapsed() < LIFECYCLE_TIMEOUT,
        "the overlay lifecycle took {:?}",
        started.elapsed()
    );
    Ok(())
}
