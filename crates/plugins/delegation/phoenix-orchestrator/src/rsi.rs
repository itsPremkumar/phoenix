//! The predictive RSI service: an advisory forecast with measured calibration.
//!
//! The service forecasts the outcome of the next run from what has happened so far, and
//! then *measures* whether its forecasts were any good. A forecast that is never checked
//! against an outcome is a guess with a decimal point.
//!
//! Three things are reported:
//!
//! * the **probability** the next run succeeds, from the observed wins and losses;
//! * the **Brier score**, the mean squared error of the forecasts that were made;
//! * the **calibration error**, how far the stated probabilities are from the observed
//!   frequencies, and the **coverage**: how many forecasts were made at all.
//!
//! The service is advisory. It never changes what a run does, and a forecast that has not
//! been checked against an outcome is reported as unproven rather than as good.

use serde::{Deserialize, Serialize};

/// One recorded forecast and the outcome that followed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    /// The probability that was stated.
    pub predicted: f64,
    /// Whether the run succeeded, once it was known.
    pub outcome: Option<bool>,
}

/// The forecast for the next run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    /// The probability that the next run succeeds, between zero and one.
    pub probability: f64,
    /// How much the forecast rests on: `none`, `thin` or `established`.
    pub confidence: &'static str,
    /// What the forecast was read from.
    pub basis: String,
    /// The number of observations behind the forecast.
    pub observations: i64,
}

impl Forecast {
    /// The probability that the next run succeeds.
    ///
    /// The estimate is the mean of a Beta posterior over the observed outcomes, with a
    /// prior of one win and one loss: with no observations at all it says one half rather
    /// than a confident zero or one.
    pub fn from_outcomes(wins: i64, losses: i64) -> Forecast {
        let wins = wins.max(0) as f64;
        let losses = losses.max(0) as f64;
        let observations = (wins + losses) as i64;
        let probability = (wins + 1.0) / (wins + losses + 2.0);
        let confidence = match observations {
            0 => "none",
            1..=4 => "thin",
            _ => "established",
        };
        Forecast {
            probability,
            confidence,
            basis: format!("{wins} win(s) and {losses} loss(es) so far"),
            observations,
        }
    }
}

/// How well the forecasts were.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    /// The mean squared error of the forecasts that were checked.
    pub brier: Option<f64>,
    /// How far the stated probabilities are from the observed frequencies.
    pub calibration_error: Option<f64>,
    /// How many forecasts were made.
    pub predictions: usize,
    /// How many of them were checked against an outcome.
    pub resolved: usize,
    /// The buckets the calibration was measured over.
    pub buckets: Vec<Bucket>,
}

/// One calibration bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    /// The lower edge of the bucket.
    pub from: f64,
    /// The upper edge of the bucket.
    pub to: f64,
    /// How many forecasts fell in the bucket.
    pub count: usize,
    /// The mean probability the bucket stated.
    pub mean_predicted: f64,
    /// The observed success rate of the bucket.
    pub observed: f64,
}

/// Measure the forecasts against the outcomes.
///
/// The Brier score is the mean squared error; the calibration error is the mean distance
/// between the probability a bucket stated and the rate it actually saw. A bucket with no
/// observations is not counted, and a service with no checked forecasts reports `null`
/// rather than a perfect score.
pub fn calibrate(predictions: &[Prediction]) -> Calibration {
    let resolved: Vec<&Prediction> = predictions
        .iter()
        .filter(|prediction| prediction.outcome.is_some())
        .collect();
    let predictions_count = predictions.len();
    if resolved.is_empty() {
        return Calibration {
            brier: None,
            calibration_error: None,
            predictions: predictions_count,
            resolved: 0,
            buckets: Vec::new(),
        };
    }
    let brier = resolved
        .iter()
        .map(|prediction| {
            let outcome = prediction.outcome.unwrap_or(false);
            (prediction.predicted - if outcome { 1.0 } else { 0.0 }).powi(2)
        })
        .sum::<f64>()
        / resolved.len() as f64;

    let mut buckets = Vec::new();
    let mut total_error = 0.0;
    let mut counted = 0usize;
    for index in 0..10 {
        let from = index as f64 / 10.0;
        let to = (index + 1) as f64 / 10.0;
        let in_bucket: Vec<&&Prediction> = resolved
            .iter()
            .filter(|prediction| {
                let value = prediction.predicted;
                if index == 9 {
                    value >= from && value <= to
                } else {
                    value >= from && value < to
                }
            })
            .collect();
        if in_bucket.is_empty() {
            continue;
        }
        let mean_predicted = in_bucket
            .iter()
            .map(|prediction| prediction.predicted)
            .sum::<f64>()
            / in_bucket.len() as f64;
        let observed = in_bucket
            .iter()
            .map(|prediction| {
                if prediction.outcome.unwrap_or(false) {
                    1.0
                } else {
                    0.0
                }
            })
            .sum::<f64>()
            / in_bucket.len() as f64;
        total_error += (mean_predicted - observed).abs();
        counted += 1;
        buckets.push(Bucket {
            from,
            to,
            count: in_bucket.len(),
            mean_predicted,
            observed,
        });
    }
    Calibration {
        brier: Some(brier),
        calibration_error: if counted == 0 {
            None
        } else {
            Some(total_error / counted as f64)
        },
        predictions: predictions_count,
        resolved: resolved.len(),
        buckets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forecast_without_observations_says_one_half() {
        let forecast = Forecast::from_outcomes(0, 0);
        assert_eq!(forecast.probability, 0.5);
        assert_eq!(forecast.confidence, "none");
    }

    #[test]
    fn a_forecast_follows_the_observed_outcomes() {
        let forecast = Forecast::from_outcomes(9, 1);
        assert!(forecast.probability > 0.7);
        assert_eq!(forecast.confidence, "established");
    }

    #[test]
    fn a_perfect_forecaster_has_a_zero_brier_score() {
        let calibration = calibrate(&[
            Prediction {
                predicted: 1.0,
                outcome: Some(true),
            },
            Prediction {
                predicted: 0.0,
                outcome: Some(false),
            },
        ]);
        assert_eq!(calibration.brier, Some(0.0));
        assert_eq!(calibration.resolved, 2);
    }

    #[test]
    fn a_forecaster_that_always_says_one_half_is_scored_by_the_brier_score() {
        let calibration = calibrate(&[
            Prediction {
                predicted: 0.5,
                outcome: Some(true),
            },
            Prediction {
                predicted: 0.5,
                outcome: Some(false),
            },
        ]);
        // The forecasts are wrong half the time, and the score says so.
        assert_eq!(calibration.brier, Some(0.25));
        // The bucket itself is honest: it stated 0.5 and saw 0.5.
        assert_eq!(calibration.buckets.len(), 1);
        assert_eq!(calibration.buckets[0].mean_predicted, 0.5);
        assert_eq!(calibration.buckets[0].observed, 0.5);
    }

    #[test]
    fn a_service_with_no_checked_forecast_reports_nothing_rather_than_a_perfect_score() {
        let calibration = calibrate(&[Prediction {
            predicted: 0.7,
            outcome: None,
        }]);
        assert_eq!(calibration.brier, None);
        assert_eq!(calibration.calibration_error, None);
        assert_eq!(calibration.predictions, 1);
    }
}
