//! The grounding service: strict proposals and ordered verification.

use phoenix_desktop_types::{
    Check, GroundRequest, NormPoint, Observation, ObservationId, Rect, Verdict,
};
use serde::{Deserialize, Serialize};

use crate::crop::CropTransform;
use crate::error::GroundingError;
use crate::frame::crop_frame;
use crate::model::{GroundingCandidate, GroundingModel, OsCheck, OsCheckOutcome};

/// A validated target, bound to the observation it was located in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundedTarget {
    /// Identifier of the observation the model saw.
    pub observation_id: ObservationId,
    /// Located point in the observation's normalized capture space.
    pub point: NormPoint,
    /// Tight bounds in observation pixels, when the model reported them.
    pub bounds: Option<Rect>,
    /// Model confidence in `0.0..=1.0`.
    pub confidence: f64,
}

/// The grounding lane: one model surface and one OS predicate.
#[derive(Debug)]
pub struct GroundingService<M, O> {
    model: M,
    os_check: O,
}

impl<M, O> GroundingService<M, O>
where
    M: GroundingModel,
    O: OsCheck,
{
    /// Create a service from a model surface and an OS predicate.
    #[must_use]
    pub fn new(model: M, os_check: O) -> Self {
        Self { model, os_check }
    }

    /// Locate exactly one target for `request` inside `observation`.
    ///
    /// The request's region of interest is the crop the model sees: the
    /// observation frame is cropped to it before the call, so the model never
    /// receives pixels outside the region of interest, and a frame that
    /// cannot be cropped exactly is refused rather than sent whole. The
    /// returned point is mapped back into the observation's normalized
    /// capture space, and the result carries the ID of the observation it is
    /// bound to. A model answer with zero or several candidates, or with a
    /// point, box or confidence outside its domain, is refused - never
    /// clamped.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::InvalidCrop`] when the region of interest
    /// does not fit the observation, [`GroundingError::InvalidFrame`] when a
    /// present frame cannot be cropped to it, [`GroundingError::Model`] when
    /// the model call fails, [`GroundingError::NoMatch`] or
    /// [`GroundingError::Ambiguous`] when the answer is not unique, and the
    /// `Invalid*` variants when a candidate value is outside its domain.
    pub async fn ground(
        &self,
        observation: &Observation,
        request: &GroundRequest,
    ) -> Result<GroundedTarget, GroundingError> {
        let crop = CropTransform::new(observation.bounds, request.roi)?;
        let frame = observation
            .frame
            .as_deref()
            .map(|frame| crop_frame(frame, crop))
            .transpose()?;
        let candidates = self.model.ground(request, frame.as_deref()).await?;
        let candidate = exactly_one(candidates, &request.query)?;
        candidate.validate()?;
        let point = crop.to_source(candidate.point)?;
        let bounds = candidate
            .bounds
            .map(|bounds| crop.bounds_to_source(bounds))
            .transpose()?;
        Ok(GroundedTarget {
            observation_id: observation.id,
            point,
            bounds,
            confidence: candidate.confidence,
        })
    }

    /// Verify one action's expected effect.
    ///
    /// The OS predicate runs first. When it passes or fails, that verdict is
    /// final and the model is not called. When it is inconclusive, the
    /// model's verdict is returned verbatim: `Uncertain` is never rewritten
    /// to `Failed`, and the model is called at most once.
    ///
    /// # Errors
    ///
    /// Returns [`GroundingError::Desktop`] when the OS predicate cannot run
    /// and [`GroundingError::Model`] when the fallback model call fails.
    pub async fn verify(&self, check: &Check) -> Result<Verdict, GroundingError> {
        match self.os_check.check(check).await? {
            OsCheckOutcome::Passed => Ok(Verdict::Passed),
            OsCheckOutcome::Failed { reason } => Ok(Verdict::Failed { reason }),
            OsCheckOutcome::Inconclusive { reason } => {
                tracing::debug!(
                    reason = %reason,
                    "OS predicate was inconclusive; asking the vision model"
                );
                self.model.verify(check).await.map_err(GroundingError::from)
            }
        }
    }
}

