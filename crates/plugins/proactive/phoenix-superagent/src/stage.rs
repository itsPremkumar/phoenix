//! Ticket stage machine for the superagent work engine
//! (plan §5.B B1 — ticket lifecycle, stages, and the artifact-close rule).
//!
//! The stage of a ticket is **computed**, never stored: [`ticket_stage`] walks
//! the plan's table from top to bottom and the first matching row wins:
//!
//! `person/delivery → person/answer → person/review → person/approval →
//! person/blocked | person/failed → working/queued → idle → working`.
//!
//! Outcomes (`completed | merged | closed | dropped | stopped | cancelled`)
//! are terminal facts carried by [`TicketView::ended`]; an ended ticket has
//! left the stage machine entirely.
//!
//! This module is pure: it takes a snapshot view ([`TicketView`]) of the
//! ticket's durable state and computes the derived stage and retry
//! eligibility. The `person/*` stages are the "needs-human first" feed of the
//! panel (plan §7); [`Stage::is_waiting_for_person`] selects them.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The operational stage of a ticket (plan §5.B B1, dsh-exact + A7).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// `person/delivery` — delivery of an input to the worker session failed
    /// and is retrying; a person may re-send or drop.
    PersonDelivery,
    /// `person/answer` — the worker asked a structured attention question and
    /// a person must answer before work continues (B6).
    PersonAnswer,
    /// `person/review` — the worker reported `ready`; a person must review
    /// the result.
    PersonReview,
    /// `person/approval` — a right flagged `requires_approval` (merge, deploy,
    /// spend) is waiting for a person's durable approval decision (A7).
    PersonApproval,
    /// `person/blocked` — the worker reported an external blocker (B6:
    /// drafts are `blocked`, never dressed as `ready`).
    PersonBlocked,
    /// `person/failed` — the worker reported an unrecoverable failure.
    PersonFailed,
    /// `working/queued` — admitted but waiting for an available worker slot
    /// (B4); the panel renders this in the executor load view.
    #[default]
    WorkingQueued,
    /// `idle` — the worker finished its turn and reported `waiting` for
    /// incoming triggers, or its assignment ended without an end report.
    Idle,
    /// `working` — the worker session is actively executing commands and tools.
    Working,
}

impl Stage {
    /// Stable snake_case-ish label matching the plan's stage names
    /// (`person/delivery`, `working/queued`, …) for records and the panel.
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

    /// Whether this stage is in the `person/*` category: a person must act
    /// before work continues. These stages head the panel's "needs-human
    /// first" feed and free the worker slot immediately (B5).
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

