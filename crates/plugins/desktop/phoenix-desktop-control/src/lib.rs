#![forbid(unsafe_code)]
//! Desktop control session: the single action owner, safety gates and local
//! review for Phoenix's desktop embodiment.
//!
//! One [`Owner`] task serializes every driver operation of a session: it
//! validates observation envelopes, classifies destructive actions, parks
//! them in `Reviewing` until the local HUD confirms, blocks repeated identical
//! actions, pauses on physical takeover and releases held inputs on stop.
//!
//! The crate is platform independent: it performs no OS calls and talks only
//! to the [`Driver`](phoenix_desktop_types::Driver) and
//! [`Hud`](phoenix_desktop_types::Hud) contracts, so the whole owner loop is
//! tested against deterministic fakes.
//!
//! # Safety model
//!
//! - An action planned against an older observation than the latest capture is
//!   refused.
//! - A destructive action executes only after a
//!   [`HudEvent::Confirm`](phoenix_desktop_types::HudEvent::Confirm) carrying
//!   the pending review id; commands from the model side can never clear the
//!   review.
//! - The fourth identical action in a row is refused.
//! - Physical input (or input of unknown provenance) pauses the session.
//! - Stop wins over queued and in-flight work and releases held keys and
//!   buttons in reverse press order.

mod owner;
mod records;
mod review;
mod takeover;

/// Most annotation shapes accepted in one `desktop_annotate` batch.
///
/// The tool adapter refuses a larger batch before queueing it and the owner
/// checks it again at the session boundary, so both call sites share this one
/// limit.
pub(crate) const MAX_ANNOTATION_SHAPES: usize = 64;

/// Longest label text accepted by one annotation, in characters.
///
/// Counted in `char`s rather than bytes so a multi-byte label is bounded by
/// what the HUD renders.
pub(crate) const MAX_ANNOTATION_TEXT_CHARS: usize = 256;

pub mod gate;
pub mod plugin;
pub mod tools;

#[cfg(test)]
mod support;

pub use gate::RepeatGuard;
pub use owner::{ControlHandle, Owner};
pub use plugin::{ControlService, DesktopControlPlugin, CONTROL_SERVICE, PLUGIN_ID};
pub use records::{
    RecordsHealth, ACTION_OUTCOME_CANCELLED, ACTION_OUTCOME_CONFIRMED, ACTION_OUTCOME_EXECUTED,
    ACTION_OUTCOME_INTERRUPTED, ACTION_OUTCOME_REFUSED,
};
pub use takeover::Takeover;
pub use tools::{
    ComputerActTool, ComputerObserveTool, ComputerSessionResumeTool, ComputerSessionStatusTool,
    ComputerSessionStopTool, DesktopAnnotateTool,
};
