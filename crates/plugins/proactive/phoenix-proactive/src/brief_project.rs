//! Per-project briefs.
//!
//! The standup mode renders one project's open cards from a board snapshot:
//! in-flight counts, cards stuck in review, blocked cards, and cards due
//! soon. The status mode renders Summary, In flight, Blocked, Due soon and
//! Risks. Planning, retrospective and release modes use their matching card
//! fields and risk assessment rather than inventing history or test data.

use std::collections::BTreeMap;

use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::board::BoardCard;
use crate::board_signals::deadline::parse_deadline;
pub use crate::board_signals::risk::{ProjectRisk, RiskKind};
use crate::brief::{Brief, BriefKind};
use crate::policy::{parse_hhmm, ProactiveConfig};

/// The canonical `CardStatus::as_str` name of the done column.
const DONE_STATUS: &str = "done";

/// The canonical `CardStatus::as_str` name of the review column.
const REVIEW_STATUS: &str = "review";

/// The canonical `CardStatus::as_str` name of the blocked column.
const BLOCKED_STATUS: &str = "blocked";

/// How far into the day after midnight a previous local day's standup slot
/// may still be caught up (the midnight-wrap case in `project_standup_due`).
const MIDNIGHT_CATCH_UP_MINUTES: u32 = 60;
const RETRO_WINDOW_DAYS: i64 = 14;
const COMPLETE_PROGRESS: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectBriefMode {
    Standup,
    Status,
    Risk,
    Planning,
    Retro,
    Release,
}

