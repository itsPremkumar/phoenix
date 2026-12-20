#![forbid(unsafe_code)]
//! Grounding and verification model roles for Phoenix's desktop embodiment.
//!
//! This crate is the provider-agnostic core of the grounding lane. A
//! [`GroundingService`] asks a [`GroundingModel`] for typed proposals, accepts
//! only a unique candidate whose point, bounds and confidence are all inside
//! their domains, and maps it back from the cropped image to the source
//! observation with the pixel-center convention documented in
//! `phoenix_desktop_types::geometry`. Verification runs an [`OsCheck`] first
//! and only falls back to a vision verdict when the OS predicate cannot
//! decide; an `Uncertain` verdict is returned unchanged and is never retried
//! here.
//!
//! Nothing in this crate injects input, resolves OS handles or chooses a
//! provider: models return coordinates and verdicts, and the desktop control
//! session remains the only action owner. [`GroundingPlugin`] only registers
//! the lane as a host service; the host injects the model and OS predicate.
//! [`ProviderGroundingModel`] is the concrete adapter over Phoenix's canonical
//! provider contract for hosts that route the lane through a configured
//! provider.

mod crop;
mod error;
mod frame;
mod model;
mod plugin;
mod provider;
mod service;

pub use crop::CropTransform;
pub use error::GroundingError;
pub use model::{GroundingCandidate, GroundingModel, NoOsCheck, NormRect, OsCheck, OsCheckOutcome};
pub use plugin::{
    GroundingHandle, GroundingLane, GroundingPlugin, GROUNDING_SERVICE, GROUNDING_SERVICE_KEY,
    PLUGIN_ID,
};
pub use provider::ProviderGroundingModel;
pub use service::{GroundedTarget, GroundingService};
