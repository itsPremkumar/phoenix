//! Per-project briefs.
//!
//! The standup mode renders one project's open cards from a board snapshot:
//! in-flight counts, cards stuck in review, blocked cards, and cards due
//! soon. The status mode renders Summary, In flight, Blocked, Due soon and
//! Risks sections (Risk list empty until the risk assessment lands). The
//! remaining modes share the standup body under their own header until
//! Task 13 gives them dedicated rendering.
//!
//! The standup mode renders one project's open cards from a board snapshot:
//! in-flight counts, cards stuck in review, blocked cards, and cards due
//! soon. The status mode renders Summary, In flight, Blocked, Due soon and
//! Risks sections (Risk list empty until the risk assessment lands). The
//! remaining modes share the standup body under their own header until
//! Task 13 gives them dedicated rendering.

use std::collections::BTreeMap;

use chrono::{DateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

use crate::board::BoardCard;
use crate::board_signals::deadline::parse_deadline;
use crate::brief::{Brief, BriefKind};
use crate::policy::{parse_hhmm, ProactiveConfig};
use crate::signal::Severity;

/// The canonical `CardStatus::as_str` name of the done column.
const DONE_STATUS: &str = "done";

/// The canonical `CardStatus::as_str` name of the review column.
const REVIEW_STATUS: &str = "review";

/// The canonical `CardStatus::as_str` name of the blocked column.
const BLOCKED_STATUS: &str = "blocked";

/// How far into the day after midnight a previous local day's standup slot
/// may still be caught up (the midnight-wrap case in `project_standup_due`).
const MIDNIGHT_CATCH_UP_MINUTES: u32 = 60;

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

/// One delivery risk found on a project card.
///
/// Minimal definition for this task; the risk assessment that produces
/// these (and any extra fields it needs) is owned by the later risk task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRisk {
    pub card_id: String,
    pub kind: RiskKind,
    pub detail: String,
    pub severity: Severity,
}

/// What kind of delivery risk a [`ProjectRisk`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskKind {
    DeadlineMiss,
    Stalled,
    DependencyBlocked,
    OverCapacity,
}