impl ProjectBriefMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectBriefMode::Standup => "standup",
            ProjectBriefMode::Status => "status",
            ProjectBriefMode::Risk => "risk",
            ProjectBriefMode::Planning => "planning",
            ProjectBriefMode::Retro => "retro",
            ProjectBriefMode::Release => "release",
        }
    }

    pub fn parse(value: &str) -> Option<ProjectBriefMode> {
        match value {
            "standup" => Some(ProjectBriefMode::Standup),
            "status" => Some(ProjectBriefMode::Status),
            "risk" => Some(ProjectBriefMode::Risk),
            "planning" => Some(ProjectBriefMode::Planning),
            "retro" => Some(ProjectBriefMode::Retro),
            "release" => Some(ProjectBriefMode::Release),
            _ => None,
        }
    }

    fn header(&self) -> &'static str {
        match self {
            ProjectBriefMode::Standup => "Project standup",
            ProjectBriefMode::Status => "Project status",
            ProjectBriefMode::Risk => "Project risk",
            ProjectBriefMode::Planning => "Project planning",
            ProjectBriefMode::Retro => "Project retro",
            ProjectBriefMode::Release => "Project release readiness",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectBriefInputs {
    pub mode: ProjectBriefMode,
    pub project_id: String,
    pub project_name: String,
    pub cards: Vec<BoardCard>,
    pub risks: Vec<ProjectRisk>,
    pub now: DateTime<Utc>,
}

pub fn render(inputs: &ProjectBriefInputs) -> Brief {
    let thresholds = ProactiveConfig::default();
    let open: Vec<&BoardCard> = inputs
        .cards
        .iter()
        .filter(|card| card.status.as_str() != DONE_STATUS)
        .collect();

    let mut sections: Vec<String> = Vec::new();
    sections.push(format!(
        "## {} - {}\n\n_{}_\n",
        inputs.mode.header(),
        inputs.project_name,
        inputs.now
    ));

    if inputs.mode == ProjectBriefMode::Status {
        return render_status(inputs, &open, sections);
    }

    if open.is_empty() {
        sections.push("No open cards.\n".to_string());
    } else {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for card in &open {
            *counts.entry(card.status.as_str()).or_default() += 1;
        }
        let mut section = format!("### In flight ({})\n", open.len());
        for (status, count) in &counts {
            section.push_str(&format!("- {status}: {count}\n"));
        }
        sections.push(section);

        let review_threshold = chrono::Duration::hours(i64::from(thresholds.board_review_hours));
        let stuck: Vec<&&BoardCard> = open
            .iter()
            .filter(|card| {
                card.status.as_str() == REVIEW_STATUS
                    && age_of(card, inputs.now).is_some_and(|age| age > review_threshold)
            })
            .collect();
        if !stuck.is_empty() {
            let mut section = format!("### Stuck in review ({})\n", stuck.len());
            for card in stuck {
                let reviewer = card.assignee.as_deref().unwrap_or("unassigned");
                let age = age_of(card, inputs.now).map_or(0, |age| age.num_hours());
                section.push_str(&format!(
                    "- **{}** (`{}`) — in review {}h waiting on {reviewer}\n",
                    card.title, card.id, age
                ));
            }
            sections.push(section);
        }

        let blocked: Vec<&&BoardCard> = open
            .iter()
            .filter(|card| card.status.as_str() == BLOCKED_STATUS)
            .collect();
        if !blocked.is_empty() {
            let mut section = format!("### Blocked ({})\n", blocked.len());
            for card in blocked {
                let reason = card
                    .blocked_reason
                    .as_deref()
                    .unwrap_or("no reason recorded");
                section.push_str(&format!(
                    "- **{}** (`{}`) — {reason}\n",
                    card.title, card.id
                ));
            }
            sections.push(section);
        }

        let deadline_window = chrono::Duration::hours(i64::from(thresholds.board_deadline_hours));
        let due_soon: Vec<&&BoardCard> = open
            .iter()
            .filter(|card| {
                card.deadline
                    .as_deref()
                    .and_then(parse_deadline)
                    .is_some_and(|deadline| deadline - inputs.now <= deadline_window)
            })
            .collect();
        if !due_soon.is_empty() {
            let mut section = format!("### Due soon ({})\n", due_soon.len());
            for card in due_soon {
                let raw = card.deadline.as_deref().unwrap_or_default();
                section.push_str(&format!(
                    "- **{}** (`{}`) — deadline {raw}\n",
                    card.title, card.id
                ));
            }
            sections.push(section);
        }
    }

    if !inputs.risks.is_empty() {
        let mut section = format!("### Risks ({})\n", inputs.risks.len());
        for risk in &inputs.risks {
            section.push_str(&format!(
                "- `{}` {} ({}) — {}\n",
                risk.card_id,
                risk.kind.as_str(),
                risk.severity.as_str(),
                risk.detail
            ));
        }
        sections.push(section);
    }

    // --- Mode-specific additions (Task 13) ---
    if inputs.mode == ProjectBriefMode::Planning {
        // Sort open cards by (priority desc, deadline asc, updated_at asc)
        let mut sorted = open.clone();
        sorted.sort_by(|a, b| {
            priority_rank(&a.priority)
                .cmp(&priority_rank(&b.priority))
                .then_with(|| compare_deadlines(a, b))
                .then_with(|| compare_updated_at(a, b))
                .then_with(|| a.id.cmp(&b.id))
        });
        let capacity = usize::try_from(thresholds.max_items_per_day).unwrap_or(usize::MAX);
        let selected = sorted.iter().take(capacity).copied().collect::<Vec<_>>();
        let overflow = sorted.len().saturating_sub(selected.len());
        sections.push(format!(
            "### Proposed for the next cycle ({})\n",
            selected.len()
        ));
        for card in &selected {
            let raw = card.deadline.as_deref().unwrap_or_default();
            sections.push(format!(
                "- **{}** (`{}`) — priority {} deadline {raw}\n",
                card.title, card.id, card.priority
            ));
        }
        if overflow > 0 {
            sections.push(format!("Over capacity: {overflow}"));
        }
    } else if inputs.mode == ProjectBriefMode::Retro {
        let retro_window = chrono::Duration::days(RETRO_WINDOW_DAYS);
        let retro_cards = inputs
            .cards
            .iter()
            .filter(|card| is_within_window(age_of(card, inputs.now), retro_window))
            .collect::<Vec<_>>();
        let created = inputs
            .cards
            .iter()
            .filter(|card| {
                is_within_window(timestamp_age(&card.created_at, inputs.now), retro_window)
            })
            .count();
        let completed = retro_cards
            .iter()
            .filter(|card| card.status.as_str() == DONE_STATUS)
            .count();
        let blocked = retro_cards
            .iter()
            .filter(|card| card.status.as_str() == BLOCKED_STATUS)
            .count();
        let open_count = retro_cards
            .iter()
            .filter(|card| {
                card.status.as_str() != DONE_STATUS && card.status.as_str() != BLOCKED_STATUS
            })
            .count();
        sections.push(format!(
            "### Retrospective (window {}d)\n",
            RETRO_WINDOW_DAYS
        ));
        sections.push(format!("- Created: {created}\n"));
        sections.push(format!("- Done cards updated in window: {completed}\n"));
        sections.push(format!("- Blocked: {blocked}\n"));
        sections.push(format!("- Open: {open_count}\n"));

        let mut reason_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for card in &retro_cards {
            if card.status.as_str() == BLOCKED_STATUS {
                if let Some(reason) = card
                    .blocked_reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|reason| !reason.is_empty())
                {
                    *reason_counts.entry(reason).or_default() += 1;
                }
            }
        }
        let mut top_reasons: Vec<(&str, usize)> = reason_counts.into_iter().collect();
        top_reasons.sort_by(|(left_reason, left_count), (right_reason, right_count)| {
            right_count
                .cmp(left_count)
                .then_with(|| left_reason.cmp(right_reason))
        });
        if !top_reasons.is_empty() {
            sections.push("### Top blocked reasons\n".to_string());
            for (reason, count) in top_reasons.iter().take(3) {
                sections.push(format!("- {} x{}\n", reason, count));
            }
        }
        sections.push("### Actions\n".to_string());
        let stale_threshold = chrono::Duration::hours(i64::from(thresholds.board_stale_hours));
        for card in &inputs.cards {
            if is_active_status(&card.status)
                && age_of(card, inputs.now).is_some_and(|age| age > stale_threshold)
            {
                sections.push(format!("review stale {}\n", card.id));
            }
        }
    } else if inputs.mode == ProjectBriefMode::Release {
        let mut issues: Vec<String> = Vec::new();
        if inputs.cards.is_empty() {
            issues.push("project has no cards to verify".to_string());
        }
        for card in &inputs.cards {
            if card.status.as_str() != DONE_STATUS {
                issues.push(format!("card {} is not done", card.id));
                continue;
            }
            let has_evidence = card
                .evidence
                .as_deref()
                .is_some_and(|evidence| !evidence.trim().is_empty());
            let has_acceptance = card
                .progress
                .is_some_and(|progress| progress.is_finite() && progress >= COMPLETE_PROGRESS);
            if !has_evidence || !has_acceptance {
                issues.push(format!(
                    "done card {} missing evidence or full progress",
                    card.id
                ));
            }
        }
        for risk in &inputs.risks {
            issues.push(format!(
                "card {} has {} risk: {}",
                risk.card_id,
                risk.kind.as_str(),
                risk.detail
            ));
        }
        if !inputs.risks.is_empty() {
            sections.push(format!("### Risks ({})\n", inputs.risks.len()));
            for risk in &inputs.risks {
                sections.push(format!(
                    "- `{}` {} ({}) — {}\n",
                    risk.card_id,
                    risk.kind.as_str(),
                    risk.severity.as_str(),
                    risk.detail
                ));
            }
        }
        if !issues.is_empty() {
            sections.push("NOT READY\n".to_string());
            for issue in &issues {
                sections.push(format!("- {issue}\n"));
            }
        } else {
            sections.push("READY\n".to_string());
        }
    }

    Brief {
        kind: BriefKind::Project,
        text: sections.join("\n"),
        buffered_count: 0,
        pending_count: 0,
        rendered_at: inputs.now.to_rfc3339(),
    }
}

