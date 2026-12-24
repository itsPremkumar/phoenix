//! Deadline-window detector: a card whose deadline falls inside the window.

use chrono::{DateTime, NaiveDate, Utc};

use crate::board::BoardCard;
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Severity, Signal, SignalKind};

use super::BoardDetection;

/// The canonical `CardStatus::as_str` name of the done column.
const DONE_STATUS: &str = "done";

/// The condition prefix. The raw deadline text follows it in the signature so
/// a moved deadline is a new incident instead of deduping into the old one.
const DEADLINE_CONDITION: &str = "deadline";

/// Raise one [`SignalKind::DeadlineApproaching`] per open card whose deadline
/// is inside [`ProactiveConfig::board_deadline_hours`].
///
/// The window is inclusive: a deadline exactly at the edge signals. The raw
/// deadline text is part of the signature, so the same deadline keeps one
/// identity across ticks while a moved deadline becomes a new incident.
/// Overdue cards are raised to [`Severity::Urgent`]. A deadline is user text,
/// so one that parses as neither RFC 3339 nor `YYYY-MM-DD` is skipped with a
/// debug line rather than failing the tick.
pub fn detect(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal> {
    let window = chrono::Duration::hours(i64::from(config.board_deadline_hours));
    let mut signals = Vec::new();
    for card in cards {
        if card.status.as_str() == DONE_STATUS {
            continue;
        }
        let Some(raw) = card.deadline.as_deref() else {
            continue;
        };
        let Some(deadline) = parse_deadline(raw) else {
            tracing::debug!(
                card_id = %card.id,
                deadline = %raw,
                "board card deadline is not a timestamp; skipping the deadline-window check"
            );
            continue;
        };
        let remaining = deadline - now;
        if remaining > window {
            continue;
        }
        let overdue = remaining < chrono::Duration::zero();
        let summary = if overdue {
            format!("`{}` is overdue: deadline {} passed", card.title, raw)
        } else {
            format!(
                "`{}` is due in {}h (deadline {})",
                card.title,
                remaining.num_hours(),
                raw
            )
        };
        let mut signal = BoardDetection::new(
            card,
            format!("{DEADLINE_CONDITION}:{raw}"),
            SignalKind::DeadlineApproaching,
            summary,
        )
        .with_detail(format!(
            "board card {} has deadline {} ({})",
            card.id,
            raw,
            deadline.to_rfc3339()
        ))
        .with_evidence(EvidenceItem::new(
            "kanban",
            card.id.clone(),
            format!("deadline {} ({})", raw, deadline.to_rfc3339()),
            0.8,
        ))
        .into_signal();
        if overdue {
            signal = signal.with_severity(Severity::Urgent);
        }
        signals.push(signal);
    }
    signals
}

/// Parse a board deadline: RFC 3339 with its offset honored, or a bare date
/// treated as the end of that day (23:59:59 UTC).
pub(crate) fn parse_deadline(value: &str) -> Option<DateTime<Utc>> {
    let value = value.trim();
    if let Ok(timestamp) = DateTime::parse_from_rfc3339(value) {
        return Some(timestamp.with_timezone(&Utc));
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    let end_of_day = date.and_hms_opt(23, 59, 59)?;
    Some(DateTime::from_naive_utc_and_offset(end_of_day, Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardCard;
    use crate::policy::ProactiveConfig;
    use crate::signal::{Severity, SignalKind};
    use chrono::{DateTime, Duration, Utc};

    fn card(id: &str, status: &str, updated_at: DateTime<Utc>) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: "default".to_string(),
            title: format!("Card {id}"),
            status: status.to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: None,
            company_id: None,
            dependencies: Vec::new(),
            deadline: None,
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: updated_at.to_rfc3339(),
            updated_at: updated_at.to_rfc3339(),
        }
    }

    #[test]
    fn a_card_due_within_the_window_signals_with_its_deadline() {
        let now = Utc::now();
        let mut card = card("card-3", "in_progress", now);
        card.deadline = Some((now + chrono::Duration::hours(24)).to_rfc3339());
        let signals = detect(&[card], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::DeadlineApproaching);
        assert!(signals[0]
            .signature
            .starts_with("board:default:card-3:deadline:"));
    }

    #[test]
    fn date_only_deadlines_parse_at_end_of_day_and_done_cards_are_quiet() {
        let now = Utc::now();
        let mut card = card("card-4", "in_progress", now);
        card.deadline = Some(
            (now + chrono::Duration::days(1))
                .format("%Y-%m-%d")
                .to_string(),
        );
        assert_eq!(
            detect(&[card.clone()], &ProactiveConfig::default(), now).len(),
            1
        );
        card.status = "done".to_string();
        assert!(detect(&[card], &ProactiveConfig::default(), now).is_empty());
    }

    #[test]
    fn distant_and_unparseable_deadlines_are_quiet() {
        let now = Utc::now();
        let mut card = card("card-5", "in_progress", now);
        card.deadline = Some((now + chrono::Duration::days(10)).to_rfc3339());
        assert!(detect(&[card.clone()], &ProactiveConfig::default(), now).is_empty());
        card.deadline = Some("next sprint".into());
        assert!(detect(&[card], &ProactiveConfig::default(), now).is_empty());
    }

    #[test]
    fn a_deadline_exactly_at_the_window_boundary_signals_once() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let mut at_boundary = card("card-6", "in_progress", now);
        at_boundary.deadline =
            Some((now + Duration::hours(i64::from(config.board_deadline_hours))).to_rfc3339());
        assert_eq!(detect(&[at_boundary], &config, now).len(), 1);
    }

    #[test]
    fn the_signature_is_stable_across_ticks_and_moves_with_the_deadline() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let mut card = card("card-7", "in_progress", now);
        card.deadline = Some((now + Duration::hours(10)).to_rfc3339());
        let first = detect(std::slice::from_ref(&card), &config, now);
        let next_tick = detect(
            std::slice::from_ref(&card),
            &config,
            now + Duration::minutes(5),
        );
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].signature, next_tick[0].signature);
        card.deadline = Some((now + Duration::hours(12)).to_rfc3339());
        let moved = detect(&[card], &config, now);
        assert_eq!(moved.len(), 1);
        assert_ne!(first[0].signature, moved[0].signature);
    }

    #[test]
    fn an_overdue_deadline_is_urgent_while_a_future_one_stays_notable() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let mut soon = card("card-8", "in_progress", now);
        soon.deadline = Some((now + Duration::hours(2)).to_rfc3339());
        let signals = detect(&[soon], &config, now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].severity, Severity::Notable);
        let mut overdue = card("card-9", "in_progress", now);
        overdue.deadline = Some((now - Duration::hours(2)).to_rfc3339());
        let signals = detect(&[overdue], &config, now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].severity, Severity::Urgent);
    }

    #[test]
    fn rfc3339_offsets_are_honored() {
        let now = Utc::now();
        let mut card = card("card-11", "in_progress", now);
        // The same instant as now + 48h, written at +02:00. A parser that
        // dropped the offset would read it as now + 50h and miss the window.
        card.deadline = Some(
            (now + Duration::hours(50))
                .to_rfc3339()
                .replace("+00:00", "+02:00"),
        );
        assert_eq!(detect(&[card], &ProactiveConfig::default(), now).len(), 1);
    }

    #[test]
    fn a_card_without_a_deadline_is_quiet() {
        let now = Utc::now();
        assert!(detect(
            &[card("card-13", "in_progress", now)],
            &ProactiveConfig::default(),
            now
        )
        .is_empty());
    }

    #[test]
    fn the_signature_is_scoped_by_project_when_the_card_has_one() {
        let now = Utc::now();
        let mut scoped = card("card-12", "in_progress", now);
        scoped.project_id = Some("proj-a".to_string());
        scoped.deadline = Some((now + Duration::hours(3)).to_rfc3339());
        let signals = detect(&[scoped], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert!(signals[0]
            .signature
            .starts_with("board:proj-a:card-12:deadline:"));
    }
}
