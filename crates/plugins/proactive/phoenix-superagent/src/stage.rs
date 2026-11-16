use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    PersonDelivery,
    PersonAnswer,
    PersonReview,
    PersonApproval,
    PersonBlocked,
    PersonFailed,
    #[default]
    WorkingQueued,
    Idle,
    Working,
}

impl Stage {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PersonDelivery => "person/delivery",
            Self::PersonAnswer => "person/answer",
            Self::PersonReview => "person/review",
            Self::PersonApproval => "person/approval",
            Self::PersonBlocked => "person/blocked",
            Self::PersonFailed => "person/failed",
            Self::WorkingQueued => "working/queued",
            Self::Idle => "idle",
            Self::Working => "working",
        }
    }

    pub fn is_waiting_for_person(&self) -> bool {
        matches!(
            self,
            Self::PersonDelivery
                | Self::PersonAnswer
                | Self::PersonReview
                | Self::PersonApproval
                | Self::PersonBlocked
                | Self::PersonFailed
        )
    }

    pub fn holds_worker_slot(&self) -> bool {
        matches!(self, Self::Working)
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    Completed,
    Merged,
    Closed,
    Dropped,
    Stopped,
    Cancelled,
}

impl Outcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Merged => "merged",
            Self::Closed => "closed",
            Self::Dropped => "dropped",
            Self::Stopped => "stopped",
            Self::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReportState {
    #[default]
    Progress,
    Waiting,
    Ready,
    Blocked,
    Failed,
    Dropped,
}

