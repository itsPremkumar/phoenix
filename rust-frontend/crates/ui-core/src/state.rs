//! Per-frame state shared by the app shell and the sections it hosts.

use egui::Ui;
use ui_design::primitives::Toast;
use ui_design::tokens::TokenSet;

use crate::config::LimitsConfig;
use crate::copy::CopyCatalog;
use crate::section::SectionId;

/// Honest connectivity of the shell to the Phoenix gateway.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ConnectionState {
    /// No probe has run yet.
    #[default]
    Unknown,
    /// A connection attempt is in flight.
    Connecting,
    /// The gateway answered.
    Connected,
    /// A dropped connection is being retried.
    Reconnecting {
        /// Retry attempt number, starting at one.
        attempt: u32,
    },
    /// The gateway is unreachable and no retry is scheduled.
    Disconnected {
        /// Why the connection stopped.
        reason: String,
    },
}

/// State owned by the application for the lifetime of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppState {
    /// Section currently shown in the shell body.
    pub active_section: SectionId,
    /// Notifications waiting to be shown.
    pub toasts: Vec<Toast>,
    /// Connectivity shown by the shell.
    pub connection: ConnectionState,
}

impl AppState {
    /// Creates state with `active_section` selected, no notifications and an
    /// unknown connection.
    #[must_use]
    pub fn new(active_section: SectionId) -> Self {
        Self {
            active_section,
            toasts: Vec::new(),
            connection: ConnectionState::Unknown,
        }
    }
}

/// Everything one section renderer may borrow for a single frame.
pub struct ScreenContext<'a> {
    /// Ui the renderer draws into.
    pub ui: &'a mut Ui,
    /// Resolved design tokens for the active theme.
    pub tokens: &'a TokenSet,
    /// Resolved user-visible copy.
    pub copy: &'a CopyCatalog,
    /// Mutable application state.
    pub state: &'a mut AppState,
    /// Configured UI limits.
    pub limits: &'a LimitsConfig,
}
