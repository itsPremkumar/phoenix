use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    pub predicted: f64,
    pub outcome: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub probability: f64,
    pub confidence: &'static str,
    pub basis: String,
    pub observations: i64,
}

impl Forecast {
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub brier: Option<f64>,
    pub calibration_error: Option<f64>,
    pub predictions: usize,
    pub resolved: usize,
    pub buckets: Vec<Bucket>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    pub from: f64,
    pub to: f64,
    pub count: usize,
    pub mean_predicted: f64,
    pub observed: f64,
}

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
        assert_eq!(calibration.brier, Some(0.25));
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
