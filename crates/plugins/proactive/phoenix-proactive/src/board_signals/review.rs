//! Review-aging detector: a card that has waited in review past the window.

use chrono::{DateTime, Utc};

use crate::board::BoardCard;
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Signal, SignalKind};

use super::BoardDetection;

/// The canonical `CardStatus::as_str` name of the review column.
const REVIEW_STATUS: &str = "review";

/// Raise one [`SignalKind::ReviewAging`] per card waiting in review for longer
/// than [`ProactiveConfig::board_review_hours`].
///
/// Only the `review` column is considered; every other column belongs to its
/// own detector. A card whose `updated_at` does not parse is skipped with a
/// warning - the age is unknown, so no aging claim can be made.
pub fn detect(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal> {
    let threshold = chrono::Duration::hours(i64::from(config.board_review_hours));
    let mut signals = Vec::new();
    for card in cards {
        if card.status.as_str() != REVIEW_STATUS {
            continue;
        }
        let Ok(updated_at) = DateTime::parse_from_rfc3339(&card.updated_at) else {
            tracing::warn!(
                card_id = %card.id,
                updated_at = %card.updated_at,
                "board card has no parseable updated_at; skipping the review-aging check"
            );
            continue;
        };
        let age = now.signed_duration_since(updated_at.with_timezone(&Utc));
        if age <= threshold {
            continue;
        }
        let reviewer = card.assignee.as_deref().unwrap_or("unassigned");
        let signal = BoardDetection::new(
            card,
            REVIEW_STATUS,
            SignalKind::ReviewAging,
            format!(
                "`{}` has been in review for {}h waiting on {}",
                card.title,
                age.num_hours(),
                reviewer
            ),
        )
        .with_detail(format!(
            "board card {} has not left review since {}",
            card.id, card.updated_at
        ))
        .with_evidence(EvidenceItem::new(
            "kanban",
            card.id.clone(),
            format!(
                "in review since {} (assignee: {})",
                card.updated_at, reviewer
            ),
            0.8,
        ))
        .into_signal();
        signals.push(signal);
    }
    signals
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
    fn a_card_stuck_in_review_past_the_threshold_signals_once_with_the_reviewer() {
        let now = Utc::now();
        let mut card = card("card-9", "review", now - chrono::Duration::hours(25));
        card.assignee = Some("reviewer-a".into());
        let signals = detect(&[card], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::ReviewAging);
        assert_eq!(signals[0].signature, "board:default:card-9:review");
        assert!(signals[0].summary.contains("reviewer-a"));
    }

    #[test]
    fn review_boundary_and_other_columns_are_quiet() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        assert!(detect(
            &[card("c1", "review", now - chrono::Duration::hours(24))],
            &config,
            now
        )
        .is_empty());
        assert!(detect(
            &[card(
                "c2",
                "in_progress",
                now - chrono::Duration::hours(100)
            )],
            &config,
            now
        )
        .is_empty());
    }

    #[test]
    fn review_evidence_names_the_assignee_and_the_severity_is_notable() {
        let now = Utc::now();
        let updated = now - Duration::hours(30);
        let mut card = card("card-11", "review", updated);
        card.assignee = Some("reviewer-b".to_string());
        let signals = detect(&[card], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        let signal = &signals[0];
        assert_eq!(signal.severity, Severity::Notable);
        assert_eq!(signal.context["condition"], "review");
        assert_eq!(signal.context["card_id"], "card-11");
        assert_eq!(signal.context["board_id"], "default");
        assert_eq!(signal.evidence.len(), 1);
        assert_eq!(signal.evidence[0].source, "kanban");
        assert_eq!(signal.evidence[0].reference, "card-11");
        assert_eq!(signal.evidence[0].weight, 0.8);
        assert_eq!(
            signal.evidence[0].note,
            format!(
                "in review since {} (assignee: reviewer-b)",
                updated.to_rfc3339()
            )
        );
    }

    #[test]
    fn the_signature_is_scoped_by_project_when_the_card_has_one() {
        let now = Utc::now();
        let mut scoped = card("card-10", "review", now - Duration::hours(30));
        scoped.project_id = Some("proj-a".to_string());
        let signals = detect(&[scoped], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].signature, "board:proj-a:card-10:review");
    }

    #[test]
    fn an_unparseable_updated_at_is_skipped_not_guessed() {
        let now = Utc::now();
        let mut broken = card("card-12", "review", now - Duration::hours(100));
        broken.updated_at = "not a timestamp".to_string();
        assert!(detect(&[broken], &ProactiveConfig::default(), now).is_empty());
    }
}
