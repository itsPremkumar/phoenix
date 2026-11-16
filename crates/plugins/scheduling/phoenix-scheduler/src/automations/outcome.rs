use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum StructuredOutcome {
    Result {
        text: String,
    },
    NothingToReport {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
}

impl StructuredOutcome {
    pub fn result(text: impl Into<String>) -> Self {
        StructuredOutcome::Result { text: text.into() }
    }

    pub fn nothing_to_report() -> Self {
        StructuredOutcome::NothingToReport { text: None }
    }

    pub fn is_nothing_to_report(&self) -> bool {
        matches!(self, StructuredOutcome::NothingToReport { .. })
    }

    pub fn delivered_text(&self) -> Option<&str> {
        match self {
            StructuredOutcome::Result { text } => Some(text.as_str()),
            StructuredOutcome::NothingToReport { text } => text.as_deref(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryDisposition {
    Delivered,
    Suppressed,
    Failed,
    Cancelled,
}

impl DeliveryDisposition {
    pub fn dispatched_transport(&self) -> bool {
        matches!(
            self,
            DeliveryDisposition::Delivered | DeliveryDisposition::Failed
        )
    }

    pub fn reserved_delivery(&self) -> bool {
        self.dispatched_transport()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryDecision {
    pub disposition: DeliveryDisposition,
    pub text: Option<String>,
}

pub fn decide_delivery(
    outcome: &StructuredOutcome,
    failed: bool,
    cancelled: bool,
) -> DeliveryDecision {
    if failed {
        return DeliveryDecision {
            disposition: DeliveryDisposition::Failed,
            text: None,
        };
    }
    if cancelled {
        return DeliveryDecision {
            disposition: DeliveryDisposition::Cancelled,
            text: None,
        };
    }
    if outcome.is_nothing_to_report() {
        return DeliveryDecision {
            disposition: DeliveryDisposition::Suppressed,
            text: None,
        };
    }
    DeliveryDecision {
        disposition: DeliveryDisposition::Delivered,
        text: outcome.delivered_text().map(str::to_string),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_with_a_result_is_delivered() {
        let outcome = StructuredOutcome::result("three open commitments");
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Delivered);
        assert!(decision.disposition.dispatched_transport());
        assert!(decision.disposition.reserved_delivery());
        assert_eq!(decision.text.as_deref(), Some("three open commitments"));
    }

    #[test]
    fn a_run_with_nothing_to_report_is_suppressed() {
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Suppressed);
        assert!(
            !decision.disposition.dispatched_transport(),
            "a suppressed run must not dispatch a transport"
        );
        assert!(
            !decision.disposition.reserved_delivery(),
            "a suppressed run must not reserve a delivery, or a replay pushes a \
             notification the original occurrence deliberately did not"
        );
    }

    #[test]
    fn a_failed_run_is_never_suppressed() {
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, true, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Failed);
        assert!(
            decision.disposition.dispatched_transport(),
            "a failure must reach somebody"
        );
    }

    #[test]
    fn a_cancelled_run_is_not_suppressed() {
        let outcome = StructuredOutcome::nothing_to_report();
        let decision = decide_delivery(&outcome, false, true);
        assert_eq!(decision.disposition, DeliveryDisposition::Cancelled);
    }

    #[test]
    fn the_sentinel_is_a_value_and_not_a_phrase() {
        let outcome = StructuredOutcome::result("There is nothing to report today.");
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Delivered);
        assert!(decision.text.is_some());
    }

    #[test]
    fn a_suppressed_run_may_still_carry_the_contract_text() {
        let outcome = StructuredOutcome::NothingToReport {
            text: Some("No open commitments.".to_string()),
        };
        assert!(outcome.is_nothing_to_report());
        assert_eq!(outcome.delivered_text(), Some("No open commitments."));
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Suppressed);
        assert!(decision.text.is_none());
    }
}
