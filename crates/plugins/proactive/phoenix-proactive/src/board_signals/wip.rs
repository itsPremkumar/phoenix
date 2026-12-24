//! WIP-breach detector: a column holding more cards than its configured
//! work-in-progress limit.

use crate::board::BoardSnapshot;
use crate::evidence::EvidenceItem;
use crate::policy::ProactiveConfig;
use crate::signal::{Signal, SignalKind};

/// The dedup scope of a snapshot's WIP signals: the cards' shared project
/// when every card carries the same one, else the board itself.
fn snapshot_scope(snapshot: &BoardSnapshot) -> String {
    let mut iter = snapshot.cards.iter();
    match iter.next() {
        Some(first) => match &first.project_id {
            Some(project) if iter.all(|card| card.project_id.as_ref() == Some(project)) => {
                project.clone()
            }
            _ => snapshot.board_id.clone(),
        },
        None => snapshot.board_id.clone(),
    }
}

/// Raise one [`SignalKind::WipBreach`] per column whose card count strictly
/// exceeds its `Some(limit)`; unlimited columns, exact fills and the `done`
/// column are quiet. Disabled entirely when
/// [`ProactiveConfig::board_wip_breach_enabled`] is false.
pub fn detect(snapshot: &BoardSnapshot, config: &ProactiveConfig) -> Vec<Signal> {
    if !config.board_wip_breach_enabled {
        return Vec::new();
    }
    let scope = snapshot_scope(snapshot);
    let shared_project = snapshot
        .cards
        .first()
        .and_then(|card| card.project_id.clone())
        .filter(|project| {
            snapshot
                .cards
                .iter()
                .all(|card| card.project_id.as_ref() == Some(project))
        });
    let mut signals = Vec::new();
    for column in &snapshot.wip {
        if column.column_id == "done" {
            continue;
        }
        let Some(limit) = column.limit else {
            continue;
        };
        let in_column: Vec<&crate::board::BoardCard> = snapshot
            .cards
            .iter()
            .filter(|card| card.status == column.column_id)
            .collect();
        let count = in_column.len();
        let over = usize::try_from(limit).is_ok_and(|limit_usize| count > limit_usize);
        if !over {
            continue;
        }
        let signature = format!("board:{scope}:column:{}:wip", column.column_id);
        let mut signal = Signal::new(
            SignalKind::WipBreach,
            signature,
            format!(
                "{} is over its WIP limit ({count}/{limit})",
                column.column_id
            ),
        );
        signal.detail = format!(
            "column {} holds {count} cards against a WIP limit of {limit}",
            column.column_id
        );
        signal.context = serde_json::json!({
            "project_id": shared_project,
            "board_id": snapshot.board_id,
            "scope": scope,
            "column_id": column.column_id,
            "condition": "wip",
            "count": count,
            "limit": limit,
            "card_ids": in_column.iter().map(|card| card.id.clone()).collect::<Vec<_>>(),
        });
        signal.evidence = in_column
            .iter()
            .map(|card| {
                EvidenceItem::new(
                    "kanban",
                    card.id.clone(),
                    format!(
                        "card {} is in column {} counted toward its WIP limit ({count}/{limit})",
                        card.id, column.column_id
                    ),
                    0.8,
                )
            })
            .collect();
        signals.push(signal);
    }
    signals
}

#[cfg(test)]
mod tests {
    use crate::board::{BoardCard, BoardSnapshot, ColumnWip};
    use crate::policy::ProactiveConfig;
    use crate::signal::{Severity, SignalKind};

    use super::detect;

    fn card_in(status: &str, id: &str) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: "project:p1".to_string(),
            title: format!("Card {id}"),
            status: status.to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: Some("p1".to_string()),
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

    fn snapshot_with(cards: Vec<BoardCard>, wip: Vec<ColumnWip>) -> BoardSnapshot {
        BoardSnapshot {
            board_id: "project:p1".to_string(),
            cards,
            wip,
        }
    }

