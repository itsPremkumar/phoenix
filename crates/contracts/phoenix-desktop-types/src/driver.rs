//! Production driver contracts: capture, input and the system input stream.
//!
//! Platform plugin crates implement [`Driver`]; the deterministic fake lives
//! in the `testing` module behind test support.

use tokio::sync::mpsc;

use crate::action::{MouseButton, Primitive};
use crate::error::DesktopError;
use crate::geometry::MonitorInfo;
use crate::observation::{CaptureRequest, Observation, PointerState, WindowInfo};

/// Capability flags a driver reports.
///
/// Kept as a compact bit set instead of four boolean fields so the type stays
/// cheap to copy and a new capability does not change every value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Capabilities(u8);

impl Capabilities {
    /// No capabilities.
    pub const NONE: Self = Self(0b0000);
    /// Screen capture is supported.
    pub const CAPTURE: Self = Self(0b0001);
    /// Synthetic input is supported.
    pub const INPUT: Self = Self(0b0010);
    /// A native HUD is supported.
    pub const HUD: Self = Self(0b0100);
    /// Accessibility-tree queries are supported.
    pub const ACCESSIBILITY: Self = Self(0b1000);
    /// Every capability.
    pub const ALL: Self = Self(0b1111);

    /// True when every flag in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Every flag present in either set.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// True when screen capture is supported.
    #[must_use]
    pub const fn capture(self) -> bool {
        self.contains(Self::CAPTURE)
    }

    /// True when synthetic input is supported.
    #[must_use]
    pub const fn input(self) -> bool {
        self.contains(Self::INPUT)
    }

    /// True when a native HUD is supported.
    #[must_use]
    pub const fn hud(self) -> bool {
        self.contains(Self::HUD)
    }

    /// True when accessibility-tree queries are supported.
    #[must_use]
    pub const fn accessibility(self) -> bool {
        self.contains(Self::ACCESSIBILITY)
    }
}

/// What the OS can establish about who produced an input event.
///
/// Provenance is evidence, not proof. An OS without injection flags reports
/// [`InputProvenance::Unknown`], and policy must treat unknown as unsafe for
/// destructive actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputProvenance {
    /// The OS established that a person produced the event.
    Physical,
    /// Input injected by this process.
    SelfInjected,
    /// Input injected by another process.
    OtherInjected,
    /// The OS cannot tell.
    Unknown,
}

/// One input event with the data takeover and stop decisions need.
///
/// Events may carry typed text and key names. They are ephemeral: never
/// persist or log them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputEvent {
    /// What happened.
    pub kind: InputKind,
    /// Who the OS says produced it.
    pub provenance: InputProvenance,
    /// Monotonic milliseconds since the driver started.
    pub at_ms: u64,
}

/// Kind of input event observed on the system stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputKind {
    /// A key press or release.
    Key {
        /// Key name as the OS reports it.
        name: String,
        /// True for a press, false for a release.
        pressed: bool,
    },
    /// Absolute pointer movement.
    PointerMove {
        /// X in virtual-desktop pixels.
        x: i32,
        /// Y in virtual-desktop pixels.
        y: i32,
    },
    /// A mouse button press or release.
    Button {
        /// Which button.
        button: MouseButton,
        /// True for a press, false for a release.
        pressed: bool,
    },
    /// Wheel or trackpad scroll.
    Wheel {
        /// Positive is up/away, negative is down/toward.
        delta: i32,
    },
}

/// One item from the system-wide input stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSignal {
    /// An input event was observed.
    Event(InputEvent),
    /// The listener stopped delivering events (permission revoked, hook
    /// removed, queue overflow). Input must be treated as unsafe until a new
    /// subscription is healthy.
    ListenerLost {
        /// Why the listener stopped.
        reason: String,
    },
}

/// The OS-level desktop operations the control session needs.
///
/// Implementations live in platform plugin crates; this crate defines the
/// contract and test fakes only.
pub trait Driver: Send + Sync {
    /// Monitors currently attached to the desktop.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::Unsupported`] when the driver cannot enumerate
    /// monitors.
    fn monitors(&self) -> Result<Vec<MonitorInfo>, DesktopError>;

    /// Capture the screen region described by `request`.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the requested monitor is unknown or the
    /// platform refuses the capture.
    fn capture(&self, request: CaptureRequest) -> Result<Observation, DesktopError>;

    /// The focused window, if the platform reports one.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the platform query fails.
    fn active_window(&self) -> Result<Option<WindowInfo>, DesktopError>;

    /// The pointer state, if the platform reports one.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the platform query fails.
    fn pointer(&self) -> Result<Option<PointerState>, DesktopError>;

    /// Execute one input primitive.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the input is not supported or the
    /// operating system refuses it.
    fn perform(&self, primitive: Primitive) -> Result<(), DesktopError>;

    /// Subscribe to the system-wide input stream.
    ///
    /// Only one subscription is active at a time; calling this again returns
    /// a fresh stream and closes the previous one.
    fn input_events(&self) -> mpsc::Receiver<InputSignal>;

    /// What this driver can actually do on the current platform.
    fn capabilities(&self) -> Capabilities;
}

#[cfg(test)]
mod tests {
    use super::Capabilities;

    #[test]
    fn union_combines_flags_without_overstating_others() {
        let capture_and_input = Capabilities::CAPTURE.union(Capabilities::INPUT);
        assert!(capture_and_input.capture());
        assert!(capture_and_input.input());
        assert!(!capture_and_input.hud());
        assert!(!capture_and_input.accessibility());
        assert_eq!(
            capture_and_input,
            Capabilities::CAPTURE.union(Capabilities::INPUT)
        );
        assert_eq!(
            Capabilities::NONE.union(Capabilities::NONE),
            Capabilities::NONE
        );
        assert_eq!(
            Capabilities::ALL.union(Capabilities::CAPTURE),
            Capabilities::ALL
        );
    }
}
