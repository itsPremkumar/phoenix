// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-orchestrator\src\rsi.rs
// original inline module name: tests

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