/// Require exactly one candidate.
fn exactly_one(
    mut candidates: Vec<GroundingCandidate>,
    query: &str,
) -> Result<GroundingCandidate, GroundingError> {
    let count = candidates.len();
    if count == 0 {
        return Err(GroundingError::NoMatch {
            query: query.to_owned(),
        });
    }
    if count > 1 {
        return Err(GroundingError::Ambiguous {
            query: query.to_owned(),
            count,
        });
    }
    candidates.pop().ok_or_else(|| GroundingError::NoMatch {
        query: query.to_owned(),
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use async_trait::async_trait;
    use phoenix_desktop_types::{
        Check, DesktopError, GroundRequest, ModelError, NormPoint, Observation, ObservationId,
        Rect, Verdict,
    };

    use crate::frame::test_support::sample_frame;
    use crate::model::{GroundingCandidate, GroundingModel, OsCheck, OsCheckOutcome};

    pub(crate) const ROI: Rect = Rect {
        x: 0,
        y: 100,
        width: 400,
        height: 200,
    };

    pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn observation(
        id: u64,
        bounds: Rect,
    ) -> Result<Observation, Box<dyn std::error::Error>> {
        Ok(Observation {
            id: ObservationId(id),
            at_ms: 0,
            monitors: Vec::new(),
            bounds,
            frame: Some(sample_frame(bounds)?),
            pointer: None,
            active_window: None,
        })
    }

    pub(crate) fn request() -> GroundRequest {
        GroundRequest {
            query: "the submit button".into(),
            roi: ROI,
        }
    }

    pub(crate) fn check(bounds: Rect) -> Result<Check, Box<dyn std::error::Error>> {
        Ok(Check {
            expected_effect: "the dialog closes".into(),
            stop_condition: None,
            before: observation(1, bounds)?,
            after: observation(2, bounds)?,
            roi: None,
        })
    }

    pub(crate) fn candidate() -> GroundingCandidate {
        GroundingCandidate {
            point: NormPoint { x: 0.5, y: 0.5 },
            bounds: None,
            confidence: 0.9,
        }
    }

    type GroundingResponses = Arc<Mutex<VecDeque<Result<Vec<GroundingCandidate>, ModelError>>>>;
    type VerificationResponses = Arc<Mutex<VecDeque<Result<Verdict, ModelError>>>>;
    type RecordedFrames = Arc<Mutex<Vec<Option<Vec<u8>>>>>;

    #[derive(Clone, Default)]
    pub(crate) struct ScriptedModel {
        ground_responses: GroundingResponses,
        verify_responses: VerificationResponses,
        ground_frames: RecordedFrames,
        ground_calls: Arc<AtomicUsize>,
        verify_calls: Arc<AtomicUsize>,
    }

    impl ScriptedModel {
        pub(crate) fn with_ground(
            self,
            response: Result<Vec<GroundingCandidate>, ModelError>,
        ) -> Self {
            lock(&self.ground_responses).push_back(response);
            self
        }

        pub(crate) fn with_verify(self, response: Result<Verdict, ModelError>) -> Self {
            lock(&self.verify_responses).push_back(response);
            self
        }

        pub(crate) fn ground_calls(&self) -> usize {
            self.ground_calls.load(Ordering::SeqCst)
        }

        pub(crate) fn verify_calls(&self) -> usize {
            self.verify_calls.load(Ordering::SeqCst)
        }

        /// Every frame the model was handed, in call order.
        pub(crate) fn ground_frames(&self) -> Vec<Option<Vec<u8>>> {
            lock(&self.ground_frames).clone()
        }
    }

    #[async_trait]
    impl GroundingModel for ScriptedModel {
        async fn ground(
            &self,
            _request: &GroundRequest,
            frame: Option<&[u8]>,
        ) -> Result<Vec<GroundingCandidate>, ModelError> {
            self.ground_calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.ground_frames).push(frame.map(<[u8]>::to_vec));
            lock(&self.ground_responses).pop_front().unwrap_or_else(|| {
                Err(ModelError::Unavailable(
                    "no scripted grounding response".into(),
                ))
            })
        }

        async fn verify(&self, _check: &Check) -> Result<Verdict, ModelError> {
            self.verify_calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.verify_responses).pop_front().unwrap_or_else(|| {
                Err(ModelError::Unavailable(
                    "no scripted verification response".into(),
                ))
            })
        }
    }

    #[derive(Clone, Default)]
    pub(crate) struct ScriptedOsCheck {
        outcome: Arc<Mutex<Option<Result<OsCheckOutcome, DesktopError>>>>,
        calls: Arc<AtomicUsize>,
    }

    impl ScriptedOsCheck {
        pub(crate) fn returning(self, outcome: OsCheckOutcome) -> Self {
            *lock(&self.outcome) = Some(Ok(outcome));
            self
        }

        pub(crate) fn failing(self, error: DesktopError) -> Self {
            *lock(&self.outcome) = Some(Err(error));
            self
        }

        pub(crate) fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl OsCheck for ScriptedOsCheck {
        async fn check(&self, _check: &Check) -> Result<OsCheckOutcome, DesktopError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.outcome)
                .take()
                .unwrap_or(Ok(OsCheckOutcome::Inconclusive {
                    reason: "no scripted OS outcome".into(),
                }))
        }
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{
        Check, DesktopError, GroundRequest, ModelError, NormPoint, ObservationId, Rect, Verdict,
    };

    use super::test_support::{
        candidate, check as check_for, observation, request, ScriptedModel, ScriptedOsCheck,
    };
    use super::GroundingService;
    use crate::crop::CropTransform;
    use crate::error::GroundingError;
    use crate::frame::test_support::{decode_frame, pixel, sample_frame};
    use crate::model::{GroundingCandidate, NoOsCheck, NormRect, OsCheckOutcome};

    const SOURCE: Rect = Rect {
        x: -100,
        y: 50,
        width: 1000,
        height: 500,
    };

    fn check() -> Result<Check, Box<dyn std::error::Error>> {
        check_for(SOURCE)
    }

    #[tokio::test]
    async fn a_unique_candidate_is_mapped_back_to_the_source_observation(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_ground(Ok(vec![candidate()]));
        let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
        let target = service.ground(&observation(7, SOURCE)?, &request()).await?;
        assert_eq!(target.observation_id, ObservationId(7));
        assert!((target.point.x - 0.300_5).abs() < 1e-12);
        assert!((target.point.y - 0.301).abs() < 1e-12);
        assert!((target.confidence - 0.9).abs() < f64::EPSILON);
        assert_eq!(target.bounds, None);
        assert_eq!(model.ground_calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn an_out_of_range_point_is_refused_without_clamping(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_ground(Ok(vec![GroundingCandidate {
            point: NormPoint { x: 1.25, y: -0.5 },
            bounds: None,
            confidence: 0.5,
        }]));
        let service = GroundingService::new(model, ScriptedOsCheck::default());
        let Err(error) = service.ground(&observation(1, SOURCE)?, &request()).await else {
            return Err("expected the out-of-range point to be refused".into());
        };
        assert!(
            matches!(error, GroundingError::InvalidPoint { x, y } if (x - 1.25).abs() < f64::EPSILON && (y + 0.5).abs() < f64::EPSILON),
            "expected InvalidPoint with the original values, got {error:?}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn an_out_of_range_confidence_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_ground(Ok(vec![GroundingCandidate {
            confidence: 1.5,
            ..candidate()
        }]));
        let service = GroundingService::new(model, ScriptedOsCheck::default());
        let Err(GroundingError::InvalidConfidence { confidence }) =
            service.ground(&observation(1, SOURCE)?, &request()).await
        else {
            return Err("expected an out-of-range confidence to be refused".into());
        };
        assert!((confidence - 1.5).abs() < f64::EPSILON);
        Ok(())
    }

    #[tokio::test]
    async fn zero_or_many_candidates_are_refused() -> Result<(), Box<dyn std::error::Error>> {
        let none = GroundingService::new(
            ScriptedModel::default().with_ground(Ok(Vec::new())),
            ScriptedOsCheck::default(),
        );
        let Err(GroundingError::NoMatch { query }) =
            none.ground(&observation(1, SOURCE)?, &request()).await
        else {
            return Err("expected an empty answer to be refused".into());
        };
        assert_eq!(query, "the submit button");

        let many = GroundingService::new(
            ScriptedModel::default().with_ground(Ok(vec![candidate(), candidate()])),
            ScriptedOsCheck::default(),
        );
        let Err(GroundingError::Ambiguous { count, .. }) =
            many.ground(&observation(1, SOURCE)?, &request()).await
        else {
            return Err("expected a multi-target answer to be refused".into());
        };
        assert_eq!(count, 2);
        Ok(())
    }

    #[tokio::test]
    async fn bounds_are_validated_and_mapped_to_source_pixels(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let inside = GroundingCandidate {
            bounds: Some(NormRect {
                x: 0.25,
                y: 0.25,
                width: 0.5,
                height: 0.5,
            }),
            ..candidate()
        };
        let service = GroundingService::new(
            ScriptedModel::default().with_ground(Ok(vec![inside])),
            ScriptedOsCheck::default(),
        );
        let target = service.ground(&observation(1, SOURCE)?, &request()).await?;
        assert_eq!(
            target.bounds,
            Some(Rect {
                x: 100,
                y: 150,
                width: 201,
                height: 101,
            })
        );

        let outside = GroundingCandidate {
            bounds: Some(NormRect {
                x: 0.5,
                y: 0.0,
                width: 0.75,
                height: 0.5,
            }),
            ..candidate()
        };
        let service = GroundingService::new(
            ScriptedModel::default().with_ground(Ok(vec![outside])),
            ScriptedOsCheck::default(),
        );
        let Err(GroundingError::InvalidBounds { width, .. }) =
            service.ground(&observation(1, SOURCE)?, &request()).await
        else {
            return Err("expected an out-of-range box to be refused".into());
        };
        assert!((width - 0.75).abs() < f64::EPSILON);
        Ok(())
    }

    #[tokio::test]
    async fn the_model_is_not_called_when_the_crop_is_invalid(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_ground(Ok(vec![candidate()]));
        let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
        let outside = GroundRequest {
            query: "the submit button".into(),
            roi: Rect {
                x: -200,
                y: 0,
                width: 100,
                height: 100,
            },
        };
        let Err(GroundingError::InvalidCrop { .. }) =
            service.ground(&observation(1, SOURCE)?, &outside).await
        else {
            return Err("expected a crop outside the observation to be refused".into());
        };
        assert_eq!(model.ground_calls(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_decisive_os_predicate_is_final_and_skips_the_model(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_verify(Ok(Verdict::Failed {
            reason: "model disagrees".into(),
        }));
        let os = ScriptedOsCheck::default().returning(OsCheckOutcome::Passed);
        let service = GroundingService::new(model.clone(), os.clone());
        assert_eq!(service.verify(&check()?).await?, Verdict::Passed);
        assert_eq!(model.verify_calls(), 0);
        assert_eq!(os.calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn a_failed_os_predicate_is_final() -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_verify(Ok(Verdict::Passed));
        let os = ScriptedOsCheck::default().returning(OsCheckOutcome::Failed {
            reason: "the toggle is still off".into(),
        });
        let service = GroundingService::new(model.clone(), os);
        assert_eq!(
            service.verify(&check()?).await?,
            Verdict::Failed {
                reason: "the toggle is still off".into()
            }
        );
        assert_eq!(model.verify_calls(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn an_inconclusive_os_predicate_returns_the_model_verdict_verbatim(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default()
            .with_verify(Ok(Verdict::Uncertain {
                reason: "the frame is blurry".into(),
            }))
            .with_verify(Ok(Verdict::Passed));
        let os = ScriptedOsCheck::default().returning(OsCheckOutcome::Inconclusive {
            reason: "no readable state".into(),
        });
        let service = GroundingService::new(model.clone(), os);
        assert_eq!(
            service.verify(&check()?).await?,
            Verdict::Uncertain {
                reason: "the frame is blurry".into()
            }
        );
        assert_eq!(model.verify_calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn the_default_os_check_falls_through_to_the_model(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_verify(Ok(Verdict::Passed));
        let service = GroundingService::new(model.clone(), NoOsCheck);
        assert_eq!(service.verify(&check()?).await?, Verdict::Passed);
        assert_eq!(model.verify_calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn an_os_check_error_is_propagated() -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default();
        let os = ScriptedOsCheck::default().failing(DesktopError::PermissionDenied(
            "no accessibility access".into(),
        ));
        let service = GroundingService::new(model.clone(), os);
        let Err(GroundingError::Desktop(DesktopError::PermissionDenied(message))) =
            service.verify(&check()?).await
        else {
            return Err("expected the OS error to be propagated".into());
        };
        assert_eq!(message, "no accessibility access");
        assert_eq!(model.verify_calls(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn a_model_error_is_propagated_when_the_os_predicate_cannot_decide(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default()
            .with_verify(Err(ModelError::Unavailable("provider offline".into())));
        let os = ScriptedOsCheck::default().returning(OsCheckOutcome::Inconclusive {
            reason: "no readable state".into(),
        });
        let service = GroundingService::new(model, os);
        let Err(GroundingError::Model(ModelError::Unavailable(message))) =
            service.verify(&check()?).await
        else {
            return Err("expected the model error to be propagated".into());
        };
        assert_eq!(message, "provider offline");
        Ok(())
    }

    #[tokio::test]
    async fn the_model_receives_only_the_roi_crop_and_the_point_maps_back(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let source = Rect {
            x: -3,
            y: 7,
            width: 5,
            height: 4,
        };
        let roi = Rect {
            x: -1,
            y: 8,
            width: 3,
            height: 2,
        };
        let point = NormPoint { x: 0.25, y: 0.75 };
        let model = ScriptedModel::default().with_ground(Ok(vec![GroundingCandidate {
            point,
            bounds: None,
            confidence: 0.5,
        }]));
        let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
        let request = GroundRequest {
            query: "the target".into(),
            roi,
        };
        let target = service.ground(&observation(3, source)?, &request).await?;

        let recorded = model.ground_frames();
        let received = recorded
            .first()
            .and_then(|frame| frame.as_deref())
            .ok_or("the model must receive the cropped frame")?;
        let decoded = decode_frame(received).ok_or("the crop must decode as a BMP")?;
        assert_eq!((decoded.width, decoded.height), (roi.width, roi.height));
        for y in 0..roi.height {
            for x in 0..roi.width {
                // The ROI starts two pixels right and one pixel down in the source.
                assert_eq!(decoded.pixel(x, y), Some(pixel(2 + x, 1 + y)));
            }
        }
        let expected = CropTransform::new(source, roi)?.to_source(point)?;
        assert!((target.point.x - expected.x).abs() < 1e-12);
        assert!((target.point.y - expected.y).abs() < 1e-12);
        Ok(())
    }

    #[tokio::test]
    async fn a_full_frame_roi_passes_the_frame_through_unchanged(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let bounds = Rect {
            x: -3,
            y: 7,
            width: 5,
            height: 4,
        };
        // Not a BMP: a whole-frame ROI is never parsed or re-encoded.
        let frame = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        let model = ScriptedModel::default().with_ground(Ok(vec![candidate()]));
        let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
        let request = GroundRequest {
            query: "the target".into(),
            roi: bounds,
        };
        let mut captured = observation(3, bounds)?;
        captured.frame = Some(frame.clone());
        service.ground(&captured, &request).await?;
        assert_eq!(model.ground_frames(), vec![Some(frame)]);
        Ok(())
    }

    #[tokio::test]
    async fn an_absent_frame_is_passed_as_none() -> Result<(), Box<dyn std::error::Error>> {
        let model = ScriptedModel::default().with_ground(Ok(vec![candidate()]));
        let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
        let mut captured = observation(3, SOURCE)?;
        captured.frame = None;
        service.ground(&captured, &request()).await?;
        assert_eq!(model.ground_frames(), vec![None]);
        Ok(())
    }

    #[tokio::test]
    async fn an_uncropable_frame_is_refused_without_calling_the_model(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let smaller = Rect {
            width: 10,
            height: 10,
            ..SOURCE
        };
        let cases = [
            ("not a BMP", vec![0u8, 0, 0, 0]),
            ("wrong dimensions", sample_frame(smaller)?),
        ];
        for (case, frame) in cases {
            let model = ScriptedModel::default().with_ground(Ok(vec![candidate()]));
            let service = GroundingService::new(model.clone(), ScriptedOsCheck::default());
            let mut captured = observation(1, SOURCE)?;
            captured.frame = Some(frame);
            let Err(GroundingError::InvalidFrame { .. }) =
                service.ground(&captured, &request()).await
            else {
                return Err(format!("case `{case}` was not refused as an invalid frame").into());
            };
            assert_eq!(
                model.ground_calls(),
                0,
                "case `{case}` must not call the model"
            );
        }
        Ok(())
    }
}