impl fmt::Display for ReportState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ReportState::Progress => "progress",
            ReportState::Waiting => "waiting",
            ReportState::Ready => "ready",
            ReportState::Blocked => "blocked",
            ReportState::Failed => "failed",
            ReportState::Dropped => "dropped",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentState {
    #[default]
    Pending,
    Running,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct TicketView {
    #[serde(default)]
    pub ended: Option<(String, Outcome)>,
    #[serde(default)]
    pub delivery_failed: bool,
    #[serde(default)]
    pub attention_open: bool,
    #[serde(default)]
    pub approval_pending: bool,
    #[serde(default)]
    pub latest_report: Option<ReportState>,
    #[serde(default)]
    pub human_message_since_report: bool,
    #[serde(default)]
    pub assignment_state: Option<AssignmentState>,
}

pub fn ticket_stage(t: &TicketView) -> Stage {
    if t.ended.is_some() {
        return Stage::Idle;
    }
    if t.delivery_failed {
        return Stage::PersonDelivery;
    }
    if t.attention_open {
        return Stage::PersonAnswer;
    }
    if t.latest_report == Some(ReportState::Ready) {
        return Stage::PersonReview;
    }
    if t.approval_pending {
        return Stage::PersonApproval;
    }
    if t.latest_report == Some(ReportState::Blocked) {
        return Stage::PersonBlocked;
    }
    if t.latest_report == Some(ReportState::Failed) {
        return Stage::PersonFailed;
    }
    if !matches!(t.assignment_state, Some(AssignmentState::Running)) {
        return match t.assignment_state {
            None | Some(AssignmentState::Pending) => Stage::WorkingQueued,
            Some(AssignmentState::Ended) => Stage::Idle,
            Some(AssignmentState::Running) => Stage::Working,
        };
    }
    match t.latest_report {
        Some(ReportState::Waiting) | Some(ReportState::Dropped) => Stage::Idle,
        _ => Stage::Working,
    }
}

pub fn can_retry(t: &TicketView) -> bool {
    if t.ended.is_some() {
        return false;
    }
    if t.delivery_failed {
        return true;
    }
    if t.assignment_state == Some(AssignmentState::Running) {
        return false;
    }
    if matches!(
        t.latest_report,
        Some(ReportState::Failed) | Some(ReportState::Dropped)
    ) {
        return true;
    }
    if t.human_message_since_report && t.latest_report.is_some() {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> TicketView {
        TicketView::default()
    }

    #[test]
    fn every_stage_row_is_reachable_and_pinned() {
        let cases: Vec<(&str, TicketView, Stage)> = vec![
            (
                "fresh_admitted_ticket_is_queued",
                view(),
                Stage::WorkingQueued,
            ),
            (
                "delivery_failed_row",
                TicketView {
                    delivery_failed: true,
                    ..view()
                },
                Stage::PersonDelivery,
            ),
            (
                "attention_open_row",
                TicketView {
                    attention_open: true,
                    ..view()
                },
                Stage::PersonAnswer,
            ),
            (
                "ready_report_row",
                TicketView {
                    latest_report: Some(ReportState::Ready),
                    ..view()
                },
                Stage::PersonReview,
            ),
            (
                "approval_pending_row",
                TicketView {
                    approval_pending: true,
                    ..view()
                },
                Stage::PersonApproval,
            ),
            (
                "blocked_report_row",
                TicketView {
                    latest_report: Some(ReportState::Blocked),
                    ..view()
                },
                Stage::PersonBlocked,
            ),
            (
                "failed_report_row",
                TicketView {
                    latest_report: Some(ReportState::Failed),
                    ..view()
                },
                Stage::PersonFailed,
            ),
            (
                "pending_assignment_is_queued",
                TicketView {
                    assignment_state: Some(AssignmentState::Pending),
                    ..view()
                },
                Stage::WorkingQueued,
            ),
            (
                "ended_assignment_without_report_is_idle",
                TicketView {
                    assignment_state: Some(AssignmentState::Ended),
                    ..view()
                },
                Stage::Idle,
            ),
            (
                "running_with_waiting_report_is_idle",
                TicketView {
                    assignment_state: Some(AssignmentState::Running),
                    latest_report: Some(ReportState::Waiting),
                    ..view()
                },
                Stage::Idle,
            ),
            (
                "running_with_dropped_report_is_idle",
                TicketView {
                    assignment_state: Some(AssignmentState::Running),
                    latest_report: Some(ReportState::Dropped),
                    ..view()
                },
                Stage::Idle,
            ),
            (
                "running_with_progress_report_is_working",
                TicketView {
                    assignment_state: Some(AssignmentState::Running),
                    latest_report: Some(ReportState::Progress),
                    ..view()
                },
                Stage::Working,
            ),
            (
                "running_without_report_is_working",
                TicketView {
                    assignment_state: Some(AssignmentState::Running),
                    ..view()
                },
                Stage::Working,
            ),
            (
                "ended_ticket_leaves_the_stage_machine",
                TicketView {
                    ended: Some(("pr:42 merged".into(), Outcome::Merged)),
                    assignment_state: Some(AssignmentState::Running),
                    latest_report: Some(ReportState::Progress),
                    ..view()
                },
                Stage::Idle,
            ),
        ];

        for (name, ticket, expected) in cases {
            assert_eq!(ticket_stage(&ticket), expected, "case `{name}` diverged");
        }
    }

    #[test]
    fn first_match_wins_in_plan_order() {
        let ended = TicketView {
            ended: Some(("superseded".into(), Outcome::Cancelled)),
            delivery_failed: true,
            attention_open: true,
            approval_pending: true,
            latest_report: Some(ReportState::Failed),
            ..view()
        };
        assert_eq!(ticket_stage(&ended), Stage::Idle);

        assert_eq!(
            ticket_stage(&TicketView {
                delivery_failed: true,
                attention_open: true,
                ..view()
            }),
            Stage::PersonDelivery
        );

        assert_eq!(
            ticket_stage(&TicketView {
                attention_open: true,
                latest_report: Some(ReportState::Ready),
                ..view()
            }),
            Stage::PersonAnswer
        );

        assert_eq!(
            ticket_stage(&TicketView {
                approval_pending: true,
                latest_report: Some(ReportState::Ready),
                ..view()
            }),
            Stage::PersonReview
        );

        assert_eq!(
            ticket_stage(&TicketView {
                approval_pending: true,
                latest_report: Some(ReportState::Blocked),
                ..view()
            }),
            Stage::PersonApproval
        );

        assert_eq!(
            ticket_stage(&TicketView {
                latest_report: Some(ReportState::Failed),
                ..view()
            }),
            Stage::PersonFailed
        );
        assert_eq!(
            ticket_stage(&TicketView {
                latest_report: Some(ReportState::Blocked),
                assignment_state: Some(AssignmentState::Pending),
                ..view()
            }),
            Stage::PersonBlocked
        );

        assert_eq!(
            ticket_stage(&TicketView {
                assignment_state: Some(AssignmentState::Pending),
                latest_report: Some(ReportState::Waiting),
                ..view()
            }),
            Stage::WorkingQueued,
            "a pending assignment is queued even with a stale waiting report"
        );
    }

    #[test]
    fn person_stages_are_marked_and_free_slots() {
        for stage in [
            Stage::PersonDelivery,
            Stage::PersonAnswer,
            Stage::PersonReview,
            Stage::PersonApproval,
            Stage::PersonBlocked,
            Stage::PersonFailed,
        ] {
            assert!(stage.is_waiting_for_person(), "{stage} is a person stage");
            assert!(
                !stage.holds_worker_slot(),
                "{stage} must not hold a slot (B5)"
            );
        }
        assert!(Stage::Working.holds_worker_slot());
        for stage in [Stage::WorkingQueued, Stage::Idle, Stage::Working] {
            assert!(
                !stage.is_waiting_for_person(),
                "{stage} is not a person stage"
            );
        }
        assert!(!Stage::Idle.holds_worker_slot());
        assert!(!Stage::WorkingQueued.holds_worker_slot());
    }

    #[test]
    fn stages_and_outcomes_render_plan_labels() {
        assert_eq!(Stage::PersonDelivery.to_string(), "person/delivery");
        assert_eq!(Stage::PersonAnswer.to_string(), "person/answer");
        assert_eq!(Stage::PersonReview.to_string(), "person/review");
        assert_eq!(Stage::PersonApproval.to_string(), "person/approval");
        assert_eq!(Stage::PersonBlocked.to_string(), "person/blocked");
        assert_eq!(Stage::PersonFailed.to_string(), "person/failed");
        assert_eq!(Stage::WorkingQueued.to_string(), "working/queued");
        assert_eq!(Stage::Idle.to_string(), "idle");
        assert_eq!(Stage::Working.to_string(), "working");
        for outcome in [
            Outcome::Completed,
            Outcome::Merged,
            Outcome::Closed,
            Outcome::Dropped,
            Outcome::Stopped,
            Outcome::Cancelled,
        ] {
            let back: Outcome =
                serde_json::from_value(serde_json::json!(outcome.to_string())).unwrap();
            assert_eq!(back, outcome);
        }
    }

    #[test]
    fn can_retry_follows_its_rows() {
        assert!(!can_retry(&TicketView {
            ended: Some(("merged".into(), Outcome::Merged)),
            delivery_failed: true,
            ..view()
        }));
        assert!(can_retry(&TicketView {
            delivery_failed: true,
            ..view()
        }));
        assert!(!can_retry(&TicketView {
            assignment_state: Some(AssignmentState::Running),
            ..view()
        }));
        assert!(can_retry(&TicketView {
            delivery_failed: true,
            assignment_state: Some(AssignmentState::Running),
            ..view()
        }));
        for report in [ReportState::Failed, ReportState::Dropped] {
            assert!(
                can_retry(&TicketView {
                    latest_report: Some(report),
                    assignment_state: Some(AssignmentState::Ended),
                    ..view()
                }),
                "{report} is retryable"
            );
        }
        for report in [
            ReportState::Blocked,
            ReportState::Ready,
            ReportState::Waiting,
        ] {
            assert!(
                can_retry(&TicketView {
                    latest_report: Some(report),
                    human_message_since_report: true,
                    assignment_state: Some(AssignmentState::Ended),
                    ..view()
                }),
                "a human message resumes a ticket that reported {report}"
            );
            assert!(
                !can_retry(&TicketView {
                    latest_report: Some(report),
                    human_message_since_report: false,
                    assignment_state: Some(AssignmentState::Ended),
                    ..view()
                }),
                "without a human message, {report} waits on its person"
            );
        }
        assert!(!can_retry(&view()), "a queued ticket is already on its way");
        assert!(
            !can_retry(&TicketView {
                attention_open: true,
                ..view()
            }),
            "an open question waits on the person, not a retry"
        );
        assert!(
            !can_retry(&TicketView {
                assignment_state: Some(AssignmentState::Running),
                latest_report: Some(ReportState::Progress),
                ..view()
            }),
            "a working ticket needs no retry"
        );
    }

    #[test]
    fn ticket_view_roundtrips_with_defaults() {
        let back: TicketView = serde_json::from_value(serde_json::json!({})).expect("empty view");
        assert_eq!(back, TicketView::default());
        assert_eq!(ticket_stage(&back), Stage::WorkingQueued);

        let full = TicketView {
            ended: Some(("closed by author".into(), Outcome::Closed)),
            delivery_failed: true,
            attention_open: true,
            approval_pending: true,
            latest_report: Some(ReportState::Waiting),
            human_message_since_report: true,
            assignment_state: Some(AssignmentState::Pending),
        };
        let json = serde_json::to_value(&full).unwrap();
        let back: TicketView = serde_json::from_value(json).unwrap();
        assert_eq!(back, full);
    }
}
