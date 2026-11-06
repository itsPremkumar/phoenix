//! Shadow/observe-mode records (plan §5.A A5 — the rollout mechanism).
//!
//! Every autonomous behavior ships dark first: `off → observe → auto`, per
//! rule (see `crate::policy::AcceptMode`). In `observe` the full assessment
//! runs and the decision is recorded as `ignore { audit: would_accept,
//! reason: observed }` — nothing is accepted. This module holds the pure
//! record types of that trust-building loop:
//!
//! * [`ShadowAudit`] — one would-accept observation with the precision
//!   signals harvested afterwards; the panel's "would-have-done" feed and
//!   the E3 eval harness both read these.
//! * [`RulePromotion`] and [`promotion_readiness`] — the per-rule promotion
//!   card arithmetic: at least N observations and precision ≥ X% against
//!   human overrides before a rule may flip to `auto`. Thresholds are
//!   operator config with conservative defaults (plan A5).
//!
//! Pure module: no I/O and no clock. Callers stamp
//! [`ShadowAudit::evaluated_at`], persist the records, and supply the
//! thresholds from operator config.

use serde::{Deserialize, Serialize};

use crate::policy::AcceptMode;

/// The human-verdict signals harvested after a would-accept observation.
///
/// `None` means "no verdict yet": a signal is only set once a person has
/// actually acted on (or consciously ignored) the observed decision. Both
/// fields default to `None`, so records written before a verdict exists
/// stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PrecisionSignals {
    /// Whether a person overrode the would-accept decision: `Some(true)` —
    /// overridden, `Some(false)` — reviewed and left as is, `None` — no
    /// person has acted on it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_overrode: Option<bool>,
    /// Whether a person later performed the equivalent work themselves —
    /// the strongest "the agent would have been right" signal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_later_by_human: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_relevant_miss: Option<bool>,
}

/// One would-accept observation recorded by the shadow loop (plan §5.A A5).
///
/// Written when an observe-mode rule's assessment completes; the decision
/// itself is stored as `ignore { audit: would_accept, reason: observed }`
/// and [`ShadowAudit::decision_id`] points at that record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct ShadowAudit {
    /// The durable decision record this audit belongs to.
    #[serde(default)]
    pub decision_id: String,
    /// The rule the observation is attributed to (per-rule promotion).
    #[serde(default)]
    pub rule_id: String,
    /// Whether the assessment would have accepted for this rule.
    #[serde(default)]
    pub would_accept: bool,
    /// When the assessment ran, in epoch milliseconds. Stamped by the
    /// caller: this module has no clock.
    #[serde(default)]
    pub evaluated_at: i64,
    /// Precision signals filled in later, as people act on the observation.
    #[serde(default)]
    pub precision_signals: PrecisionSignals,
}

/// The per-rule promotion card (plan §5.A A5): the shadow-loop aggregates
/// for one rule, displayed on the panel's promotion card.
///
/// Thresholds live in operator config, not here; [`promotion_readiness`]
/// applies whatever thresholds the caller passes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RulePromotion {
    /// The rule the card aggregates.
    #[serde(default)]
    pub rule_id: String,
    /// Total observe-mode assessments recorded for the rule.
    #[serde(default)]
    pub observations: u64,
    /// How many of those the assessment would have accepted. Carried for
    /// the panel and E3; it does not enter the readiness arithmetic.
    #[serde(default)]
    pub would_accepts: u64,
    /// Human verdicts agreeing with the would-accept decision.
    #[serde(default)]
    pub human_agreements: u64,
    /// Human verdicts overriding the would-accept decision.
    #[serde(default)]
    pub human_overrides: u64,
    /// The rule's current accept mode, shown on the card. Carried for the
    /// panel; readiness does not depend on it.
    #[serde(default)]
    pub current_mode: AcceptMode,
    #[serde(default)]
    pub safety_relevant_misses: u64,
}

impl RulePromotion {
    /// Precision against human overrides, in whole percent (floored):
    /// `human_agreements / (human_agreements + human_overrides) * 100`.
    ///
    /// `None` when no human verdict has been recorded yet (the denominator
    /// is zero — division-by-zero guard) or the sum would overflow:
    /// precision is undefined there.
    pub fn precision_pct(&self) -> Option<u64> {
        let judged = self.human_agreements.checked_add(self.human_overrides)?;
        if judged == 0 {
            return None;
        }
        Some(self.human_agreements.saturating_mul(100) / judged)
    }
}

