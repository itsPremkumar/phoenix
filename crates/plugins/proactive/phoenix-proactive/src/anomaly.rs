use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub const DEFAULT_Z_THRESHOLD: f64 = 3.0;

pub const DEFAULT_MIN_BASELINE: u64 = 20;

pub const DEFAULT_ALPHA: f64 = 0.2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ewma {
    alpha: f64,
    mean: f64,
    variance: f64,
    count: u64,
}

impl Ewma {
    pub fn new(alpha: f64) -> Self {
        Ewma {
            alpha: alpha.clamp(0.01, 1.0),
            mean: 0.0,
            variance: 0.0,
            count: 0,
        }
    }

    pub fn observe(&mut self, value: f64) {
        if self.count == 0 || !self.mean.is_finite() {
            self.mean = value;
            self.variance = 0.0;
        } else {
            let delta = value - self.mean;
            self.mean += self.alpha * delta;
            self.variance = (1.0 - self.alpha) * (self.variance + self.alpha * delta * delta);
        }
        self.count += 1;
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn mean(&self) -> f64 {
        self.mean
    }

    pub fn stddev(&self) -> f64 {
        self.variance.max(0.0).sqrt()
    }

    pub fn zscore(&self, value: f64) -> f64 {
        let sd = (self.stddev() + 0.05 * self.mean.abs()).max(1.0);
        if !sd.is_finite() {
            return 0.0;
        }
        (value - self.mean) / sd
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnomalyReport {
    pub metric: String,
    pub value: f64,
    pub baseline_mean: f64,
    pub baseline_stddev: f64,
    pub z: f64,
    pub raised_at: String,
}

#[derive(Debug, Clone)]
pub struct AnomalyDetector {
    baselines: HashMap<String, Ewma>,
    active: std::collections::HashSet<String>,
    z_threshold: f64,
    min_baseline: u64,
}

impl Default for AnomalyDetector {
    fn default() -> Self {
        AnomalyDetector::new(DEFAULT_Z_THRESHOLD, DEFAULT_MIN_BASELINE)
    }
}

impl AnomalyDetector {
    pub fn new(z_threshold: f64, min_baseline: u64) -> Self {
        AnomalyDetector {
            baselines: HashMap::new(),
            active: std::collections::HashSet::new(),
            z_threshold: z_threshold.clamp(1.5, 6.0),
            min_baseline,
        }
    }

    pub fn observe(&mut self, metric: &str, value: f64) -> Option<AnomalyReport> {
        let ewma = self
            .baselines
            .entry(metric.to_string())
            .or_insert_with(|| Ewma::new(DEFAULT_ALPHA));
        let ready = ewma.count() >= self.min_baseline;
        let z = if ready { ewma.zscore(value) } else { 0.0 };
        ewma.observe(value);
        if !ready {
            return None;
        }
        let alarm_threshold = self.z_threshold;
        let rearm_threshold = alarm_threshold * 0.6;
        if self.active.contains(metric) {
            if z < rearm_threshold {
                self.active.remove(metric);
            }
            return None;
        }
        if z >= alarm_threshold {
            self.active.insert(metric.to_string());
            return Some(AnomalyReport {
                metric: metric.to_string(),
                value,
                baseline_mean: ewma.mean(),
                baseline_stddev: ewma.stddev(),
                z,
                raised_at: chrono::Utc::now().to_rfc3339(),
            });
        }
        None
    }

    pub fn is_active(&self, metric: &str) -> bool {
        self.active.contains(metric)
    }

    pub fn baseline(&self, metric: &str) -> Option<(f64, u64)> {
        self.baselines
            .get(metric)
            .map(|ewma| (ewma.mean(), ewma.count()))
    }

    pub fn forget(&mut self, metric: &str) {
        self.baselines.remove(metric);
        self.active.remove(metric);
    }

    pub fn tracked(&self) -> usize {
        self.baselines.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_stream_never_alarms_and_has_no_zscore() {
        let mut detector = AnomalyDetector::new(3.0, 5);
        for _ in 0..30 {
            assert!(detector.observe("tokens_per_run", 100.0).is_none());
        }
        assert_eq!(detector.baseline("tokens_per_run").unwrap().0, 100.0);
    }

    #[test]
    fn a_step_change_alarms_once_on_the_crossing() {
        let mut detector = AnomalyDetector::new(3.0, 10);
        for _ in 0..20 {
            detector.observe("errors_per_hour", 1.0);
        }
        let alarm = detector.observe("errors_per_hour", 50.0);
        assert!(alarm.is_some());
        let report = alarm.unwrap();
        assert!(report.z >= 3.0);
        assert!(detector.is_active("errors_per_hour"));
        assert!(detector.observe("errors_per_hour", 60.0).is_none());
        assert!(detector.observe("errors_per_hour", 70.0).is_none());
    }

    #[test]
    fn re_arming_requires_settling() {
        let mut detector = AnomalyDetector::new(3.0, 10);
        for _ in 0..20 {
            detector.observe("m", 10.0);
        }
        assert!(detector.observe("m", 100.0).is_some());
        for _ in 0..30 {
            detector.observe("m", 10.0);
        }
        assert!(!detector.is_active("m"));
        assert!(detector.observe("m", 100.0).is_some());
    }

    #[test]
    fn min_baseline_defers_alarms() {
        let mut detector = AnomalyDetector::new(3.0, 20);
        for _ in 0..15 {
            detector.observe("m", 5.0);
        }
        assert!(detector.observe("m", 500.0).is_none());
        assert!(detector.baseline("m").unwrap().1 == 16);
    }

    #[test]
    fn forget_clears_everything() {
        let mut detector = AnomalyDetector::default();
        for _ in 0..25 {
            detector.observe("m", 1.0);
        }
        detector.forget("m");
        assert_eq!(detector.tracked(), 0);
        assert!(detector.baseline("m").is_none());
    }

    #[test]
    fn zscore_thresholds_are_clamped() {
        let detector = AnomalyDetector::new(50.0, 0);
        assert!((detector.z_threshold() - 6.0).abs() < 1e-9);
        let loose = AnomalyDetector::new(0.1, 0);
        assert!((loose.z_threshold() - 1.5).abs() < 1e-9);
    }

    impl AnomalyDetector {
        fn z_threshold(&self) -> f64 {
            self.z_threshold
        }
    }
}
