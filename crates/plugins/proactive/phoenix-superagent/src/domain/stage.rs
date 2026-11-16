use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStage {
    DeliveryFailed,
    AwaitingAnswer,
    AwaitingReview,
    Blocked,
    Failed,
    Queued,
    Idle,
    Working,
}

impl TicketStage {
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

    pub fn holds_worker_slot(&self) -> bool {
        matches!(self, Self::Working)
    }
}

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

pub fn compute_ticket_stage(
    has_failed_delivery: bool,
    has_active_attention: bool,
    active_assignment_report: Option<ReportStatus>,
    is_assignment_active: bool,
) -> TicketStage {
    if has_failed_delivery {
        return TicketStage::DeliveryFailed;
    }

    if has_active_attention {
        return TicketStage::AwaitingAnswer;
    }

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

    if !is_assignment_active {
        return TicketStage::Queued;
    }

    TicketStage::Working
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stage_priority_resolution() {
        assert_eq!(
            compute_ticket_stage(true, true, Some(ReportStatus::Working), true),
            TicketStage::DeliveryFailed
        );

        assert_eq!(
            compute_ticket_stage(false, true, Some(ReportStatus::Ready), true),
            TicketStage::AwaitingAnswer
        );

        assert_eq!(
            compute_ticket_stage(false, false, Some(ReportStatus::Ready), true),
            TicketStage::AwaitingReview
        );

        assert_eq!(
            compute_ticket_stage(false, false, Some(ReportStatus::Blocked), true),
            TicketStage::Blocked
        );

        assert_eq!(
            compute_ticket_stage(false, false, None, false),
            TicketStage::Queued
        );

        assert_eq!(
            compute_ticket_stage(false, false, None, true),
            TicketStage::Working
        );
    }
}
