#![forbid(unsafe_code)]
//! Platform-independent contracts for Phoenix desktop embodiment.
//!
//! This crate carries the pure data types and traits shared by the desktop
//! driver, the native HUD, the control session and the grounding models. It
//! performs no OS calls and opens no devices, windows or database
//! connections; platform implementations live in plugin crates.

pub mod accessibility;
pub mod action;
pub mod driver;
pub mod driver_service;
pub mod error;
pub mod geometry;
pub mod hud;
pub mod hud_service;
pub mod models;
pub mod observation;
pub mod safety;
pub mod session;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use accessibility::{Accessibility, ObservedElement};
pub use action::{
    Action, MouseButton, Primitive, Target, Update, MAX_CHORD_BYTES, MAX_CHORD_KEYS,
    MAX_CLICK_COUNT, MAX_SCROLL_NOTCHES, MAX_TEXT_BYTES, MAX_WAIT_MS,
};
pub use driver::{Capabilities, Driver, InputEvent, InputKind, InputProvenance, InputSignal};
pub use driver_service::DriverService;
pub use error::{ControlError, DesktopError, ModelError, OverlayError};
pub use geometry::{CoordinateMapper, MonitorInfo, NormPoint, Rect};
pub use hud::{Hud, HudContext, HudEvent, HudScene, OverlayShape, ReviewPrompt};
pub use hud_service::{HudService, HUD_SERVICE};
pub use models::{Check, GroundRequest, GroundResult, Verdict};
pub use observation::{CaptureRequest, Observation, ObservationId, PointerState, WindowInfo};
pub use safety::{classify, ConfirmPolicy, DestructiveClass, SafetyPolicy};
pub use session::{Envelope, ReviewOutcome, SessionState, Status};