fn render_status(
    inputs: &ProjectBriefInputs,
    open: &[&BoardCard],
    mut sections: Vec<String>,
) -> Brief {
    let thresholds = ProactiveConfig::default();
    let done_count = inputs
        .cards
        .iter()
        .filter(|card| card.status.as_str() == DONE_STATUS)
        .count();
    let blocked: Vec<&&BoardCard> = open
        .iter()
        .filter(|card| card.status.as_str() == BLOCKED_STATUS)
        .collect();
    let deadline_window = chrono::Duration::hours(i64::from(thresholds.board_deadline_hours));
    let due_soon: Vec<&&BoardCard> = open
        .iter()
        .filter(|card| {
            card.deadline
                .as_deref()
                .and_then(parse_deadline)
                .is_some_and(|deadline| deadline - inputs.now <= deadline_window)
        })
        .collect();

    sections.push(format!(
        "### Summary\n- Open cards: {}\n- Done cards: {}\n- Blocked cards: {}\n- Due soon: {}\n",
        open.len(),
        done_count,
        blocked.len(),
        due_soon.len()
    ));

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for card in open {
        *counts.entry(card.status.as_str()).or_default() += 1;
    }
    let mut section = format!("### In flight ({})\n", open.len());
    if counts.is_empty() {
        section.push_str("- None recorded\n");
    } else {
        for (status, count) in &counts {
            section.push_str(&format!("- {status}: {count}\n"));
        }
    }
    sections.push(section);

    let mut section = format!("### Blocked ({})\n", blocked.len());
    if blocked.is_empty() {
        section.push_str("- None recorded\n");
    } else {
        for card in &blocked {
            let reason = card
                .blocked_reason
                .as_deref()
                .unwrap_or("no reason recorded");
            section.push_str(&format!(
                "- **{}** (`{}`) — {reason}\n",
                card.title, card.id
            ));
        }
    }
    sections.push(section);

    let mut section = format!("### Due soon ({})\n", due_soon.len());
    if due_soon.is_empty() {
        section.push_str("- None recorded\n");
    } else {
        for card in &due_soon {
            let raw = card.deadline.as_deref().unwrap_or_default();
            section.push_str(&format!(
                "- **{}** (`{}`) — deadline {raw}\n",
                card.title, card.id
            ));
        }
    }
    sections.push(section);

    let mut section = format!("### Risks ({})\n", inputs.risks.len());
    if inputs.risks.is_empty() {
        section.push_str("- None recorded\n");
    } else {
        for risk in &inputs.risks {
            section.push_str(&format!(
                "- `{}` {} ({}) — {}\n",
                risk.card_id,
                risk.kind.as_str(),
                risk.severity.as_str(),
                risk.detail
            ));
        }
    }
    sections.push(section);

    Brief {
        kind: BriefKind::Project,
        text: sections.join("\n"),
        buffered_count: 0,
        pending_count: 0,
        rendered_at: inputs.now.to_rfc3339(),
    }
}

