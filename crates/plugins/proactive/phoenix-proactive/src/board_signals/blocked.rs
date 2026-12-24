//! Blocked-SLA detector: a card that has stayed blocked past the SLA.

use chrono::{DateTime, Utc};

use crate::board::BoardCard;
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Signal, SignalKind};

use super::BoardDetection;

/// The canonical `CardStatus::as_str` name of the blocked column.
const BLOCKED_STATUS: &str = "blocked";

/// Raise one [`SignalKind::BlockedSla`] per card blocked for longer than
/// [`ProactiveConfig::board_blocked_sla_hours`].
///
/// The age is measured from `updated_at`, which moves when the card enters
/// the blocked column, so the SLA covers the current block, not the card's
/// whole lifetime. A card exactly at the SLA is quiet, matching the stale and
/// review detectors. A card whose `updated_at` does not parse is skipped with
/// a warning - the age is unknown, so no SLA claim can be made.
pub fn detect(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal> {
    let threshold = chrono::Duration::hours(i64::from(config.board_blocked_sla_hours));
    let mut signals = Vec::new();
    for card in cards {
        if card.status.as_str() != BLOCKED_STATUS {
            continue;
        }
        let Ok(updated_at) = DateTime::parse_from_rfc3339(&card.updated_at) else {
            tracing::warn!(
                card_id = %card.id,
                updated_at = %card.updated_at,
                "board card has no parseable updated_at; skipping the blocked-SLA check"
            );
            continue;
        };
        let age = now.signed_duration_since(updated_at.with_timezone(&Utc));
        if age <= threshold {
            continue;
        }
        let reason = card
            .blocked_reason
            .as_deref()
            .unwrap_or("no reason recorded");
        let assignee = card.assignee.as_deref().unwrap_or("unassigned");
        let signal = BoardDetection::new(
            card,
            BLOCKED_STATUS,
            SignalKind::BlockedSla,
            format!(
                "`{}` has been blocked for {}h on {} ({})",
                card.title,
                age.num_hours(),
                reason,
                assignee
            ),
        )
        .with_detail(format!(
            "board card {} has not left the blocked column since {}",
            card.id, card.updated_at
        ))
        .with_evidence(EvidenceItem::new(
            "kanban",
            card.id.clone(),
            format!(
                "blocked since {} on {} (assignee: {})",
                card.updated_at, reason, assignee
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
    use crate::signal::SignalKind;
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
    fn a_blocked_card_past_sla_names_the_blocker_and_owner() {
        let now = Utc::now();
        let mut card = card("card-7", "blocked", now - chrono::Duration::hours(9));
        card.blocked_reason = Some("waiting on database migration".into());
        card.assignee = Some("dev-a".into());
        let signals = detect(&[card], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::BlockedSla);
        assert!(signals[0].summary.contains("database migration"));
        assert_eq!(signals[0].signature, "board:default:card-7:blocked");
    }

    #[test]
    fn the_summary_names_the_assignee_and_the_evidence_describes_the_block() {
        let now = Utc::now();
        let updated = now - Duration::hours(12);
        let mut card = card("card-9", "blocked", updated);
        card.blocked_reason = Some("waiting on review".into());
        card.assignee = Some("dev-b".into());
        let signals = detect(&[card], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        let signal = &signals[0];
        assert!(signal.summary.contains("waiting on review"));
        assert!(signal.summary.contains("dev-b"));
        assert_eq!(signal.context["condition"], "blocked");
        assert_eq!(signal.context["card_id"], "card-9");
        assert_eq!(signal.evidence.len(), 1);
        assert_eq!(signal.evidence[0].source, "kanban");
        assert_eq!(signal.evidence[0].reference, "card-9");
    }

    #[test]
    fn a_blocked_card_exactly_at_the_sla_and_a_fresh_blocked_card_are_quiet() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let boundary = card("card-2", "blocked", now - Duration::hours(8));
        assert!(detect(&[boundary], &config, now).is_empty());
        let fresh = card("card-3", "blocked", now - Duration::hours(1));
        assert!(detect(&[fresh], &config, now).is_empty());
    }

    #[test]
    fn non_blocked_cards_are_not_blocked_sla_signals() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let old = now - Duration::hours(200);
        assert!(detect(&[card("card-4", "in_progress", old)], &config, now).is_empty());
        assert!(detect(&[card("card-5", "done", old)], &config, now).is_empty());
        assert!(detect(&[card("card-6", "review", old)], &config, now).is_empty());
    }

    #[test]
    fn the_signature_is_scoped_by_project_when_the_card_has_one() {
        let now = Utc::now();
        let mut scoped = card("card-10", "blocked", now - Duration::hours(9));
        scoped.project_id = Some("proj-a".to_string());
        let signals = detect(&[scoped], &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].signature, "board:proj-a:card-10:blocked");
    }

    #[test]
    fn an_unparseable_updated_at_is_skipped_not_guessed() {
        let now = Utc::now();
        let mut broken = card("card-8", "blocked", now - Duration::hours(100));
        broken.updated_at = "not a timestamp".to_string();
        assert!(detect(&[broken], &ProactiveConfig::default(), now).is_empty());
    }
}
