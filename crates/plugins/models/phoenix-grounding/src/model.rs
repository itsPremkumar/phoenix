//! Typed model output, the model surface and the OS predicate.

use std::sync::Arc;

use async_trait::async_trait;
use phoenix_desktop_types::{Check, DesktopError, GroundRequest, ModelError, NormPoint, Verdict};
use serde::{Deserialize, Serialize};

use crate::error::GroundingError;

/// A rectangle normalized to the image a model saw.
///
/// The origin is the top-left corner and every component is a fraction of the
/// image extent. A usable rectangle is finite, has positive extents and lies
/// inside `0..=1`; an out-of-range rectangle is refused, never clamped.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    /// Left edge as a fraction of the image width.
    pub x: f64,
    /// Top edge as a fraction of the image height.
    pub y: f64,
    /// Width as a fraction of the image width.
    pub width: f64,
    /// Height as a fraction of the image height.
    pub height: f64,
}

impl NormRect {
    /// True when every component is finite, both extents are positive and the
    /// rectangle lies inside `0..=1`.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            && self.width > 0.0
            && self.height > 0.0
            && self.x >= 0.0
            && self.y >= 0.0
            && self.x + self.width <= 1.0
            && self.y + self.height <= 1.0
    }
}

/// One target a model proposed for an image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundingCandidate {
    /// Located point normalized to the image the model saw.
    pub point: NormPoint,
    /// Tight bounds normalized to the image the model saw, when reported.
    pub bounds: Option<NormRect>,
    /// Model confidence in `0.0..=1.0`; the caller decides the threshold.
    pub confidence: f64,
}

impl GroundingCandidate {
    /// Check the point, bounds and confidence against their domains.
    ///
    /// Values are checked exactly as reported: an out-of-range coordinate is
    /// an error, never clamped.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::InvalidPoint`] when the point is not finite
    /// or outside `0..=1`, [`GroundingError::InvalidBounds`] for an unusable
    /// box, and [`GroundingError::InvalidConfidence`] when the confidence is
    /// not finite or outside `0..=1`.
    pub fn validate(&self) -> Result<(), GroundingError> {
        if !(0.0..=1.0).contains(&self.point.x) || !(0.0..=1.0).contains(&self.point.y) {
            return Err(GroundingError::InvalidPoint {
                x: self.point.x,
                y: self.point.y,
            });
        }
        if let Some(bounds) = self.bounds {
            if !bounds.is_valid() {
                return Err(GroundingError::InvalidBounds {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                });
            }
        }
        if !(0.0..=1.0).contains(&self.confidence) {
            return Err(GroundingError::InvalidConfidence {
                confidence: self.confidence,
            });
        }
        Ok(())
    }
}

/// The model surface of the grounding lane.
///
/// It covers both model roles: locating a target ([`Self::ground`]) and
/// judging an action's outcome ([`Self::verify`]). Implementations adapt
/// configured providers, and each method may be routed to a different model.
/// They return typed proposals and verdicts only: a model never injects
/// input, resolves an OS handle or decides whether an action may execute.
#[async_trait]
pub trait GroundingModel: Send + Sync {
    /// Propose every target matching `request` in the image the model sees.
    ///
    /// `frame` is the encoded capture of the region of interest, when pixels
    /// were captured; the service crops the observation to `request.roi`
    /// before calling, so coordinates are normalized to that crop. Returning
    /// zero or several candidates is allowed; the [`crate::GroundingService`]
    /// decides whether the answer is usable.
    ///
    /// # Errors
    ///
    /// Returns [`ModelError`] when the provider is unavailable or answers in
    /// a shape the adapter cannot use.
    async fn ground(
        &self,
        request: &GroundRequest,
        frame: Option<&[u8]>,
    ) -> Result<Vec<GroundingCandidate>, ModelError>;

    /// Judge whether `check`'s expected effect happened.
    ///
    /// # Errors
    ///
    /// Returns [`ModelError`] when the provider is unavailable or answers in
    /// a shape the adapter cannot use.
    async fn verify(&self, check: &Check) -> Result<Verdict, ModelError>;
}