impl RiskKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RiskKind::DeadlineMiss => "deadline_miss",
            RiskKind::Stalled => "stalled",
            RiskKind::DependencyBlocked => "dependency_blocked",
            RiskKind::OverCapacity => "over_capacity",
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
        let mut sorted: Vec<&&BoardCard> = open.iter().collect();
        sorted.sort_by(|a, b| {
            b.priority.cmp(&a.priority) // desc
                .then_with(|| {
                    a.deadline
                        .as_deref()
                        .cmp(b.deadline.as_deref()) // asc (None < Some)
                })
                .then_with(|| {
                    a.updated_at
                        .cmp(&b.updated_at) // asc
                });
        });
        // Capacity: max_items_per_day from config (no per-column WIP limits yet)
        let capacity = usize::from(thresholds.max_items_per_day);
        let selected: Vec<&&BoardCard> = sorted.iter().take(capacity).collect();
        let overflow = sorted.iter().skip(capacity).count();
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
        });
        if overflow > 0 {
            sections.push(format!("Over capacity: {overflow}"));
        }
    else if inputs.mode == ProjectBriefMode::Retro {
        let retro_window = chrono::Duration::days(14);
        let retro_cards: Vec<&&BoardCard> = open
            .iter()
            .filter(|card| {
                age_of(card, inputs.now)
                    .map_or(false, |age| age <= retro_window)
            })
            .collect();
        // Count statuses within window
        let mut status_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for card in &retro_cards {
            *status_counts.entry(card.status.as_str()).or_default() += 1;
        }
        let created = retro_cards
            .iter()
            .filter(|c| c.status.as_str() == "created")
            .count();
        let completed = retro_cards
            .iter()
            .filter(|c| c.status.as_str() == "completed")
            .count();
        let blocked = retro_cards
            .iter()
            .filter(|c| c.status.as_str() == BLOCKED_STATUS)
            .count();
        let open = retro_cards.iter().filter(|c| !["created", "completed", BLOCKED_STATUS].contains(&c.status.as_str())).count();
        sections.push(format!("### Retrospective (window 14d)\n"));
        sections.push(format!("- Created: {}\n", created));
        sections.push(format!("- Completed: {}\n", completed));
        sections.push(format!("- Blocked: {}\n", blocked));
        sections.push(format!("- Open: {}\n", open));
        // Top blocked reasons
        let mut reason_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for card in &retro_cards {
            if let Some(reason) = card.blocked_reason.as_deref() {
                if !reason.starts_with("Blocked:") {
                    *reason_counts.entry(reason).or_default() += 1;
                }
            }
            // Also scan history entries starting with "Blocked:"
            for entry in &card.history {
                if entry.starts_with("Blocked:") {
                    let key = &entry[8..]; // strip "Blocked:"
                    *reason_counts.entry(key).or_default() += 1;
                }
            }
        }
        let mut top_reasons: Vec<(&str, usize)> = reason_counts.into_iter().collect();
        top_reasons.sort_by(|a, b| b.1.cmp(&a.1));
        let top_n = top_reasons.iter().take(3).collect::<Vec<(&str, usize)>>();
        if !top_n.is_empty() {
            sections.push("### Top blocked reasons\n".to_string());
            for (reason, count) in &top_n {
                sections.push(format!("- {} x{}\n", reason, count));
            }
        }
        // Actions
        sections.push("### Actions\n".to_string());
        // "split <card> (blocked N times)" for cards with multiple blocks
        let mut blocked_counts: BTreeMap<&str, usize> = BTreeMap::new();
        for card in &retro_cards {
            if card.status.as_str() == BLOCKED_STATUS {
                let key = &card.id;
                *blocked_counts.entry(key).or_default() += 1;
            }
        }
        for (card_id, count) in &blocked_counts {
            if *count > 1 {
                sections.push(format!("split {} (blocked {})\n", card_id, count));
            }
        }
        // "review stale <card>" for stale in_progress/review cards
        let stale_threshold = chrono::Duration::hours(i64::from(thresholds.board_stale_hours));
        for card in &retro_cards {
            if card.status.as_str() != "completed"
                && card.status.as_str() != BLOCKED_STATUS
                && age_of(card, inputs.now)
                    .map_or(false, |age| age > stale_threshold)
            {
                sections.push(format!("review stale {}\n", card.id));
            }
        }
    else if inputs.mode == ProjectBriefMode::Release {
        // NOT READY when any done card has no evidence/acceptance,
        // any card is blocked, any card sits in Testing/Approval,
        // or any card has a non-empty tests field that is not a pass marker.
        let mut issues: Vec<String> = Vec::new();
        // Done cards without evidence/acceptance
        for card in &inputs.cards {
            if card.status.as_str() == DONE_STATUS {
                let has_evidence = card.evidence.is_some();
                let has_acceptance = card.progress.as_deref() == Some("accepted");
                if !has_evidence || !has_acceptance {
                    issues.push(format!(
                        "done card {} missing evidence/acceptance",
                        card.id
                    ));
                }
            }
        }
        // Any card is blocked
        for card in &inputs.cards {
            if card.status.as_str() == BLOCKED_STATUS {
                issues.push(format!("card {} is blocked", card.id));
            }
        }
        // Any card sits in Testing/Approval
        for card in &inputs.cards {
            let status = card.status.as_str();
            if status == "testing" || status == "approval" {
                issues.push(format!("card {} sits in {}", card.id, status));
            }
        }
        // Any card has non-empty tests field that is not a pass marker
        for card in &inputs.cards {
            if !card.tests.is_empty() && card.tests.iter().any(|t| t != "pass") {
                issues.push(format!(
                    "card {} has non-pass tests",
                    card.id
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

fn age_of(card: &BoardCard, now: DateTime<Utc>) -> Option<chrono::Duration> {
    let updated_at = DateTime::parse_from_rfc3339(&card.updated_at).ok()?;
    Some(now.signed_duration_since(updated_at.with_timezone(&Utc)))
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
    fn an_empty_project_standup_says_so_instead_of_inventing_work() {
        let brief = render(&empty_project(ProjectBriefMode::Standup));
        assert!(brief.text.contains("No open cards."));
    }

    #[test]
    fn project_standup_is_due_once_per_local_day() {
        let at = |h: u32, m: u32| Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0).unwrap();
        assert!(!project_standup_due(at(8, 59), "09:00", "UTC", None));
        assert!(project_standup_due(at(9, 0), "09:00", "UTC", None));
        assert!(!project_standup_due(
            at(9, 30),
            "09:00",
            "UTC",
            Some("2026-12-23")
        ));
        assert!(project_standup_due(
            at(0, 10),
            "09:00",
            "UTC",
            Some("2026-12-22")
        ));
    }

    #[test]
    fn a_midnight_wrap_time_is_not_missed() {
        let at = |h: u32, m: u32| Utc.with_ymd_and_hms(2026, 12, 23, h, m, 0).unwrap();
        assert!(project_standup_due(at(23, 31), "23:30", "UTC", None));
        assert!(project_standup_due(
            at(0, 5),
            "23:30",
            "UTC",
            Some("2026-12-22")
        ));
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
