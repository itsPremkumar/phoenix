//! Board signals: shared identity rules and the detector registry.
//!
//! Every board detector speaks one identity: a signal is
//! `board:{scope}:{card_id}:{condition}`, where the scope is the card's project
//! when it has one and the board otherwise. Dedup, resolution and the project
//! filter all key on that signature, so a detector never invents its own.

use chrono::{DateTime, Utc};

use crate::board::{BoardCard, BoardSnapshot};
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Signal, SignalKind};

pub mod blocked;
pub mod deadline;
pub mod dependencies;
pub mod review;
pub mod risk;
pub mod stale;
pub mod wip;

/// The dedup scope of a board card: its project when known, else its board.
pub fn board_scope(card: &BoardCard) -> String {
    card.project_id
        .clone()
        .unwrap_or_else(|| card.board_id.clone())
}

/// Stable identity of one condition on one card.
pub fn board_signature(card: &BoardCard, condition: &str) -> String {
    format!("board:{}:{}:{}", board_scope(card), card.id, condition)
}

/// Run every board detector over one snapshot.
///
/// Each detector owns its condition and returns its own signals; this registry
/// only chains them, so a later detector is added by appending one call.
pub fn detect_all(
    snapshot: &BoardSnapshot,
    config: &ProactiveConfig,
    now: DateTime<Utc>,
) -> Vec<Signal> {
    let mut signals = Vec::new();
    signals.extend(stale::detect(&snapshot.cards, config, now));
    signals.extend(review::detect(&snapshot.cards, config, now));
    signals.extend(blocked::detect(&snapshot.cards, config, now));
    signals.extend(deadline::detect(&snapshot.cards, config, now));
    signals.extend(wip::detect(snapshot, config));
    signals
}

/// Run an age-based detector over `cards`, emitting one signal per matching
/// card whose `updated_at` timestamp parses and is strictly older than
/// `threshold`.
pub(super) fn detect_aged_cards(
    cards: &[BoardCard],
    threshold: chrono::Duration,
    now: DateTime<Utc>,
    check_name: &str,
    warn_on_parse_error: bool,
    matches_card: impl Fn(&BoardCard) -> bool,
    build_signal: impl Fn(&BoardCard, chrono::Duration) -> Signal,
) -> Vec<Signal> {
    let mut signals = Vec::new();
    for card in cards {
        if !matches_card(card) {
            continue;
        }
        let Ok(updated_at) = DateTime::parse_from_rfc3339(&card.updated_at) else {
            if warn_on_parse_error {
                tracing::warn!(
                    card_id = %card.id,
                    updated_at = %card.updated_at,
                    check = check_name,
                    "board card has no parseable updated_at; skipping check"
                );
            } else {
                tracing::debug!(
                    card_id = %card.id,
                    updated_at = %card.updated_at,
                    check = check_name,
                    "board card has no parseable updated_at; skipping check"
                );
            }
            continue;
        };
        let age = now.signed_duration_since(updated_at.with_timezone(&Utc));
        if age <= threshold {
            continue;
        }
        signals.push(build_signal(card, age));
    }
    signals
}

/// One condition a detector recognized on one card, before it becomes a
/// [`Signal`].
///
/// Detectors describe findings with this instead of assembling signals by
/// hand, so identity and the routing context keys stay identical across them.
#[derive(Debug, Clone)]
pub struct BoardDetection<'a> {
    card: &'a BoardCard,
    /// The condition segment of the signature. Owned because a detector whose
    /// identity depends on card data (a deadline value) composes it at runtime.
    condition: String,
    kind: SignalKind,
    summary: String,
    detail: String,
    evidence: Vec<EvidenceItem>,
}