/// A shared [`GroundingModel`] forwards to the value it shares.
///
/// This is what makes `Arc<dyn GroundingModel>` usable wherever a concrete
/// model is expected, so a service can hold one shared, type-erased model
/// surface without a second wrapper type. The impl adds no state and no
/// behavior: every method calls the inner value.
#[async_trait]
impl<T> GroundingModel for Arc<T>
where
    T: GroundingModel + ?Sized,
{
    async fn ground(
        &self,
        request: &GroundRequest,
        frame: Option<&[u8]>,
    ) -> Result<Vec<GroundingCandidate>, ModelError> {
        (**self).ground(request, frame).await
    }

    async fn verify(&self, check: &Check) -> Result<Verdict, ModelError> {
        (**self).verify(check).await
    }
}

/// What an operating-system predicate established about one action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsCheckOutcome {
    /// The expected effect is present.
    Passed,
    /// The expected effect is absent.
    Failed {
        /// Why the predicate concluded the effect is absent.
        reason: String,
    },
    /// OS state cannot decide; the vision verdict may.
    Inconclusive {
        /// Why the predicate could not decide.
        reason: String,
    },
}

/// A cheap, deterministic operating-system predicate for one action.
///
/// Implementations read focus, a toggle state, a field digest or a DOM
/// assertion. They never inject input or mutate the desktop.
#[async_trait]
pub trait OsCheck: Send + Sync {
    /// Evaluate `check` against current OS state.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the predicate cannot run at all, for
    /// example because a required permission is missing.
    async fn check(&self, check: &Check) -> Result<OsCheckOutcome, DesktopError>;
}

/// A shared [`OsCheck`] forwards to the value it shares.
///
/// Like the [`GroundingModel`] impl for `Arc`, this lets
/// `Arc<dyn OsCheck>` stand in for a concrete predicate. The impl adds no
/// state and no behavior: every check calls the inner value.
#[async_trait]
impl<T> OsCheck for Arc<T>
where
    T: OsCheck + ?Sized,
{
    async fn check(&self, check: &Check) -> Result<OsCheckOutcome, DesktopError> {
        (**self).check(check).await
    }
}

/// An [`OsCheck`] that never decides.
///
/// Use it when an action has no OS-observable postcondition; verification
/// then relies on the vision verdict alone.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoOsCheck;

#[async_trait]
impl OsCheck for NoOsCheck {
    async fn check(&self, _check: &Check) -> Result<OsCheckOutcome, DesktopError> {
        Ok(OsCheckOutcome::Inconclusive {
            reason: "no OS predicate is available".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::NormPoint;

    use super::{GroundingCandidate, NormRect};
    use crate::error::GroundingError;

    #[test]
    fn a_norm_rect_is_valid_only_inside_the_unit_square() {
        let full = NormRect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        assert!(full.is_valid());
        let inset = NormRect {
            x: 0.25,
            y: 0.5,
            width: 0.75,
            height: 0.5,
        };
        assert!(inset.is_valid());
        let empty = NormRect { width: 0.0, ..full };
        assert!(!empty.is_valid());
        let negative = NormRect { x: -0.1, ..full };
        assert!(!negative.is_valid());
        let too_wide = NormRect {
            x: 0.5,
            width: 0.75,
            ..full
        };
        assert!(!too_wide.is_valid());
        let not_a_number = NormRect {
            height: f64::NAN,
            ..full
        };
        assert!(!not_a_number.is_valid());
        let too_tall = NormRect {
            height: 1.5,
            ..full
        };
        assert!(!too_tall.is_valid());
    }

    #[test]
    fn candidate_validation_refuses_each_out_of_range_field(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let valid = GroundingCandidate {
            point: NormPoint { x: 0.5, y: 0.5 },
            bounds: Some(NormRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }),
            confidence: 0.5,
        };
        valid.validate()?;
        let bad_point = GroundingCandidate {
            point: NormPoint {
                x: f64::NAN,
                y: 0.5,
            },
            ..valid.clone()
        };
        assert!(matches!(
            bad_point.validate(),
            Err(GroundingError::InvalidPoint { .. })
        ));
        let bad_bounds = GroundingCandidate {
            bounds: Some(NormRect {
                x: 0.0,
                y: 0.0,
                width: 1.5,
                height: 1.0,
            }),
            ..valid.clone()
        };
        assert!(matches!(
            bad_bounds.validate(),
            Err(GroundingError::InvalidBounds { .. })
        ));
        let bad_confidence = GroundingCandidate {
            confidence: f64::INFINITY,
            ..valid
        };
        assert!(matches!(
            bad_confidence.validate(),
            Err(GroundingError::InvalidConfidence { .. })
        ));
        Ok(())
    }
}