    /// Whether the stage holds a worker slot (B4). A slot is held from launch
    /// through the turn and background work; handoff to a person, a queued
    /// ticket, and an idle ticket hold no slot.
    pub fn holds_worker_slot(&self) -> bool {
        matches!(self, Self::Working)
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The terminal outcome of a ticket (plan §5.B B1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The ticket's artifacts closed as done (`ready` without a PR).
    #[default]
    Completed,
    /// A bound PR merged — the artifact-close rule's primary ending.
    Merged,
    /// A bound PR closed without merging.
    Closed,
    /// The ticket ended silently (plan: `dropped` ends silently unless a rule
    /// asks otherwise).
    Dropped,
    /// A person stopped the work (also the deny path of A7 approval).
    Stopped,
    /// The work was cancelled (e.g. superseded or withdrawn upstream).
    Cancelled,
}

impl Outcome {
    /// Stable snake_case label matching the plan's outcome names.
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

/// The taxonomy of structured worker reports (plan §5.B B6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReportState {
    /// Ordinary progress; stays internal, never pings a human.
    #[default]
    Progress,
    /// The worker finished its turn and waits for incoming triggers.
    Waiting,
    /// The work is done and ready for review.
    Ready,
    /// The worker hit an external blocker — a person stage.
    Blocked,
    /// The worker hit an unrecoverable failure — a person stage.
    Failed,
    /// The worker dropped the work silently.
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

/// The state of the ticket's current assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentState {
    /// An assignment exists but has not taken a worker slot yet.
    #[default]
    Pending,
    /// The worker session is live and holds a slot.
    Running,
    /// The assignment ended (the ticket may still be open awaiting artifact
    /// close, or awaiting its next assignment).
    Ended,
}

/// A snapshot view of a ticket's durable state — the input to
/// [`ticket_stage`] and [`can_retry`].
///
/// A pure view over the storage layer's records: no I/O happens here, callers
/// assemble it from `superagent_ticket` / `superagent_assignment` rows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct TicketView {
    /// Terminal state: `(reason, outcome)` once the ticket has ended (the
    /// artifact-close rule, B1). An ended ticket leaves the stage machine.
    #[serde(default)]
    pub ended: Option<(String, Outcome)>,
    /// Delivery of an input to the worker session failed (B1 row 1).
    #[serde(default)]
    pub delivery_failed: bool,
    /// A structured attention question is open and awaiting a person's answer
    /// (B6).
    #[serde(default)]
    pub attention_open: bool,
    /// Whether the ticket needs a person's approval decision for a flagged
    /// right (merge/deploy/spend, A7). Between the review and blocked rows in
    /// the plan's stage order.
    #[serde(default)]
    pub approval_pending: bool,
    /// The latest structured report from the worker (B6 taxonomy).
    #[serde(default)]
    pub latest_report: Option<ReportState>,
    /// A human message arrived on the ticket's thread after the latest report
    /// (B2 follow-up ownership). Drives resumability in [`can_retry`].
    #[serde(default)]
    pub human_message_since_report: bool,
    /// The state of the ticket's current assignment, if any.
    #[serde(default)]
    pub assignment_state: Option<AssignmentState>,
}

/// Compute a ticket's stage: first match wins, per the plan's B1 table.
///
/// Row order (plan §5.B B1, dsh-exact + A7):
///
/// 0. **Ended** — a terminal ticket has left the stage machine; its outcome
///    lives in [`TicketView::ended`]. The reported stage is [`Stage::Idle`]:
///    nothing is owed by a person and nothing is running. Consumers render
///    ended tickets by outcome, not stage.
/// 1. `delivery_failed` → [`Stage::PersonDelivery`].
/// 2. `attention_open` → [`Stage::PersonAnswer`].
/// 3. report `Ready` → [`Stage::PersonReview`] (before approval: a ready
///    result pending review wins over a pending approval, plan row order).
/// 4. `approval_pending` → [`Stage::PersonApproval`].
/// 5. report `Blocked` → [`Stage::PersonBlocked`]; report `Failed` →
///    [`Stage::PersonFailed`].
/// 6. assignment `None` or `Pending` → [`Stage::WorkingQueued`] (admitted,
///    waiting for a slot).
/// 7. assignment `Ended` → [`Stage::Idle`].
/// 8. assignment `Running`: report `Waiting` or `Dropped` → [`Stage::Idle`],
///    otherwise (`Progress` or no report yet) → [`Stage::Working`].
pub fn ticket_stage(t: &TicketView) -> Stage {
    // 0. A ticket that has ended no longer occupies an operational stage.
    if t.ended.is_some() {
        return Stage::Idle;
    }
    // 1. Undelivered input is the highest-priority person condition.
    if t.delivery_failed {
        return Stage::PersonDelivery;
    }
    // 2. An open attention question waits on a person's answer.
    if t.attention_open {
        return Stage::PersonAnswer;
    }
    // 3. A ready result waits on a person's review.
    if t.latest_report == Some(ReportState::Ready) {
        return Stage::PersonReview;
    }
    // 4. A pending approval decision waits on a person (A7).
    if t.approval_pending {
        return Stage::PersonApproval;
    }
    // 5. Worker-reported blocker and failure are person stages.
    if t.latest_report == Some(ReportState::Blocked) {
        return Stage::PersonBlocked;
    }
    if t.latest_report == Some(ReportState::Failed) {
        return Stage::PersonFailed;
    }
    // 6. No live assignment: queued for a slot (or waiting for its first one).
    if !matches!(t.assignment_state, Some(AssignmentState::Running)) {
        return match t.assignment_state {
            None | Some(AssignmentState::Pending) => Stage::WorkingQueued,
            Some(AssignmentState::Ended) => Stage::Idle,
            // Unreachable behind the guard above, but exhaustive: a running
            // assignment is simply working.
            Some(AssignmentState::Running) => Stage::Working,
        };
    }
    // 7./8. A running assignment: waiting-for-triggers (or a silently dropped
    // report) is idle; anything else — progress or no report yet — means the
    // worker is actively working. (Ready/Blocked/Failed reports were already
    // handled as person stages above.)
    match t.latest_report {
        Some(ReportState::Waiting) | Some(ReportState::Dropped) => Stage::Idle,
        _ => Stage::Working,
    }
}

/// Whether a retry (re-delivery or worker relaunch) is appropriate right now.
///
/// Rows, in order:
///
/// 1. An **ended** ticket is never retried — revival of an ended ticket is a
///    resumption under its kept mandate (A4/B2), a different mechanism.
/// 2. **Failed delivery** is always retryable (the input never reached the
///    worker; redelivery is idempotent by C5's inbox dedupe).
/// 3. A **running** worker is not retried (that would double-execute).
/// 4. A `Failed` or `Dropped` report may be relaunched (operator retry, plan
///    §7's `superagent_ticket_retry`).
/// 5. Any report followed by a **human message** means the person answered a
///    stalled ticket — resume with a new turn.
/// 6. Otherwise the ticket is either waiting on a person (no retry would help)
///    or already queued/working normally.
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