    #[test]
    fn a_column_over_its_limit_signals_once() {
        let snapshot = snapshot_with(
            vec![
                card_in("in_progress", "c1"),
                card_in("in_progress", "c2"),
                card_in("in_progress", "c3"),
            ],
            vec![ColumnWip {
                column_id: "in_progress".into(),
                limit: Some(2),
            }],
        );
        let signals = detect(&snapshot, &ProactiveConfig::default());
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].kind, SignalKind::WipBreach);
        assert_eq!(signals[0].severity, Severity::Info);
        assert!(signals[0].summary.contains("3/2"));
        assert_eq!(
            signals[0].summary,
            "in_progress is over its WIP limit (3/2)"
        );
        assert_eq!(signals[0].signature, "board:p1:column:in_progress:wip");
        assert_eq!(signals[0].context["board_id"], "project:p1");
        assert_eq!(signals[0].context["column_id"], "in_progress");
        assert_eq!(signals[0].context["count"], 3);
        assert_eq!(signals[0].context["limit"], 2);
        let refs: Vec<&str> = signals[0]
            .evidence
            .iter()
            .map(|e| e.reference.as_str())
            .collect();
        assert_eq!(refs, vec!["c1", "c2", "c3"]);
        assert!(signals[0].evidence.iter().all(|e| e.source == "kanban"));
    }

    #[test]
    fn columns_without_limits_and_exact_fill_are_quiet() {
        let unlimited = snapshot_with(
            (1..=5)
                .map(|i| card_in("in_progress", &format!("c{i}")))
                .collect(),
            vec![ColumnWip {
                column_id: "in_progress".into(),
                limit: None,
            }],
        );
        assert!(detect(&unlimited, &ProactiveConfig::default()).is_empty());

        let exact = snapshot_with(
            vec![card_in("review", "c1"), card_in("review", "c2")],
            vec![ColumnWip {
                column_id: "review".into(),
                limit: Some(2),
            }],
        );
        assert!(detect(&exact, &ProactiveConfig::default()).is_empty());
    }

    #[test]
    fn the_done_column_is_never_a_wip_breach() {
        let snapshot = snapshot_with(
            vec![
                card_in("done", "c1"),
                card_in("done", "c2"),
                card_in("done", "c3"),
            ],
            vec![ColumnWip {
                column_id: "done".into(),
                limit: Some(1),
            }],
        );
        assert!(detect(&snapshot, &ProactiveConfig::default()).is_empty());
    }

    #[test]
    fn a_disabled_wip_breach_detector_is_quiet() {
        let snapshot = snapshot_with(
            vec![
                card_in("in_progress", "c1"),
                card_in("in_progress", "c2"),
                card_in("in_progress", "c3"),
            ],
            vec![ColumnWip {
                column_id: "in_progress".into(),
                limit: Some(2),
            }],
        );
        let config = ProactiveConfig {
            board_wip_breach_enabled: false,
            ..ProactiveConfig::default()
        };
        assert!(detect(&snapshot, &config).is_empty());
    }

    #[test]
    fn each_breaching_column_signals_once_not_per_card() {
        let snapshot = snapshot_with(
            vec![
                card_in("in_progress", "c1"),
                card_in("in_progress", "c2"),
                card_in("review", "c3"),
                card_in("review", "c4"),
            ],
            vec![
                ColumnWip {
                    column_id: "in_progress".into(),
                    limit: Some(1),
                },
                ColumnWip {
                    column_id: "review".into(),
                    limit: Some(1),
                },
            ],
        );
        let signals = detect(&snapshot, &ProactiveConfig::default());
        assert_eq!(signals.len(), 2);
        assert_eq!(signals[0].signature, "board:p1:column:in_progress:wip");
        assert_eq!(signals[1].signature, "board:p1:column:review:wip");
    }

    #[test]
    fn the_scope_falls_back_to_the_board_when_projects_are_not_uniform() {
        let mut second = card_in("in_progress", "c2");
        second.project_id = Some("p2".to_string());
        let snapshot = snapshot_with(
            vec![card_in("in_progress", "c1"), second],
            vec![ColumnWip {
                column_id: "in_progress".into(),
                limit: Some(1),
            }],
        );
        let signals = detect(&snapshot, &ProactiveConfig::default());
        assert_eq!(signals.len(), 1);
        assert_eq!(
            signals[0].signature,
            "board:project:p1:column:in_progress:wip"
        );

        let mut unscoped = card_in("in_progress", "c3");
        unscoped.project_id = None;
        let snapshot = snapshot_with(
            vec![card_in("in_progress", "c1"), unscoped],
            vec![ColumnWip {
                column_id: "in_progress".into(),
                limit: Some(1),
            }],
        );
        let signals = detect(&snapshot, &ProactiveConfig::default());
        assert_eq!(
            signals[0].signature,
            "board:project:p1:column:in_progress:wip"
        );
    }
}
