//! Deterministic Priority Stage State Machine for Superagent Tickets.
//!
//! A ticket's stage is computed by evaluating rules from top to bottom; the first
//! matching condition determines the stage.

use serde::{Deserialize, Serialize};

/// The eight distinct operational stages of an authorized Ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStage {
    /// 1. Delivery of an input to the worker session failed and is retrying.
    DeliveryFailed,
    /// 2. Ticket is paused waiting for a human answer to a structured question.
    AwaitingAnswer,
    /// 3. Worker has completed its work and reported `ready`; awaiting human review.
    AwaitingReview,
    /// 4. Worker encountered an external blocker and reported `blocked`.
    Blocked,
    /// 5. Worker encountered an unrecoverable error and reported `failed`.
    Failed,
    /// 6. Ticket is admitted but waiting for an available concurrency worker slot.
    Queued,
    /// 7. Worker finished its turn and reported `waiting` for incoming triggers.
    Idle,
    /// 8. Worker session is actively executing commands and tools.
    Working,
}

impl TicketStage {
    /// Human-friendly display label used in the management web panel.
    pub fn display_label(&self) -> &'static str {
        match self {
            Self::DeliveryFailed => "Input Undelivered",
            Self::AwaitingAnswer => "Awaiting Answer",
            Self::AwaitingReview => "Awaiting Review",
            Self::Blocked => "Blocked",
            Self::Failed => "Failed",
            Self::Queued => "Queued",
            Self::Idle => "Waiting for Trigger",
            Self::Working => "Working",
        }
    }

    /// Indicates whether the stage is in the "Person" category (requires human action).
    pub fn is_waiting_for_person(&self) -> bool {
        matches!(
            self,
            Self::DeliveryFailed
                | Self::AwaitingAnswer
                | Self::AwaitingReview
                | Self::Blocked
                | Self::Failed
        )
    }

    /// Indicates whether the ticket is holding an active execution slot.
    pub fn holds_worker_slot(&self) -> bool {
        matches!(self, Self::Working)
    }
}

/// Report status emitted by an Assignment run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Ready,
    Waiting,
    Blocked,
    Failed,
    Working,
    Dropped,
}

/// Evaluates the priority stage for a ticket given its current state.
pub fn compute_ticket_stage(
    has_failed_delivery: bool,
    has_active_attention: bool,
    active_assignment_report: Option<ReportStatus>,
    is_assignment_active: bool,
) -> TicketStage {
    // 1. Highest priority: undelivered input
    if has_failed_delivery {
        return TicketStage::DeliveryFailed;
    }

    // 2. Awaiting human answer to an Attention question
    if has_active_attention {
        return TicketStage::AwaitingAnswer;
    }

    // 3 - 5. Assignment reported states
    if let Some(status) = active_assignment_report {
        match status {
            ReportStatus::Ready => return TicketStage::AwaitingReview,
            ReportStatus::Blocked => return TicketStage::Blocked,
            ReportStatus::Failed => return TicketStage::Failed,
            ReportStatus::Waiting => return TicketStage::Idle,
            ReportStatus::Dropped => return TicketStage::Idle,
            ReportStatus::Working => return TicketStage::Working,
        }
    }

    // 6. No active assignment: Queued
    if !is_assignment_active {
        return TicketStage::Queued;
    }

    // 7. Default active execution: Working
    TicketStage::Working
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stage_priority_resolution() {
        // Delivery failed trumps attention
        assert_eq!(
            compute_ticket_stage(true, true, Some(ReportStatus::Working), true),
            TicketStage::DeliveryFailed
        );

        // Attention trumps ready report
        assert_eq!(
            compute_ticket_stage(false, true, Some(ReportStatus::Ready), true),
            TicketStage::AwaitingAnswer
        );

        // Ready report gives AwaitingReview
        assert_eq!(
            compute_ticket_stage(false, false, Some(ReportStatus::Ready), true),
            TicketStage::AwaitingReview
        );

        // Blocked report gives Blocked
        assert_eq!(
            compute_ticket_stage(false, false, Some(ReportStatus::Blocked), true),
            TicketStage::Blocked
        );

        // Inactive assignment without report gives Queued
        assert_eq!(
            compute_ticket_stage(false, false, None, false),
            TicketStage::Queued
        );

        // Active assignment without report gives Working
        assert_eq!(
            compute_ticket_stage(false, false, None, true),
            TicketStage::Working
        );
    }
}