    /// An empty snapshot: an admitted ticket with no assignment yet.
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

    /// Ordering interactions: the first matching row must win over later rows.
    #[test]
    fn first_match_wins_in_plan_order() {
        // Ended beats everything, including a failed delivery on a live worker.
        let ended = TicketView {
            ended: Some(("superseded".into(), Outcome::Cancelled)),
            delivery_failed: true,
            attention_open: true,
            approval_pending: true,
            latest_report: Some(ReportState::Failed),
            ..view()
        };
        assert_eq!(ticket_stage(&ended), Stage::Idle);

        // Delivery beats attention.
        assert_eq!(
            ticket_stage(&TicketView {
                delivery_failed: true,
                attention_open: true,
                ..view()
            }),
            Stage::PersonDelivery
        );

        // Attention beats ready.
        assert_eq!(
            ticket_stage(&TicketView {
                attention_open: true,
                latest_report: Some(ReportState::Ready),
                ..view()
            }),
            Stage::PersonAnswer
        );

        // Review beats approval (plan order: person/review before person/approval).
        assert_eq!(
            ticket_stage(&TicketView {
                approval_pending: true,
                latest_report: Some(ReportState::Ready),
                ..view()
            }),
            Stage::PersonReview
        );

        // Approval beats blocked/failed (plan order: person/approval before
        // person/blocked|failed).
        assert_eq!(
            ticket_stage(&TicketView {
                approval_pending: true,
                latest_report: Some(ReportState::Blocked),
                ..view()
            }),
            Stage::PersonApproval
        );

        // A lone failed report is person/failed…
        assert_eq!(
            ticket_stage(&TicketView {
                latest_report: Some(ReportState::Failed),
                ..view()
            }),
            Stage::PersonFailed
        );
        // …and blocked beats queued (person rows precede working/queued).
        assert_eq!(
            ticket_stage(&TicketView {
                latest_report: Some(ReportState::Blocked),
                assignment_state: Some(AssignmentState::Pending),
                ..view()
            }),
            Stage::PersonBlocked
        );

        // Queued beats idle/working: a pending assignment is not yet running.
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
        // 1. Ended tickets are never retried (resumption is a different path).
        assert!(!can_retry(&TicketView {
            ended: Some(("merged".into(), Outcome::Merged)),
            delivery_failed: true,
            ..view()
        }));
        // 2. Failed delivery is always retryable.
        assert!(can_retry(&TicketView {
            delivery_failed: true,
            ..view()
        }));
        // 3. A running worker is not retried…
        assert!(!can_retry(&TicketView {
            assignment_state: Some(AssignmentState::Running),
            ..view()
        }));
        // …but redelivery is still safe mid-run (idempotent inbox, C5).
        assert!(can_retry(&TicketView {
            delivery_failed: true,
            assignment_state: Some(AssignmentState::Running),
            ..view()
        }));
        // 4. Failed and dropped reports may be relaunched.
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
        // 5. A human message after any report resumes the ticket.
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
        // 6. Otherwise no retry would help.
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

    /// Every serde field carries a default, so a snapshot stored before a
    /// field existed still deserializes.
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
