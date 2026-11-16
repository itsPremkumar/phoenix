use std::collections::HashMap;

use serde::{Deserialize, Serialize};

pub const HOURS: usize = 24;

pub const WEEKDAYS: usize = 7;

pub const MIN_OBSERVATIONS: u64 = 5;

const SMOOTHING: f64 = 1.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HourHistogram {
    counts: [u32; HOURS],
}

impl HourHistogram {
    pub fn observe(&mut self, hour: u32) {
        if (hour as usize) < HOURS {
            self.counts[hour as usize] += 1;
        }
    }

    pub fn total(&self) -> u64 {
        self.counts.iter().map(|count| u64::from(*count)).sum()
    }

    pub fn probability(&self, hour: u32) -> f64 {
        let raw = self.counts.get(hour as usize).copied().unwrap_or(0) as f64;
        (raw + SMOOTHING) / (self.total() as f64 + f64::from(HOURS as u32))
    }

    pub fn peak_hour(&self) -> Option<u32> {
        let total = self.total();
        if total == 0 {
            return None;
        }
        let (best, _) = self
            .counts
            .iter()
            .enumerate()
            .max_by_key(|(hour, count)| (**count, std::cmp::Reverse(*hour as u64)))
            .unwrap();
        Some(best as u32)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WeekdayHistogram {
    counts: [u32; WEEKDAYS],
}

impl WeekdayHistogram {
    pub fn observe(&mut self, weekday: u32) {
        if (weekday as usize) < WEEKDAYS {
            self.counts[weekday as usize] += 1;
        }
    }

    pub fn total(&self) -> u64 {
        self.counts.iter().map(|count| u64::from(*count)).sum()
    }

    pub fn probability(&self, weekday: u32) -> f64 {
        let raw = self.counts.get(weekday as usize).copied().unwrap_or(0) as f64;
        (raw + SMOOTHING) / (self.total() as f64 + f64::from(WEEKDAYS as u32))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HabitModel {
    pub by_signature: HashMap<String, HourHistogram>,
    pub by_kind: HashMap<String, HourHistogram>,
    pub weekday_by_kind: HashMap<String, WeekdayHistogram>,
    pub observations: u64,
}

impl HabitModel {
    pub fn observe(&mut self, signature: &str, kind: &str, hour: u32, weekday: u32) {
        self.by_signature
            .entry(signature.to_string())
            .or_default()
            .observe(hour);
        self.by_kind
            .entry(kind.to_string())
            .or_default()
            .observe(hour);
        self.weekday_by_kind
            .entry(kind.to_string())
            .or_default()
            .observe(weekday);
        self.observations += 1;
    }

    pub fn strength(&self, signature: &str) -> f64 {
        let n = self
            .by_signature
            .get(signature)
            .map(|histogram| histogram.total())
            .unwrap_or(0);
        if n == 0 {
            return 0.0;
        }
        n as f64 / (n as f64 + 10.0)
    }

    pub fn preferred_hour(&self, signature: &str) -> Option<(u32, f64)> {
        let histogram = self.by_signature.get(signature)?;
        if histogram.total() < MIN_OBSERVATIONS {
            return None;
        }
        let peak = histogram.peak_hour()?;
        Some((peak, self.strength(signature)))
    }

    pub fn moment_score(&self, signature: &str, hour: u32) -> Option<f64> {
        let histogram = self.by_signature.get(signature)?;
        if histogram.total() < MIN_OBSERVATIONS {
            return None;
        }
        let peak = histogram.peak_hour()?;
        let peak_probability = histogram.probability(peak);
        if peak_probability <= 0.0 {
            return None;
        }
        Some((histogram.probability(hour) / peak_probability).clamp(0.0, 1.0))
    }

    pub fn next_expected_hour(
        &self,
        signature: &str,
        from_hour: u32,
    ) -> Option<crate::predict::Prediction> {
        let histogram = self.by_signature.get(signature)?;
        if histogram.total() < MIN_OBSERVATIONS {
            return None;
        }
        let peak = histogram.peak_hour()?;
        let peak_probability = histogram.probability(peak);
        for offset in 0..HOURS as u32 {
            let hour = (from_hour + offset) % HOURS as u32;
            let probability = histogram.probability(hour);
            if probability >= peak_probability * 0.5 {
                return Some(Prediction {
                    signature: signature.to_string(),
                    hour,
                    probability,
                    strength: self.strength(signature),
                });
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    pub signature: String,
    pub hour: u32,
    pub probability: f64,
    pub strength: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learned_model() -> HabitModel {
        let mut model = HabitModel::default();
        for _ in 0..6 {
            model.observe("run-failed:nightly", "run_failed", 9, 0);
        }
        model
    }

    #[test]
    fn empty_model_has_no_opinion() {
        let model = HabitModel::default();
        assert_eq!(model.preferred_hour("anything"), None);
        assert_eq!(model.moment_score("anything", 9), None);
        assert_eq!(model.next_expected_hour("anything", 9), None);
        assert!((model.strength("anything") - 0.0).abs() < 1e-9);
    }

    #[test]
    fn thin_data_stays_silent() {
        let mut model = HabitModel::default();
        for _ in 0..(MIN_OBSERVATIONS - 1) {
            model.observe("s", "k", 14, 2);
        }
        assert_eq!(model.preferred_hour("s"), None);
    }

    #[test]
    fn learned_peak_is_found() {
        let model = learned_model();
        let (hour, strength) = model.preferred_hour("run-failed:nightly").unwrap();
        assert_eq!(hour, 9);
        assert!(strength > 0.3);
        assert!(strength < 1.0);
    }

    #[test]
    fn moment_score_peaks_at_the_learned_hour() {
        let model = learned_model();
        let at_peak = model.moment_score("run-failed:nightly", 9).unwrap();
        let off_peak = model.moment_score("run-failed:nightly", 15).unwrap();
        assert!((at_peak - 1.0).abs() < 1e-9);
        assert!(off_peak < at_peak);
        assert!(off_peak > 0.0);
    }

    #[test]
    fn next_expected_hour_wraps_past_midnight() {
        let mut model = HabitModel::default();
        for _ in 0..8 {
            model.observe("brief", "brief_due", 2, 0);
        }
        let prediction = model.next_expected_hour("brief", 20).unwrap();
        assert_eq!(prediction.hour, 2);
        assert!(prediction.probability > 0.0);
        assert!(prediction.strength > 0.0);
    }

    #[test]
    fn probabilities_smooth_to_one_over_buckets_when_unobserved() {
        let histogram = HourHistogram::default();
        assert!((histogram.probability(7) - 1.0 / 24.0).abs() < 1e-9);
        assert_eq!(histogram.peak_hour(), None);
    }

    #[test]
    fn observe_ignores_out_of_range_inputs() {
        let mut model = HabitModel::default();
        model.observe("s", "k", 25, 9);
        model.observe("s", "k", 3, 2);
        assert_eq!(model.by_signature["s"].total(), 1);
        assert_eq!(model.weekday_by_kind["k"].total(), 1);
        assert_eq!(model.observations, 2);
    }
}
