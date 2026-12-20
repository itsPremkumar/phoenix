//! Grounding and verification types for the model roles.

use serde::{Deserialize, Serialize};

use crate::geometry::{NormPoint, Rect};
use crate::observation::Observation;

/// A request to locate something visible on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundRequest {
    /// What to find, in natural language.
    pub query: String,
    /// Region of interest in virtual-desktop pixels.
    pub roi: Rect,
}

/// The located target of a [`GroundRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundResult {
    /// Located point in normalized capture space.
    pub point: NormPoint,
    /// Tight bounds around the target, when the model reports them.
    pub bounds: Option<Rect>,
    /// Model confidence in `0.0..=1.0`; the caller decides the threshold.
    pub confidence: f64,
}

/// A before/after comparison used to verify one action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    /// What the action was expected to change.
    pub expected_effect: String,
    /// Optional condition that ends verification early.
    pub stop_condition: Option<String>,
    /// Observation captured before the action.
    pub before: Observation,
    /// Observation captured after the action.
    pub after: Observation,
    /// Optional region of interest in virtual-desktop pixels.
    pub roi: Option<Rect>,
}

/// The outcome of a [`Check`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Verdict {
    /// The expected effect was observed.
    Passed,
    /// The expected effect was not observed.
    Failed {
        /// Why verification failed.
        reason: String,
    },
    /// The evidence is inconclusive; the planner decides whether to retry.
    Uncertain {
        /// Why the result is inconclusive.
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::{Check, GroundRequest, GroundResult, Verdict};
    use crate::geometry::{NormPoint, Rect};
    use crate::observation::{Observation, ObservationId};

    fn sample_observation(id: u64) -> Observation {
        Observation {
            id: ObservationId(id),
            at_ms: id,
            monitors: vec![],
            bounds: Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            frame: None,
            pointer: None,
            active_window: None,
        }
    }

    #[test]
    fn grounding_types_round_trip_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let request = GroundRequest {
            query: "the submit button".into(),
            roi: Rect {
                x: 0,
                y: 0,
                width: 640,
                height: 480,
            },
        };
        let json = serde_json::to_string(&request)?;
        let back: GroundRequest = serde_json::from_str(&json)?;
        assert_eq!(back, request);

        let result = GroundResult {
            point: NormPoint { x: 0.5, y: 0.75 },
            bounds: Some(Rect {
                x: 10,
                y: 10,
                width: 100,
                height: 40,
            }),
            confidence: 0.87,
        };
        let json = serde_json::to_string(&result)?;
        let back: GroundResult = serde_json::from_str(&json)?;
        assert_eq!(back, result);
        Ok(())
    }

    #[test]
    fn a_check_round_trips_through_json() -> Result<(), Box<dyn std::error::Error>> {
        let check = Check {
            expected_effect: "the dialog closes".into(),
            stop_condition: Some("dialog gone".into()),
            before: sample_observation(1),
            after: sample_observation(2),
            roi: None,
        };
        let json = serde_json::to_string(&check)?;
        let back: Check = serde_json::from_str(&json)?;
        assert_eq!(back, check);
        Ok(())
    }

    #[test]
    fn every_verdict_round_trips_and_uncertain_keeps_its_reason(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let verdicts = [
            Verdict::Passed,
            Verdict::Failed {
                reason: "the dialog is still open".into(),
            },
            Verdict::Uncertain {
                reason: "the frame is blurry".into(),
            },
        ];
        for verdict in verdicts {
            let json = serde_json::to_string(&verdict)?;
            let back: Verdict = serde_json::from_str(&json)?;
            assert_eq!(back, verdict, "verdict `{json}` did not round-trip");
        }
        let uncertain = Verdict::Uncertain {
            reason: "the frame is blurry".into(),
        };
        let json = serde_json::to_string(&uncertain)?;
        assert!(json.contains("uncertain"));
        assert!(json.contains("the frame is blurry"));
        Ok(())
    }
}