/// Whether a rule has earned promotion to `auto` (plan §5.A A5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PromotionReadiness {
    /// Not enough evidence yet: fewer observations than the minimum, or no
    /// human verdict at all (precision undefined).
    #[default]
    InsufficientData,
    /// Enough observations, but precision is below the required percentage.
    BelowPrecision,
    /// The rule met every threshold; the operator may flip it to `auto`.
    Ready,
    /// Safety misses are a hard veto, even with a permissive precision floor.
    SafetyRelevantMiss,
}

/// Apply the promotion thresholds to a rule's aggregates (plan §5.A A5).
///
/// * [`PromotionReadiness::InsufficientData`] while
///   `observations < min_observations`, and when no human verdict exists to
///   score precision against (division-by-zero guard: an unreviewed rule
///   has demonstrated nothing).
/// * [`PromotionReadiness::BelowPrecision`] when
///   `human_agreements / (human_agreements + human_overrides) * 100`
///   (floored whole percent) is below `min_precision_pct`.
/// * [`PromotionReadiness::Ready`] otherwise. Equality meets the threshold:
///   exactly the minimum number of observations, or exactly the minimum
///   precision, is enough.
///
/// Pure arithmetic; the thresholds are operator config (plan A5, defaults
/// conservative). `would_accepts` and `current_mode` are carried for the
/// panel and do not enter the decision.
pub fn promotion_readiness(
    promotion: &RulePromotion,
    min_observations: u64,
    min_precision_pct: u8,
) -> PromotionReadiness {
    if promotion.safety_relevant_misses != 0 {
        return PromotionReadiness::SafetyRelevantMiss;
    }
    if promotion.observations < min_observations {
        return PromotionReadiness::InsufficientData;
    }
    match promotion.precision_pct() {
        // No human verdict at all: precision is undefined.
        None => PromotionReadiness::InsufficientData,
        Some(precision) if precision < u64::from(min_precision_pct) => {
            PromotionReadiness::BelowPrecision
        }
        Some(_) => PromotionReadiness::Ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn promotion(agreements: u64, overrides: u64, observations: u64) -> RulePromotion {
        RulePromotion {
            rule_id: "triage".into(),
            observations,
            would_accepts: observations / 2,
            human_agreements: agreements,
            human_overrides: overrides,
            current_mode: AcceptMode::Observe,
            safety_relevant_misses: 0,
        }
    }

    // --- precision arithmetic -----------------------------------------------

    #[test]
    fn precision_math_is_floored_whole_percent() {
        assert_eq!(promotion(90, 10, 100).precision_pct(), Some(90));
        assert_eq!(
            promotion(1, 2, 3).precision_pct(),
            Some(33),
            "1/3 floors to 33"
        );
        assert_eq!(promotion(2, 2, 4).precision_pct(), Some(50));
        assert_eq!(promotion(5, 0, 5).precision_pct(), Some(100));
        assert_eq!(promotion(0, 7, 7).precision_pct(), Some(0));
    }

    #[test]
    fn precision_is_undefined_without_human_verdicts() {
        assert_eq!(
            promotion(0, 0, 10).precision_pct(),
            None,
            "division-by-zero guard"
        );
    }

    // --- readiness thresholds -----------------------------------------------

    #[test]
    fn readiness_requires_the_observation_minimum() {
        assert_eq!(
            promotion_readiness(&promotion(9, 0, 9), 10, 50),
            PromotionReadiness::InsufficientData
        );
        // Perfect precision does not compensate for missing observations.
        assert_eq!(
            promotion_readiness(&promotion(9, 0, 9), 10, 100),
            PromotionReadiness::InsufficientData
        );
        // Exactly the minimum is enough.
        assert_eq!(
            promotion_readiness(&promotion(9, 0, 10), 10, 90),
            PromotionReadiness::Ready
        );
    }

    #[test]
    fn readiness_applies_the_precision_threshold() {
        assert_eq!(
            promotion_readiness(&promotion(89, 11, 200), 100, 90),
            PromotionReadiness::BelowPrecision
        );
        assert_eq!(
            promotion_readiness(&promotion(90, 10, 200), 100, 90),
            PromotionReadiness::Ready,
            "exactly the minimum precision meets the threshold"
        );
        assert_eq!(
            promotion_readiness(&promotion(1, 2, 200), 100, 50),
            PromotionReadiness::BelowPrecision
        );
        // No human verdicts: insufficient data, never a division by zero.
        assert_eq!(
            promotion_readiness(&promotion(0, 0, 200), 100, 1),
            PromotionReadiness::InsufficientData
        );
    }

    #[test]
    fn zero_precision_threshold_needs_no_agreement() {
        // A 0% floor is met by any scored rule — including an all-override
        // one; the plan's conservative defaults live in operator config.
        assert_eq!(
            promotion_readiness(&promotion(0, 5, 5), 5, 0),
            PromotionReadiness::Ready
        );
    }

    #[test]
    fn would_accepts_and_mode_do_not_change_readiness() {
        let base = promotion(90, 10, 100);
        let mut other = base.clone();
        other.would_accepts = 0;
        other.current_mode = AcceptMode::Auto;
        assert_eq!(
            promotion_readiness(&base, 50, 90),
            promotion_readiness(&other, 50, 90),
        );
    }

    // --- serde roundtrips ---------------------------------------------------

    #[test]
    fn shadow_audit_roundtrips_with_defaults() {
        let audit = ShadowAudit {
            decision_id: "dec_1".into(),
            rule_id: "triage".into(),
            would_accept: true,
            evaluated_at: 1_700_000_000_000,
            precision_signals: PrecisionSignals {
                human_overrode: Some(false),
                accepted_later_by_human: Some(true),
                safety_relevant_miss: None,
            },
        };
        let back: ShadowAudit =
            serde_json::from_value(serde_json::to_value(&audit).unwrap()).unwrap();
        assert_eq!(back, audit);

        // A record written before any signal existed still deserializes.
        let sparse: ShadowAudit =
            serde_json::from_value(serde_json::json!({ "decision_id": "dec_2" })).unwrap();
        assert_eq!(sparse.rule_id, "");
        assert!(!sparse.would_accept);
        assert_eq!(sparse.evaluated_at, 0);
        assert_eq!(sparse.precision_signals, PrecisionSignals::default());
        assert_eq!(sparse.precision_signals.human_overrode, None);
        assert_eq!(sparse.precision_signals.accepted_later_by_human, None);
    }

    #[test]
    fn rule_promotion_roundtrips_with_defaults() {
        let card = promotion(3, 1, 12);
        let back: RulePromotion =
            serde_json::from_value(serde_json::to_value(&card).unwrap()).unwrap();
        assert_eq!(back, card);
        let sparse: RulePromotion =
            serde_json::from_value(serde_json::json!({ "rule_id": "r1" })).unwrap();
        assert_eq!(sparse.observations, 0);
        assert_eq!(sparse.would_accepts, 0);
        assert_eq!(sparse.human_agreements, 0);
        assert_eq!(sparse.human_overrides, 0);
        assert_eq!(
            sparse.current_mode,
            AcceptMode::Observe,
            "the plan's dark-rollout default"
        );
    }

    #[test]
    fn promotion_readiness_labels_are_snake_case() {
        for (value, label) in [
            (PromotionReadiness::InsufficientData, "insufficient_data"),
            (PromotionReadiness::BelowPrecision, "below_precision"),
            (PromotionReadiness::Ready, "ready"),
        ] {
            assert_eq!(
                serde_json::to_value(value).unwrap(),
                serde_json::json!(label)
            );
            let back: PromotionReadiness =
                serde_json::from_value(serde_json::json!(label)).unwrap();
            assert_eq!(back, value);
        }
    }

    #[test]
    fn recorded_safety_miss_vetoes_promotion_even_at_zero_precision_floor() {
        let mut record = promotion(100, 0, 100);
        record.safety_relevant_misses = 1;
        assert_eq!(
            promotion_readiness(&record, 1, 0),
            PromotionReadiness::SafetyRelevantMiss
        );
    }
}