impl<'a> BoardDetection<'a> {
    pub fn new(
        card: &'a BoardCard,
        condition: impl Into<String>,
        kind: SignalKind,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            card,
            condition: condition.into(),
            kind,
            summary: summary.into(),
            detail: String::new(),
            evidence: Vec::new(),
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn with_evidence(mut self, evidence: EvidenceItem) -> Self {
        self.evidence.push(evidence);
        self
    }

    pub fn signature(&self) -> String {
        board_signature(self.card, &self.condition)
    }

    pub fn into_signal(self) -> Signal {
        let mut signal = Signal::new(self.kind, self.signature(), self.summary);
        signal.detail = self.detail;
        signal.context = serde_json::json!({
            "project_id": self.card.project_id,
            "board_id": self.card.board_id,
            "card_id": self.card.id,
            "condition": self.condition,
        });
        signal.evidence = self.evidence;
        signal
    }
}

#[cfg(test)]
pub(super) fn test_card_at(id: &str, status: &str, updated_at: DateTime<Utc>) -> BoardCard {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{BoardCard, BoardSnapshot};
    use crate::signal::SignalKind;

    fn snapshot_with(cards: Vec<BoardCard>) -> BoardSnapshot {
        BoardSnapshot {
            board_id: "project:p1".to_string(),
            cards,
            wip: Vec::new(),
        }
    }

    fn card(id: &str, board_id: &str, project_id: Option<&str>) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: board_id.to_string(),
            title: format!("Card {id}"),
            status: "in_progress".to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: project_id.map(str::to_string),
            company_id: None,
            dependencies: Vec::new(),
            deadline: None,
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: "2026-12-20T00:00:00+00:00".to_string(),
            updated_at: "2026-12-20T00:00:00+00:00".to_string(),
        }
    }

    #[test]
    fn scope_prefers_the_project_and_falls_back_to_the_board() {
        assert_eq!(board_scope(&card("c1", "project:p1", Some("p1"))), "p1");
        assert_eq!(board_scope(&card("c2", "company:c1", None)), "company:c1");
    }

    #[test]
    fn signature_is_stable_and_names_the_condition() {
        let card = card("c1", "project:p1", Some("p1"));
        assert_eq!(board_signature(&card, "stale"), "board:p1:c1:stale");
        assert_eq!(
            board_signature(&card, "stale"),
            board_signature(&card, "stale"),
            "the same condition must dedup to the same identity"
        );
    }

    #[test]
    fn a_detection_carries_identity_context_and_evidence() {
        let card = card("c1", "project:p1", Some("p1"));
        let signal = BoardDetection::new(&card, "stale", SignalKind::CardStale, "it is stale")
            .with_detail("no update for days")
            .with_evidence(EvidenceItem::new("kanban", "c1", "in in_progress", 0.8))
            .into_signal();
        assert_eq!(signal.kind, SignalKind::CardStale);
        assert_eq!(signal.signature, "board:p1:c1:stale");
        assert_eq!(signal.summary, "it is stale");
        assert_eq!(signal.detail, "no update for days");
        assert_eq!(signal.context["project_id"], "p1");
        assert_eq!(signal.context["board_id"], "project:p1");
        assert_eq!(signal.context["card_id"], "c1");
        assert_eq!(signal.context["condition"], "stale");
        assert_eq!(signal.evidence.len(), 1);
    }

    #[test]
    fn detect_all_chains_the_registered_detectors() {
        let now = Utc::now();
        let mut old = card("c1", "project:p1", Some("p1"));
        old.updated_at = (now - chrono::Duration::hours(100)).to_rfc3339();
        let signals = detect_all(&snapshot_with(vec![old]), &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::CardStale);
    }

    #[test]
    fn detect_all_includes_the_review_aging_detector() {
        let now = Utc::now();
        let mut waiting = card("c2", "project:p1", Some("p1"));
        waiting.status = "review".to_string();
        waiting.updated_at = (now - chrono::Duration::hours(25)).to_rfc3339();
        let signals = detect_all(
            &snapshot_with(vec![waiting]),
            &ProactiveConfig::default(),
            now,
        );
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::ReviewAging);
    }

    #[test]
    fn detect_all_includes_the_blocked_sla_detector() {
        let now = Utc::now();
        let mut stuck = card("c3", "project:p1", Some("p1"));
        stuck.status = "blocked".to_string();
        stuck.updated_at = (now - chrono::Duration::hours(9)).to_rfc3339();
        let signals = detect_all(
            &snapshot_with(vec![stuck]),
            &ProactiveConfig::default(),
            now,
        );
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::BlockedSla);
        assert_eq!(signals[0].signature, "board:p1:c3:blocked");
    }

    #[test]
    fn detect_all_includes_the_deadline_window_detector() {
        let now = Utc::now();
        let mut due = card("c4", "project:p1", Some("p1"));
        due.updated_at = now.to_rfc3339();
        due.deadline = Some((now + chrono::Duration::hours(2)).to_rfc3339());
        let signals = detect_all(&snapshot_with(vec![due]), &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::DeadlineApproaching);
        assert!(signals[0].signature.starts_with("board:p1:c4:deadline:"));
    }

    #[test]
    fn detect_all_includes_the_wip_breach_detector() {
        use crate::board::ColumnWip;

        let now = Utc::now();
        let mut first = card("c5", "project:p1", Some("p1"));
        first.updated_at = now.to_rfc3339();
        let mut second = card("c6", "project:p1", Some("p1"));
        second.updated_at = now.to_rfc3339();
        let mut snapshot = snapshot_with(vec![first, second]);
        snapshot.wip = vec![ColumnWip {
            column_id: "in_progress".to_string(),
            limit: Some(1),
        }];
        let signals = detect_all(&snapshot, &ProactiveConfig::default(), now);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::WipBreach);
        assert_eq!(signals[0].signature, "board:p1:column:in_progress:wip");
    }
}
