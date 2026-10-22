//! The nothing-to-report sentinel.
//!
//! A scheduled assistant that sends a message every morning whether or not anything
//! happened is a scheduled assistant people mute. The fix is not "be less chatty". It
//! is a **typed outcome**: a run that has nothing to say says so, in a form the
//! scheduler recognises, and the scheduler delivers nothing.
//!
//! Two properties make it work:
//!
//! * **The sentinel is a value, not a phrase.** The run returns a structured result
//!   whose outcome is `NothingToReport`. Nothing has to match a string, so a run that
//!   happens to contain the words "nothing to report" in its prose does not silence
//!   itself by accident.
//! * **The suppression is recorded with no delivery.** A suppressed run is not
//!   "delivered as empty". It is recorded as suppressed, and no transport is
//!   dispatched and no delivery is reserved — *even on replay*. A replayed occurrence
//!   must not push the notification that the original occurrence suppressed.

use serde::{Deserialize, Serialize};

/// The outcome of a structured run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum StructuredOutcome {
    /// The run produced a result.
    Result {
        /// The result text.
        text: String,
    },
    /// The run had nothing to report.
    NothingToReport {
        /// The text the contract asked for, when it declared one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
}

impl StructuredOutcome {
    /// A run that produced a result.
    pub fn result(text: impl Into<String>) -> Self {
        StructuredOutcome::Result { text: text.into() }
    }

    /// A run that had nothing to report.
    pub fn nothing_to_report() -> Self {
        StructuredOutcome::NothingToReport { text: None }
    }

    /// Whether the run had nothing to report.
    pub fn is_nothing_to_report(&self) -> bool {
        matches!(self, StructuredOutcome::NothingToReport { .. })
    }

    /// The text to deliver, if anything.
    pub fn delivered_text(&self) -> Option<&str> {
        match self {
            StructuredOutcome::Result { text } => Some(text.as_str()),
            StructuredOutcome::NothingToReport { text } => text.as_deref(),
        }
    }
}

/// How a completed run was delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryDisposition {
    /// The result was delivered to its destination.
    Delivered,
    /// The run had nothing to report, so nothing was delivered.
    ///
    /// This is a distinct outcome from "delivered as empty". The distinction matters
    /// on replay: a suppressed run must not reserve a delivery, or a replayed
    /// occurrence pushes a notification the original occurrence deliberately did not.
    Suppressed,
    /// The run failed. A failure is never suppressed: a broken job that says nothing
    /// is a job that looks healthy and is not.
    Failed,
    /// The run was cancelled.
    Cancelled,
}

impl DeliveryDisposition {
    /// Whether a transport was dispatched for this run.
    ///
    /// A failure is dispatched. A failure that nobody sees is a failure that looks like
    /// a healthy job, which is the exact failure mode the nothing-to-report sentinel
    /// exists to avoid.
    pub fn dispatched_transport(&self) -> bool {
        matches!(
            self,
            DeliveryDisposition::Delivered | DeliveryDisposition::Failed
        )
    }

    /// Whether a delivery slot was reserved.
    pub fn reserved_delivery(&self) -> bool {
        self.dispatched_transport()
    }
}

/// The delivery decision for a completed run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryDecision {
    /// How the run was delivered.
    pub disposition: DeliveryDisposition,
    /// The text that was delivered, if any.
    pub text: Option<String>,
}

/// Decide how a run is delivered.
///
/// The rule is short and absolute: a run that reported nothing is suppressed, and
/// nothing else suppresses a run. A failed run is delivered as a failure, because a
/// silent failure is the failure mode this whole design exists to prevent.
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
        // A silent failure is the failure mode this design exists to prevent.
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
        // A run whose prose happens to contain the words does not silence itself.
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
        // The text is available for the run history, but it is not delivered.
        let decision = decide_delivery(&outcome, false, false);
        assert_eq!(decision.disposition, DeliveryDisposition::Suppressed);
        assert!(decision.text.is_none());
    }
}
