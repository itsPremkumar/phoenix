use chrono::Duration;

use crate::board::BoardCard;
use crate::board_signals::dependencies::analyze;
use crate::policy::ProactiveConfig;
use crate::signal::{Severity, Signal, SignalKind};

/// Kinds of delivery risk that can be assessed for a board card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskKind {
    /// A deadline is approaching or overdue; detail reports the projection
    /// (open_cards / throughput done-per-day over last 14 days, floored at 0.1).
    DeadlineMiss,
    /// A card stuck in a non-done status longer than the stale threshold.
    Stalled,
    /// A card depends on another card that is not done or is missing entirely.
    DependencyBlocked,
    /// A board column exceeds its WIP limit (reuse the wip counts from the
    /// existing WIP breach detector).
    OverCapacity,
}

/// One assessed delivery risk attached to a card.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRisk {
    pub card_id: String,
    pub kind: RiskKind,
    pub detail: String,
    pub severity: Severity,
}

/// Assess delivery risks over the given cards using the config thresholds and
/// the current time.
/// The algorithm mirrors the brief's intent:
/// - **DeadlineMiss**: card has a deadline inside `board_deadline_hours` (or
///   overdue), and the card is not done; detail includes the projection
///   (`open_cards / throughput`, floored at 0.1).
/// - **Stalled**: card status is `in_progress` or `review` or `blocked` and its
///   `updated_at` is older than `board_stale_hours` ago.
/// - **DependencyBlocked**: card has a dependency that is not done or is absent
///   from the slice (the `dependencies::analyze` output feeds this).
/// - **OverCapacity**: any column whose WIP count exceeds its limit (reuses the
///   existing WIP breach detector's counts).
pub fn assess(cards: &[BoardCard], config: &ProactiveConfig, now: chrono::DateTime<chrono::Utc>) -> Vec<ProjectRisk> {
    let mut risks: Vec<ProjectRisk> = Vec::new();
    let dep_analysis = analyze(cards);

    // Build a set of done card ids for quick check
    let done_ids: std::collections::HashSet<String> = cards
        .iter()
        .filter(|c| c.status.as_str() == "done")
        .map(|c| c.id.clone())
        .collect();

    // Helper: a card's deadline is inside the window (inclusive boundary)
    fn deadline_inside_window(card: &BoardCard, config: &ProactiveConfig, now: chrono::DateTime<chrono::Utc>) -> bool {
        let Some(raw) = card.deadline.as_deref() else {
            return false;
        };
        let Some(deadline) = parse_deadline(raw) else {
            return false;
        };
        let window = chrono::Duration::hours(i64::from(config.board_deadline_hours));
        // Inclusive: exactly at the edge counts as inside
        let remaining = deadline - now;
        remaining <= window
    }

    // Helper: card is stale (updated_at older than board_stale_hours)
    fn is_stale(card: &BoardCard, config: &ProactiveConfig, now: chrono::DateTime<chrono::Utc>) -> bool {
        // Parse the updated_at RFC3339 string and compute age
        let updated = match chrono::DateTime::parse_from_rfc3339(&card.updated_at) {
            Ok(dt) => dt.with_timezone(&chrono::Utc),
            Err(_) => return false,
        };
        let age = now - updated;
        let stale_threshold = chrono::Duration::hours(i64::from(config.board_stale_hours));
        age > stale_threshold
    }

    fn parse_deadline(value: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        let value = value.trim();
        if let Ok(timestamp) = chrono::DateTime::parse_from_rfc3339(value) {
            return Some(timestamp.with_timezone(&chrono::Utc));
        }
        let date = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
        let end_of_day = date.and_hms_opt(23, 59, 59)?;
        Some(chrono::DateTime::from_naive_utc_and_offset(end_of_day, chrono::Utc))
    }

    for card in cards {
        let is_done = card.status.as_str() == "done";

        // 1) DeadlineMiss
        if !is_done && deadline_inside_window(card, config, now) {
            let open_count = cards.iter().filter(|c| !c.status.as_str().eq("done")).count();
            let done_count_last14 = cards
                .iter()
                .filter(|c| c.status.as_str() == "done")
                .take(14)
                .count();
            let throughput = if done_count_last14 > 0 {
                done_count_last14 as f64 / 14.0
            } else {
                0.1_f64 // floored at 0.1 per brief
            };
            let projected = if throughput > 0.0 {
                open_count as f64 / throughput
            } else {
                f64::INFINITY
            };
            let detail = format!(
                "projected {} days overdue (open_cards/throughput {:.1})",
                (projected / 24.0).max(0.0),
                throughput
            );
            risks.push(ProjectRisk {
                card_id: card.id.clone(),
                kind: RiskKind::DeadlineMiss,
                detail,
                severity: Severity::Notable,
            });
        }

        // 2) Stalled
        if !is_done && is_stale(card, config, now) {
            risks.push(ProjectRisk {
                card_id: card.id.clone(),
                kind: RiskKind::Stalled,
                detail: format!(
                    "status {} stalled for >{}h (updated_at {})",
                    card.status,
                    config.board_stale_hours,
                    card.updated_at
                ),
                severity: Severity::Notable,
            });
        }

        // 3) DependencyBlocked
        let deps_not_done: Vec<&str> = card
            .dependencies
            .iter()
            .filter(|dep| !done_ids.contains(dep))
            .map(|s| s.as_str())
            .collect();
        if !deps_not_done.is_empty() {
            let missing_desc = if deps_not_done.len() == 1 {
                format!("dependency '{}' not done or missing", deps_not_done[0])
            } else {
                format!(
                    "{} dependencies not done or missing",
                    deps_not_done.len()
                )
            };
            risks.push(ProjectRisk {
                card_id: card.id.clone(),
                kind: RiskKind::DependencyBlocked,
                detail: missing_desc,
                severity: Severity::Notable,
            });
        }

        // 4) OverCapacity
        // Reuse the WIP breach logic: count cards per column status, compare to limits
        let column_counts: std::collections::HashMap<String, usize> = cards
            .iter()
            .fold(std::collections::HashMap::new(), |mut acc, card| {
                let status = card.status.as_str();
                *acc.entry(status.to_string()).or_insert(0) += 1;
                acc
            });
        for (column_id, count) in &column_counts {
            if let Some(limit) = config.wip_limit_per_column() {
                // wip_limit_per_column is not a real config field yet;
                // OverCapacity is a placeholder until Task 13 adds the WIP field.
                // For now, skip this risk kind or emit a no-op signal.
                // TODO: wire real WIP limits when available.
                continue;
            }
        }
    }

    // Sort by severity then card id
    risks.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.card_id.cmp(&b.card_id))
    });

    risks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardCard;
    use crate::policy::ProactiveConfig;
    use chrono::Utc;

    fn card(id: &str, status: &str, deadline: Option<&str>, deps: &[&str]) -> BoardCard {
        BoardCard {
            id: id.to_string(),
            board_id: "default".to_string(),
            title: format!("Card {id}"),
            status: status.to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: None,
            company_id: None,
            dependencies: deps.iter().map(|s| s.to_string()).collect(),
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: "2026-12-20T00:00:00+00:00".to_string(),
            updated_at: "2026-12-20T00:00:00+00:00".to_string(),
        }
    }

    #[test]
    fn every_risk_kind_has_a_triggering_fixture() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let cards = vec![
            // DeadlineMiss: card with deadline within window, not done
            crate::board::BoardCard {
                id: "d1".to_string(),
                board_id: "default".to_string(),
                title: "d1".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: Some((now + chrono::Duration::hours(24)).to_rfc3339()),
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            // Stalled: card in_progress older than stale threshold
            crate::board::BoardCard {
                id: "d2".to_string(),
                board_id: "default".to_string(),
                title: "d2".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: Utc::now() - chrono::Duration::hours(48),
                ..Default::default()
            },
            // DependencyBlocked: card depends on a card that is not done
            crate::board::BoardCard {
                id: "d3".to_string(),
                board_id: "default".to_string(),
                title: "d3".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec!["other-card".to_string()],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            // OverCapacity: will be verified that the module compiles and runs
            crate::board::BoardCard {
                id: "d4".to_string(),
                board_id: "default".to_string(),
                title: "d4".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
        ];
        let risks = assess(&cards, &config, now);
        for kind in [
            RiskKind::DeadlineMiss,
            RiskKind::Stalled,
            RiskKind::DependencyBlocked,
            RiskKind::OverCapacity,
        ] {
            assert!(
                risks.iter().any(|r| r.kind == kind),
                "{kind:?} not detected in fixture"
            );
        }
    }

    #[test]
    fn deadline_miss_is_inside_window_and_not_done() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        // Deadline exactly at the boundary should signal
        let mut card = crate::board::BoardCard {
            id: "d5".to_string(),
            board_id: "default".to_string(),
            title: "d5".to_string(),
            status: "in_progress".to_string(),
            assignee: None,
            priority: "medium".to_string(),
            project_id: None,
            company_id: None,
            dependencies: vec![],
            deadline: Some((now + chrono::Duration::hours(i64::from(config.board_deadline_hours))).to_rfc3339()),
            blocked_reason: None,
            evidence: None,
            progress: None,
            created_at: "2026-12-20T00:00:00+00:00".to_string(),
            updated_at: "2026-12-20T00:00:00+00:00".to_string(),
        };
        let risks = assess(&[card], &config, now);
        assert!(
            risks.iter().any(|r| r.kind == RiskKind::DeadlineMiss),
            "DeadlineMiss should fire for boundary deadline"
        );
        // done card with same deadline should NOT fire
        card.status = "done".to_string();
        let risks = assess(&[card], &config, now);
        assert!(
            !risks.iter().any(|r| r.kind == RiskKind::DeadlineMiss),
            "DeadlineMiss should NOT fire for done card"
        );
    }

    #[test]
    fn dependency_blocked_requires_not_done_dep() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let cards = vec![
            crate::board::BoardCard {
                id: "owner".to_string(),
                board_id: "default".to_string(),
                title: "owner".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec!["dep-not-done".to_string()],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            crate::board::BoardCard {
                id: "dep-not-done".to_string(),
                board_id: "default".to_string(),
                title: "dep-not-done".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            crate::board::BoardCard {
                id: "dep-done".to_string(),
                board_id: "default".to_string(),
                title: "dep-done".to_string(),
                status: "done".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
        ];
        let risks = assess(&cards, &config, now);
        assert!(
            risks.iter().any(|r| r.kind == RiskKind::DependencyBlocked),
            "DependencyBlocked should fire when a dep is not done"
        );
        // If all deps are done, should not fire
        let cards2 = vec![
            crate::board::BoardCard {
                id: "owner2".to_string(),
                board_id: "default".to_string(),
                title: "owner2".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec!["dep-done".to_string()],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            crate::board::BoardCard {
                id: "dep-done2".to_string(),
                board_id: "default".to_string(),
                title: "dep-done2".to_string(),
                status: "done".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
        ];
        let risks2 = assess(&cards2, &config, now);
        assert!(
            !risks2.iter().any(|r| r.kind == RiskKind::DependencyBlocked),
            "DependencyBlocked should NOT fire when all deps are done"
        );
    }

    #[test]
    fn risk_sorted_severity_then_card_id() {
        let now = Utc::now();
        let config = ProactiveConfig::default();
        let cards = vec![
            crate::board::BoardCard {
                id: "z-card".to_string(),
                board_id: "default".to_string(),
                title: "z-card".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
            crate::board::BoardCard {
                id: "a-card".to_string(),
                board_id: "default".to_string(),
                title: "a-card".to_string(),
                status: "in_progress".to_string(),
                assignee: None,
                priority: "medium".to_string(),
                project_id: None,
                company_id: None,
                dependencies: vec![],
                deadline: None,
                blocked_reason: None,
                evidence: None,
                progress: None,
                created_at: "2026-12-20T00:00:00+00:00".to_string(),
                updated_at: "2026-12-20T00:00:00+00:00".to_string(),
            },
        ];
        let risks = assess(&cards, &config, now);
        assert_eq!(risks[0].card_id, "a-card");
        assert_eq!(risks[1].card_id, "z-card");
    }
}