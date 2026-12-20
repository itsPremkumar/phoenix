//! Immutable observations and the identifier an action is resolved against.

use serde::{Deserialize, Serialize};

use crate::error::DesktopError;
use crate::geometry::{MonitorInfo, Rect};

/// Monotonic identifier of one captured observation.
///
/// A driver issues a new ID for every capture; an [`crate::session::Envelope`]
/// carries the ID it was planned against so stale plans can be refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObservationId(pub u64);

/// Current pointer location and button state at capture time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerState {
    /// Pointer x coordinate in virtual-desktop pixels.
    pub x: i32,
    /// Pointer y coordinate in virtual-desktop pixels.
    pub y: i32,
    /// Whether the primary (left) button is held.
    pub left: bool,
    /// Whether the secondary (right) button is held.
    pub right: bool,
}

/// The window that had focus when an observation was captured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    /// Window title as reported by the operating system.
    pub title: String,
    /// Window bounds in virtual-desktop pixels.
    pub bounds: Rect,
    /// Whether the window was focused.
    pub focused: bool,
}

/// Parameters for one capture.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRequest {
    /// Monitor to capture; `None` captures the primary monitor.
    pub monitor_id: Option<String>,
    /// Optional upper bound for the frame size in pixels.
    pub max_size: Option<(u32, u32)>,
}

/// One captured screen state.
///
/// An observation is immutable: a new capture produces a new
/// [`ObservationId`], and an action planned against an older observation is
/// refused by [`Observation::resolve`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    /// Identifier of this capture.
    pub id: ObservationId,
    /// Capture timestamp in milliseconds since an arbitrary epoch.
    pub at_ms: u64,
    /// Monitors visible at capture time.
    pub monitors: Vec<MonitorInfo>,
    /// Bounds of the captured region in virtual-desktop pixels.
    pub bounds: Rect,
    /// Encoded frame bytes when pixels were captured.
    pub frame: Option<Vec<u8>>,
    /// Pointer state at capture time.
    pub pointer: Option<PointerState>,
    /// Focused window at capture time.
    pub active_window: Option<WindowInfo>,
}

impl Observation {
    /// Resolve `id` against this observation and return its capture bounds.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::StaleObservation`] when `id` does not match
    /// this observation's [`ObservationId`].
    pub fn resolve(&self, id: ObservationId) -> Result<Rect, DesktopError> {
        if id == self.id {
            Ok(self.bounds)
        } else {
            Err(DesktopError::StaleObservation(id.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureRequest, Observation, ObservationId, PointerState, WindowInfo};
    use crate::error::DesktopError;
    use crate::geometry::{MonitorInfo, Rect};

    fn sample_observation() -> Observation {
        Observation {
            id: ObservationId(7),
            at_ms: 1_700_000_000_000,
            monitors: vec![MonitorInfo {
                id: "main".into(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 1280,
                    height: 720,
                },
                scale: 1.0,
            }],
            bounds: Rect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            },
            frame: Some(vec![1, 2, 3, 4]),
            pointer: Some(PointerState {
                x: 10,
                y: 20,
                left: false,
                right: true,
            }),
            active_window: Some(WindowInfo {
                title: "Editor".into(),
                bounds: Rect {
                    x: 0,
                    y: 0,
                    width: 640,
                    height: 480,
                },
                focused: true,
            }),
        }
    }

    #[test]
    fn observation_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let observation = sample_observation();
        let json = serde_json::to_string(&observation)?;
        let back: Observation = serde_json::from_str(&json)?;
        assert_eq!(back, observation);
        Ok(())
    }

    #[test]
    fn capture_request_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let request = CaptureRequest {
            monitor_id: Some("main".into()),
            max_size: Some((800, 600)),
        };
        let json = serde_json::to_string(&request)?;
        let back: CaptureRequest = serde_json::from_str(&json)?;
        assert_eq!(back, request);
        Ok(())
    }

    #[test]
    fn resolving_a_stale_id_is_a_typed_error() {
        let observation = sample_observation();
        let result = observation.resolve(ObservationId(8));
        assert!(matches!(result, Err(DesktopError::StaleObservation(8))));
    }

    #[test]
    fn resolving_the_current_id_returns_the_bounds() -> Result<(), DesktopError> {
        let observation = sample_observation();
        let bounds = observation.resolve(ObservationId(7))?;
        assert_eq!(bounds, observation.bounds);
        Ok(())
    }
}