fn priority_rank(priority: &str) -> u8 {
    match priority.trim().to_ascii_lowercase().as_str() {
        "urgent" | "critical" => 0,
        "high" => 1,
        "medium" => 2,
        "low" => 3,
        _ => 4,
    }
}

fn is_active_status(status: &str) -> bool {
    matches!(status, "in_progress" | "review" | "testing" | "approval")
}

fn compare_deadlines(left: &BoardCard, right: &BoardCard) -> std::cmp::Ordering {
    let left_deadline = left.deadline.as_deref().and_then(parse_deadline);
    let right_deadline = right.deadline.as_deref().and_then(parse_deadline);
    match (left_deadline, right_deadline) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn compare_updated_at(left: &BoardCard, right: &BoardCard) -> std::cmp::Ordering {
    let left_updated_at = parse_timestamp(&left.updated_at);
    let right_updated_at = parse_timestamp(&right.updated_at);
    match (left_updated_at, right_updated_at) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn is_within_window(age: Option<chrono::Duration>, window: chrono::Duration) -> bool {
    age.is_some_and(|age| age >= chrono::Duration::zero() && age <= window)
}

fn age_of(card: &BoardCard, now: DateTime<Utc>) -> Option<chrono::Duration> {
    timestamp_age(&card.updated_at, now)
}

fn timestamp_age(value: &str, now: DateTime<Utc>) -> Option<chrono::Duration> {
    let updated_at = parse_timestamp(value)?;
    Some(now.signed_duration_since(updated_at))
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

/// Resolve an IANA timezone name the same way the scheduler cron engine
/// does: `chrono_tz` parsing, with an empty or `UTC` name meaning UTC. An
/// empty name or UTC never fails; any other name either parses or is
/// reported so the caller can refuse to fire rather than guess a zone.
fn resolve_timezone(timezone: &str) -> Result<chrono_tz::Tz, String> {
    let trimmed = timezone.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("utc") {
        return Ok(chrono_tz::Tz::UTC);
    }
    trimmed
        .parse::<chrono_tz::Tz>()
        .map_err(|error| format!("unknown timezone `{trimmed}`: {error}"))
}

/// The local date of `now` in `timezone`, as `YYYY-MM-DD`. `None` only when
/// the timezone name does not resolve.
pub(crate) fn local_date_string(now: DateTime<Utc>, timezone: &str) -> Option<String> {
    let tz = resolve_timezone(timezone).ok()?;
    Some(now.with_timezone(&tz).date_naive().to_string())
}

/// True when the project standup is due at `now` for wall-clock `time` read
/// in the IANA `timezone`, given the local date the standup last delivered
/// on (`last_delivered_local_date`, in that same timezone).
///
/// Due once per local day: the slot must have passed today and nothing may
/// have delivered on today's local date yet. The midnight wrap is caught
/// up: in the first hour after midnight, a standup last delivered on an
/// earlier local date is due rather than missed (a late-evening slot whose
/// tick was down has already passed). An unparseable time or timezone is
/// never due; the configuration is refused, not guessed.
pub fn project_standup_due(
    now: DateTime<Utc>,
    time: &str,
    timezone: &str,
    last_delivered_local_date: Option<&str>,
) -> bool {
    let Some(slot) = parse_hhmm(time) else {
        return false;
    };
    let tz = match resolve_timezone(timezone) {
        Ok(tz) => tz,
        Err(error) => {
            tracing::warn!("{error}; project standup is not due");
            return false;
        }
    };
    let local = now.with_timezone(&tz);
    let today = local.date_naive().to_string();
    if last_delivered_local_date == Some(today.as_str()) {
        return false;
    }
    let minute_of_day = local.hour() * 60 + local.minute();
    if minute_of_day >= slot {
        return true;
    }
    last_delivered_local_date.is_some_and(|last| last < today.as_str())
        && minute_of_day < MIDNIGHT_CATCH_UP_MINUTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardCard;
    use crate::brief::BriefKind;
    use chrono::{TimeZone, Utc};

    fn card_in(status: &str, id: &str) -> BoardCard {
        base_card(id, status, Utc::now() - chrono::Duration::hours(100))
    }

    fn stale_card(id: &str, hours_old: i64) -> BoardCard {
        base_card(
            id,
            "in_progress",
            Utc::now() - chrono::Duration::hours(hours_old),
        )
    }

    fn due_soon_card(id: &str, hours_until_due: i64) -> BoardCard {
        let now = Utc::now();
        let mut card = base_card(id, "in_progress", now);
        card.deadline = Some((now + chrono::Duration::hours(hours_until_due)).to_rfc3339());
        card
    }

    fn base_card(id: &str, status: &str, updated_at: chrono::DateTime<Utc>) -> BoardCard {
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
            created_at: updated_at.to_rfc3339(),
            updated_at: updated_at.to_rfc3339(),
        }
    }

    fn empty_project(mode: ProjectBriefMode) -> ProjectBriefInputs {
        ProjectBriefInputs {
            mode,
            project_id: "p1".into(),
            project_name: "Checkout".into(),
            cards: Vec::new(),
            risks: Vec::new(),
            now: Utc::now(),
        }
    }

    #[test]
    fn standup_lists_moved_stuck_and_due_cards_per_project() {
        let inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Standup,
            project_id: "p1".into(),
            project_name: "Checkout".into(),
            cards: vec![
                card_in("review", "c1"),
                stale_card("c2", 100),
                due_soon_card("c3", 12),
            ],
            risks: Vec::new(),
            now: Utc::now(),
        };
        let brief = render(&inputs);
        assert_eq!(brief.kind, BriefKind::Project);
        assert!(brief.text.contains("## Project standup - Checkout"));
        assert!(brief.text.contains("Stuck in review"));
        assert!(brief.text.contains("c3"));
    }

    #[test]
    fn project_status_renders_summary_in_flight_blocked_due_soon_and_risks() {
        let now = Utc::now();
        let mut blocked = base_card("c-blocked", "blocked", now);
        blocked.blocked_reason = Some("waiting on vendor API".to_string());
        let mut due = due_soon_card("c-due", 12);
        due.updated_at = now.to_rfc3339();
        let done = base_card("c-done", "done", now);
        let inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Status,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![blocked, due, done],
            risks: Vec::new(),
            now,
        };
        let brief = render(&inputs);
        assert_eq!(brief.kind, BriefKind::Project);
        assert!(brief.text.contains("## Project status - p1"));
        assert!(brief.text.contains("### Summary"));
        assert!(brief.text.contains("- Open cards: 2"));
        assert!(brief.text.contains("- Done cards: 1"));
        assert!(brief.text.contains("### In flight (2)"));
        assert!(brief.text.contains("- blocked: 1"));
        assert!(brief.text.contains("- in_progress: 1"));
        assert!(brief.text.contains("### Blocked (1)"));
        assert!(brief.text.contains("waiting on vendor API"));
        assert!(brief.text.contains("### Due soon (1)"));
        assert!(brief.text.contains("c-due"));
        assert!(brief.text.contains("### Risks (0)"));
        assert!(brief.text.contains("- None recorded"));
    }

    #[test]
    fn planning_orders_cards_by_priority_then_deadline() {
        let now = Utc::now();
        let mut urgent = base_card("urgent", "todo", now);
        urgent.priority = "urgent".to_string();
        let mut high = base_card("high", "todo", now);
        high.priority = "high".to_string();
        let mut medium = base_card("medium", "todo", now);
        medium.priority = "medium".to_string();
        medium.deadline = Some((now + chrono::Duration::days(2)).to_rfc3339());
        let mut low_later = base_card("low-later", "todo", now);
        low_later.priority = "low".to_string();
        low_later.deadline = Some((now + chrono::Duration::days(3)).to_rfc3339());
        let mut low_sooner = base_card("low-sooner", "todo", now);
        low_sooner.priority = "low".to_string();
        low_sooner.deadline = Some((now + chrono::Duration::days(1)).to_rfc3339());
        let inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Planning,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![low_later, medium, low_sooner, high, urgent],
            risks: Vec::new(),
            now,
        };

        let text = render(&inputs).text;
        let proposal = text.split_once("### Proposed for the next cycle");
        assert!(
            proposal.is_some(),
            "the planning section is present: {text}"
        );
        if let Some((_, proposal)) = proposal {
            let urgent_position = proposal.find("(`urgent`)");
            let high_position = proposal.find("(`high`)");
            let medium_position = proposal.find("(`medium`)");
            let low_position = proposal.find("(`low-sooner`)");
            assert!(matches!(
                (urgent_position, high_position, medium_position, low_position),
                (Some(urgent), Some(high), Some(medium), Some(low))
                    if urgent < high && high < medium && medium < low
            ));
            assert!(!proposal.contains("(`low-later`)"));
            assert!(proposal.contains("Over capacity: 1"));
        }
    }

    #[test]
    fn retrospective_counts_canonical_statuses_and_real_timestamps() {
        let now = Utc::now();
        let mut created = base_card("created", "todo", now - chrono::Duration::hours(1));
        let mut completed = base_card("completed", "done", now - chrono::Duration::hours(2));
        completed.created_at = (now - chrono::Duration::days(20)).to_rfc3339();
        let mut blocked = base_card("blocked", "blocked", now - chrono::Duration::hours(3));
        blocked.created_at = (now - chrono::Duration::days(20)).to_rfc3339();
        blocked.blocked_reason = Some("waiting on vendor".to_string());
        let old = base_card("old", "in_progress", now - chrono::Duration::days(20));
        created.created_at = (now - chrono::Duration::hours(1)).to_rfc3339();
        let inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Retro,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![created, completed, blocked, old],
            risks: Vec::new(),
            now,
        };

        let text = render(&inputs).text;
        assert!(text.contains("- Created: 1"));
        assert!(text.contains("- Done cards updated in window: 1"));
        assert!(text.contains("- Blocked: 1"));
        assert!(text.contains("- Open: 1"));
        assert!(text.contains("waiting on vendor x1"));
        assert!(text.contains("review stale old"));
    }

    #[test]
    fn release_readiness_requires_done_cards_with_evidence_and_full_progress() {
        let now = Utc::now();
        let todo = base_card("todo", "todo", now);
        let todo_inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Release,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![todo],
            risks: Vec::new(),
            now,
        };
        assert!(render(&todo_inputs).text.contains("card todo is not done"));

        let mut done = base_card("done", "done", now);
        done.evidence = Some("reviewed acceptance evidence".to_string());
        done.progress = Some(1.0);
        let ready_inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Release,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![done.clone()],
            risks: Vec::new(),
            now,
        };
        assert!(render(&ready_inputs).text.contains("READY"));

        let risk_inputs = ProjectBriefInputs {
            mode: ProjectBriefMode::Release,
            project_id: "p1".into(),
            project_name: "p1".into(),
            cards: vec![done],
            risks: vec![ProjectRisk {
                card_id: "done".to_string(),
                kind: RiskKind::Stalled,
                detail: "unresolved risk".to_string(),
                severity: crate::signal::Severity::Notable,
            }],
            now,
        };
        let text = render(&risk_inputs).text;
        assert!(text.contains("NOT READY"));
        assert!(text.contains("unresolved risk"));
    }

    #[test]
    fn an_empty_project_standup_says_so_instead_of_inventing_work() {
        let brief = render(&empty_project(ProjectBriefMode::Standup));
        assert!(brief.text.contains("No open cards."));
    }

    #[test]
    fn project_standup_is_due_once_per_local_day() -> Result<(), &'static str> {
        let at = |h: u32, m: u32| {
            Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0)
                .single()
                .ok_or("invalid test timestamp")
        };
        assert!(!project_standup_due(at(8, 59)?, "09:00", "UTC", None));
        assert!(project_standup_due(at(9, 0)?, "09:00", "UTC", None));
        assert!(!project_standup_due(
            at(9, 30)?,
            "09:00",
            "UTC",
            Some("2026-12-23")
        ));
        assert!(project_standup_due(
            at(0, 10)?,
            "09:00",
            "UTC",
            Some("2026-12-22")
        ));
        Ok(())
    }

    #[test]
    fn a_midnight_wrap_time_is_not_missed() -> Result<(), &'static str> {
        let at = |h: u32, m: u32| {
            Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0)
                .single()
                .ok_or("invalid test timestamp")
        };
        assert!(project_standup_due(at(23, 31)?, "23:30", "UTC", None));
        assert!(project_standup_due(
            at(0, 5)?,
            "23:30",
            "UTC",
            Some("2026-12-22")
        ));
        Ok(())
    }

    #[test]
    fn project_brief_modes_round_trip() {
        for mode in [
            ProjectBriefMode::Standup,
            ProjectBriefMode::Status,
            ProjectBriefMode::Risk,
            ProjectBriefMode::Planning,
            ProjectBriefMode::Retro,
            ProjectBriefMode::Release,
        ] {
            assert_eq!(ProjectBriefMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(
            ProjectBriefMode::parse("standup"),
            Some(ProjectBriefMode::Standup)
        );
        assert_eq!(ProjectBriefMode::parse("lunch"), None);
    }
}
