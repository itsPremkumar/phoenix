//! Stale-card detector: a card that has not moved past the staleness window.

use chrono::{DateTime, Utc};

use crate::board::BoardCard;
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Signal, SignalKind};

use super::BoardDetection;

/// Raise one [`SignalKind::CardStale`] per non-terminal card whose last update
/// is strictly older than [`ProactiveConfig::board_stale_hours`].
///
/// `done` and `blocked` cards are skipped: a finished card is not stale, and a
/// blocked card is the blocked-SLA detector's to report. A card whose
/// `updated_at` does not parse is skipped rather than guessed at - the age is
/// unknown, so no staleness claim can be made.
pub fn detect(cards: &[BoardCard], config: &ProactiveConfig, now: DateTime<Utc>) -> Vec<Signal> {
    let threshold = chrono::Duration::hours(i64::from(config.board_stale_hours));
    let mut signals = Vec::new();
    for card in cards {
        if matches!(card.status.as_str(), "done" | "blocked") {
            continue;
        }
        let Ok(updated_at) = DateTime::parse_from_rfc3339(&card.updated_at) else {
            tracing::debug!(
                card_id = %card.id,
                updated_at = %card.updated_at,
                "board card has no parseable updated_at; skipping the staleness check"
            );
            continue;
        };
        let age = now.signed_duration_since(updated_at.with_timezone(&Utc));
        if age <= threshold {
            continue;
        }
        let signal = BoardDetection::new(
            card,
            "stale",
            SignalKind::CardStale,
            format!(
                "`{}` has been in {} for {}h without an update",
                card.title,
                card.status,
                age.num_hours()
            ),
        )
        .with_detail(format!(
            "board card {} has not changed since {}",
            card.id, card.updated_at
        ))
        .with_evidence(EvidenceItem::new(
            "kanban",
            card.id.clone(),
            format!("in {} since {}", card.status, card.updated_at),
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
    fn a_card_in_progress_past_the_threshold_yields_one_stable_signal() {
        let now = Utc::now();
        let old = card("card-1", "in_progress", now - Duration::hours(73));
        let config = ProactiveConfig::default();
        let signals = detect(std::slice::from_ref(&old), &config, now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::CardStale);
        assert_eq!(signals[0].signature, "board:default:card-1:stale");
        // Same input, same signature: dedup is by signature, not by time.
        assert_eq!(
            detect(&[old], &config, now)[0].signature,
            signals[0].signature
        );
    }

    #[test]
    fn a_card_exactly_at_the_threshold_and_a_fresh_card_are_quiet() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let boundary = card("card-2", "in_progress", now - Duration::hours(72));
        assert!(detect(&[boundary], &config, now).is_empty());
        let fresh = card("card-3", "in_progress", now - Duration::hours(1));
        assert!(detect(&[fresh], &config, now).is_empty());
    }

    #[test]
    fn done_and_blocked_cards_are_not_stale_signals() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let old = now - Duration::hours(200);
        assert!(detect(&[card("card-4", "done", old)], &config, now).is_empty());
        assert!(detect(&[card("card-5", "blocked", old)], &config, now).is_empty());
    }

    #[test]
    fn the_signature_is_scoped_by_project_when_the_card_has_one() {
        let now = Utc::now();
        let mut scoped = card("card-6", "in_progress", now - Duration::hours(100));
        scoped.project_id = Some("proj-a".to_string());
        let signals = detect(&[scoped], &ProactiveConfig::default(), now);
        assert_eq!(signals[0].signature, "board:proj-a:card-6:stale");
    }

    #[test]
    fn evidence_and_context_describe_the_stale_card() {
        let now = Utc::now();
        let updated = now - Duration::hours(100);
        let signals = detect(
            &[card("card-7", "in_progress", updated)],
            &ProactiveConfig::default(),
            now,
        );
        assert_eq!(signals.len(), 1);
        let signal = &signals[0];
        assert_eq!(signal.context["condition"], "stale");
        assert_eq!(signal.context["card_id"], "card-7");
        assert_eq!(signal.context["board_id"], "default");
        assert_eq!(signal.evidence.len(), 1);
        assert_eq!(signal.evidence[0].source, "kanban");
        assert_eq!(signal.evidence[0].reference, "card-7");
        assert_eq!(signal.evidence[0].weight, 0.8);
        assert_eq!(
            signal.evidence[0].note,
            format!("in in_progress since {}", updated.to_rfc3339())
        );
    }

    #[test]
    fn an_unparseable_updated_at_is_skipped_not_guessed() {
        let now = Utc::now();
        let mut broken = card("card-8", "in_progress", now - Duration::hours(100));
        broken.updated_at = "not a timestamp".to_string();
        assert!(detect(&[broken], &ProactiveConfig::default(), now).is_empty());
    }
}
