use serde::{Deserialize, Serialize};

use crate::policy::AcceptMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PrecisionSignals {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_overrode: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_later_by_human: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub safety_relevant_miss: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct ShadowAudit {
    #[serde(default)]
    pub decision_id: String,
    #[serde(default)]
    pub rule_id: String,
    #[serde(default)]
    pub would_accept: bool,
    #[serde(default)]
    pub evaluated_at: i64,
    #[serde(default)]
    pub precision_signals: PrecisionSignals,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct RulePromotion {
    #[serde(default)]
    pub rule_id: String,
    #[serde(default)]
    pub observations: u64,
    #[serde(default)]
    pub would_accepts: u64,
    #[serde(default)]
    pub human_agreements: u64,
    #[serde(default)]
    pub human_overrides: u64,
    #[serde(default)]
    pub current_mode: AcceptMode,
    #[serde(default)]
    pub safety_relevant_misses: u64,
}

impl RulePromotion {
    pub fn precision_pct(&self) -> Option<u64> {
        let judged = self.human_agreements.checked_add(self.human_overrides)?;
        if judged == 0 {
            return None;
        }
        Some(self.human_agreements.saturating_mul(100) / judged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PromotionReadiness {
    #[default]
    InsufficientData,
    BelowPrecision,
    Ready,
    SafetyRelevantMiss,
}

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

    #[test]
    fn readiness_requires_the_observation_minimum() {
        assert_eq!(
            promotion_readiness(&promotion(9, 0, 9), 10, 50),
            PromotionReadiness::InsufficientData
        );
        assert_eq!(
            promotion_readiness(&promotion(9, 0, 9), 10, 100),
            PromotionReadiness::InsufficientData
        );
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
        assert_eq!(
            promotion_readiness(&promotion(0, 0, 200), 100, 1),
            PromotionReadiness::InsufficientData
        );
    }

    #[test]
    fn zero_precision_threshold_needs_no_agreement() {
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
