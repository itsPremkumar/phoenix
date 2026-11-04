//! The predictor: when does this usually happen, and when should the agent
//! speak about it?
//!
//! The predictor is deliberately boring: Laplace-smoothed hour-of-day and
//! weekday histograms per signature and per kind, no learned weights, no model
//! calls. It exists to answer three questions the policy gate and the brief
//! scheduler keep asking:
//!
//! * is *now* a good moment to deliver a card about `X`?
//! * when will `X` probably need attention next?
//! * which hour should the daily brief land on?
//!
//! Thin data yields no opinion (`None`), and an opinion always carries its
//! strength so callers can weigh it against rules.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Hours in a day, the histogram's bucket count.
pub const HOURS: usize = 24;

/// Weekdays in a week.
pub const WEEKDAYS: usize = 7;

/// How many observations of one key are needed before the predictor has an
/// opinion about it.
pub const MIN_OBSERVATIONS: u64 = 5;

/// The pseudo-count Laplace smoothing adds to every bucket.
const SMOOTHING: f64 = 1.0;

/// An hour-of-day histogram with Laplace smoothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct HourHistogram {
    counts: [u32; HOURS],
}

impl HourHistogram {
    /// Record one observation at `hour` (0..=23). Anything else is ignored.
    pub fn observe(&mut self, hour: u32) {
        if (hour as usize) < HOURS {
            self.counts[hour as usize] += 1;
        }
    }

    /// The raw observation total.
    pub fn total(&self) -> u64 {
        self.counts.iter().map(|count| u64::from(*count)).sum()
    }

    /// The Laplace-smoothed probability of hour `hour`.
    pub fn probability(&self, hour: u32) -> f64 {
        let raw = self
            .counts
            .get(hour as usize)
            .copied()
            .unwrap_or(0) as f64;
        (raw + SMOOTHING) / (self.total() as f64 + f64::from(HOURS as u32))
    }

    /// The hour with the most observations, ties broken by the earlier hour.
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

/// A weekday histogram, indexed Monday = 0 .. Sunday = 6 (chrono's numbering).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WeekdayHistogram {
    counts: [u32; WEEKDAYS],
}

impl WeekdayHistogram {
    /// Record one observation at `weekday` (chrono: Mon = 0 .. Sun = 6).
    pub fn observe(&mut self, weekday: u32) {
        if (weekday as usize) < WEEKDAYS {
            self.counts[weekday as usize] += 1;
        }
    }

    /// The raw observation total.
    pub fn total(&self) -> u64 {
        self.counts.iter().map(|count| u64::from(*count)).sum()
    }

    /// The Laplace-smoothed probability of `weekday`.
    pub fn probability(&self, weekday: u32) -> f64 {
        let raw = self
            .counts
            .get(weekday as usize)
            .copied()
            .unwrap_or(0) as f64;
        (raw + SMOOTHING) / (self.total() as f64 + f64::from(WEEKDAYS as u32))
    }
}

/// The learned temporal habits of an installation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HabitModel {
    /// Per-signature hour histograms: when this exact thing tends to happen.
    pub by_signature: HashMap<String, HourHistogram>,
    /// Per-kind hour histograms: when this kind of thing tends to happen.
    pub by_kind: HashMap<String, HourHistogram>,
    /// Per-kind weekday histograms.
    pub weekday_by_kind: HashMap<String, WeekdayHistogram>,
    /// Total observations folded in, across all keys.
    pub observations: u64,
}

impl HabitModel {
    /// Fold in one occurrence: which signature, which kind, at which local hour
    /// (0..=23) and weekday (chrono numbering). The engine passes local time so
    /// the model learns the user's day, not the server's.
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

    /// The strength of the predictor's opinion about a signature, 0..=1:
    /// n / (n + 10), so five observations are a third of an opinion and fifty
    /// are nearly a whole one.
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

    /// The hour this signature most often needs attention, with its strength,
    /// or `None` while the data is too thin to have an opinion.
    pub fn preferred_hour(&self, signature: &str) -> Option<(u32, f64)> {
        let histogram = self.by_signature.get(signature)?;
        if histogram.total() < MIN_OBSERVATIONS {
            return None;
        }
        let peak = histogram.peak_hour()?;
        Some((peak, self.strength(signature)))
    }

    /// How good `hour` is for delivering news about `signature`, 0..=1, relative
    /// to the signature's own best hour. `None` while the data is too thin.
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

    /// The next hour at or after `from_hour` (wrapping past midnight) at which
    /// this signature plausibly needs attention again: the first hour whose
    /// probability is at least half the signature's peak probability.
    ///
    /// Returns `None` while the data is too thin — the predictor stays out of
    /// the way until it has seen the rhythm at least `MIN_OBSERVATIONS` times.
    pub fn next_expected_hour(&self, signature: &str, from_hour: u32) -> Option<crate::predict::Prediction> {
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

/// One prediction the model is willing to stand behind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    /// The signature the prediction is about.
    pub signature: String,
    /// The predicted local hour, 0..=23.
    pub hour: u32,
    /// The smoothed probability of that hour.
    pub probability: f64,
    /// How much data stands behind the prediction, 0..=1.
    pub strength: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn learned_model() -> HabitModel {
        let mut model = HabitModel::default();
        // A signature that always shows up at 9 in the morning, six times.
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
        // The out-of-range hour contributed nothing; the in-range one did.
        assert_eq!(model.by_signature["s"].total(), 1);
        assert_eq!(model.weekday_by_kind["k"].total(), 1);
        assert_eq!(model.observations, 2);
    }
}
