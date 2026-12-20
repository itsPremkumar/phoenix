//! Typed failures of the grounding lane.

use phoenix_desktop_types::{DesktopError, ModelError, Rect};
use thiserror::Error;

/// Everything that can go wrong while grounding or verifying an action.
///
/// Validation variants carry the offending values exactly as the model
/// reported them; an out-of-range coordinate is never clamped on the way into
/// an error.
#[derive(Debug, Error)]
pub enum GroundingError {
    /// The model call failed.
    #[error(transparent)]
    Model(#[from] ModelError),
    /// A geometry operation or an operating-system predicate failed.
    #[error(transparent)]
    Desktop(#[from] DesktopError),
    /// The model returned no target.
    #[error("the model returned no target for `{query}`")]
    NoMatch {
        /// The query that was grounded.
        query: String,
    },
    /// The model returned more than one target.
    #[error("the model returned {count} targets for `{query}`; exactly one is required")]
    Ambiguous {
        /// The query that was grounded.
        query: String,
        /// How many candidates the model returned.
        count: usize,
    },
    /// A candidate point is not finite or lies outside `0..=1`.
    #[error("candidate point ({x}, {y}) is outside 0..=1")]
    InvalidPoint {
        /// Reported horizontal fraction.
        x: f64,
        /// Reported vertical fraction.
        y: f64,
    },
    /// Candidate bounds are empty, not finite or outside `0..=1`.
    #[error(
        "candidate bounds (x {x}, y {y}, width {width}, height {height}) are not a non-empty box inside 0..=1"
    )]
    InvalidBounds {
        /// Reported left edge.
        x: f64,
        /// Reported top edge.
        y: f64,
        /// Reported width.
        width: f64,
        /// Reported height.
        height: f64,
    },
    /// A candidate confidence is not finite or lies outside `0..=1`.
    #[error("candidate confidence {confidence} is outside 0..=1")]
    InvalidConfidence {
        /// Reported confidence.
        confidence: f64,
    },
    /// The region of interest is not a usable crop of the observation.
    #[error("region of interest {roi:?} is not a usable crop of {source_bounds:?}: {reason}")]
    InvalidCrop {
        /// Bounds of the observation the crop was cut from.
        source_bounds: Rect,
        /// Requested region of interest.
        roi: Rect,
        /// Why the crop is unusable.
        reason: String,
    },
    /// The observation frame cannot be cropped to the region of interest.
    #[error("the observation frame cannot be cropped to the region of interest: {reason}")]
    InvalidFrame {
        /// Why the frame is unusable.
        reason: String,
    },
}
