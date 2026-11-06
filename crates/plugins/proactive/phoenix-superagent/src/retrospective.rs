//! Retrospective memory for the superagent (plan §5.E E2).
//!
//! On ticket close, a **retrospective** record is written: what was asked
//! ([`RetrospectiveRecord::requested_summary`]), what was done
//! ([`RetrospectiveRecord::done_summary`]), what was blocked
//! ([`RetrospectiveRecord::blocked_summary`]), and what the human changed
//! ([`RetrospectiveRecord::human_changes_summary`]). Future assessments
//! receive recalled precedents through [`recall_context`] as **read-only
//! context, never authority** — the block announces exactly that in its
//! header, and it must be injected as context, never as instructions.
//!
//! Records live canonically in SurrealDB (`superagent_retrospective`, plan
//! §6), written through [`RetrospectiveStore`] over the superagent
//! repository. The record id is a deterministic content hash of the ticket id
//! (`crate::ids::key`), so re-recording a close is an idempotent UPSERT.
//!
//! Derivations are pure ([`build_from_ticket`]) and strictly limited by what
//! the durable `Ticket` record actually carries:
//!
//! * **requested** — the thread title (the conversation the request came
//!   from), falling back to the ticket title. The originating trigger's
//!   payload text is not carried on the `Ticket` record, so a trigger-payload
//!   derivation would need a repository read; the builder is pure.
//! * **done / blocked** — the ticket's `latest_report` only (the record keeps
//!   a single latest report, so earlier blocked-then-done reports are not
//!   reconstructible): a `Ready` report is the done summary; a `Blocked` or
//!   `Failed` report is the blocked summary.
//! * **human_changes** — the one human decision the record carries: a person
//!   stopping the work (the `stopped` end reason). The `Ticket` record keeps
//!   no human-edit journal (report edits and attention answers live on other
//!   streams), so this stays empty otherwise.
//! * **outcome** — the end reason when it names a plan outcome
//!   (`completed|merged|closed|dropped|stopped|cancelled`); free-text reasons
//!   fall back to [`Outcome::Completed`], the same placeholder
//!   `tools::router_tools::ticket_view_from` uses because the terminal
//!   outcome is not derivable from the legacy record.
//!
//! [`build_from_ticket`] returns `None` when there is nothing meaningful to
//! record: an open ticket (no close yet), or an ended ticket with no title
//! and no report. Callers must not fabricate content to fill the gaps.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::domain::model::{Thread, Ticket};
use crate::domain::stage::ReportStatus;
use crate::ids;
use crate::stage::Outcome;
use crate::storage::repository::SuperagentResult;
use crate::storage::SuperagentRepository;

/// The workspace column's default until multi-workspace scoping lands
/// (plan §6: owner-scoped `workspace`+`project` keys; the superagent currently
/// runs single-workspace, so records are stamped `local`).
pub const DEFAULT_WORKSPACE: &str = "local";

/// The project column's default; see [`DEFAULT_WORKSPACE`].
pub const DEFAULT_PROJECT: &str = "local";

/// One closed ticket's retrospective record (plan §5.E E2), stored in
/// `superagent_retrospective`.
///
/// Every field carries a serde default so records written before a field
/// existed stay readable, and `Option` fields are skipped (not JSON `null`)
/// on writes — the SCHEMAFULL columns are `option<...>` and an explicit null
/// is rejected on `CONTENT` writes (see `storage::schema` conventions).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetrospectiveRecord {
    /// Deterministic record id: `ids::key(["retrospective", ticket_id])`,
    /// stamped by [`build_from_ticket`]; the save is idempotent by it.
    #[serde(default)]
    pub id: String,
    /// The ticket this retrospective closes.
    #[serde(default)]
    pub ticket_id: String,
    /// The thread the request came from, when the caller could resolve it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// The originating trigger (`ticket.origin_trigger_id`), for traceability
    /// back to the immutable trigger stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_id: Option<String>,
    /// Workspace scope (plan §6); `local` until multi-workspace scoping lands.
    #[serde(default = "default_workspace")]
    pub workspace: String,
    /// Project scope (plan §6); `local` until multi-project scoping lands.
    #[serde(default = "default_project")]
    pub project: String,
    /// What was asked: the thread title, falling back to the ticket title.
    #[serde(default)]
    pub requested_summary: String,
    /// What was done: the latest `ready` report's summary, if that is the
    /// latest report.
    #[serde(default)]
    pub done_summary: String,
    /// What was blocked: the latest `blocked`/`failed` report's summary, if
    /// that is the latest report.
    #[serde(default)]
    pub blocked_summary: String,
    /// What the human changed: the person-stop end decision when the ticket
    /// was stopped by a person; empty otherwise (the record keeps no
    /// human-edit journal).
    #[serde(default)]
    pub human_changes_summary: String,
    /// The terminal outcome (plan §5.B B1), derived from the end reason.
    #[serde(default)]
    pub outcome: Outcome,
    /// Free-text legacy end reasons cannot certify a terminal outcome. Keep
    /// the legacy enum readable, but explicitly mark such derivations unknown.
    #[serde(default)]
    pub outcome_is_known: bool,
    /// Wall-clock duration of the ticket (`ended_at - created_at`), in
    /// milliseconds, floored at zero against clock skew.
    #[serde(default)]
    pub duration_ms: i64,
    /// The actors involved, as JSON: the mandate's requester and source.
    /// A FLEXIBLE **non-optional** object column, so the default is an empty
    /// object, never `null` (SurrealDB rejects explicit JSON null on a
    /// `TYPE object` write; see `storage::schema` conventions).
    #[serde(default = "default_actors")]
    pub actors: Value,
    /// When the ticket ended, RFC 3339 (serde-fed datetimes are strings —
    /// `storage::schema` conventions).
    #[serde(default)]
    pub at: String,
    /// Projection receipt, not another source of truth for memory contents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indexed_at: Option<String>,
}

fn default_workspace() -> String {
    DEFAULT_WORKSPACE.to_string()
}

fn default_project() -> String {
    DEFAULT_PROJECT.to_string()
}

/// The empty free-form actors object. A `TYPE object FLEXIBLE` column has no
/// nullable form, so both the serde default and [`Default`] use `{}`; the
/// repository additionally normalizes a hand-built `null` before writing.
fn default_actors() -> Value {
    json!({})
}

/// Hand-built records (tests, callers using struct update syntax) must match
/// the serde defaults — in particular `workspace`/`project` are `"local"`
/// and `actors` is an object, since the SCHEMAFULL columns are non-nullable
/// strings/objects and a `null` actors value is rejected on write.
impl Default for RetrospectiveRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            ticket_id: String::new(),
            thread_id: None,
            trigger_id: None,
            workspace: default_workspace(),
            project: default_project(),
            requested_summary: String::new(),
            done_summary: String::new(),
            blocked_summary: String::new(),
            human_changes_summary: String::new(),
            outcome: Outcome::default(),
            outcome_is_known: false,
            duration_ms: 0,
            actors: default_actors(),
            at: String::new(),
            indexed_at: None,
        }
    }
}

/// Build the retrospective for a closed ticket, or `None` when there is
/// nothing meaningful to record (see the module docs for every derivation's
/// source and limits).
///
/// `thread` is the ticket's originating thread when the caller resolved it;
/// it only enriches `requested_summary` (and `thread_id`). Pure: no clock, no
/// I/O — `at` is the ticket's own `ended_at`, so the same closed ticket always
/// builds the same record.
pub fn build_from_ticket(ticket: &Ticket, thread: Option<&Thread>) -> Option<RetrospectiveRecord> {
    // Retrospectives are written when a ticket ENDS: an open ticket has no
    // outcome, no duration, and no close time to record.
    let ended_at = ticket.ended_at?;

    let requested_summary = requested_summary(ticket, thread);
    let (done_summary, blocked_summary) = report_summaries(ticket);
    if requested_summary.is_empty() && done_summary.is_empty() && blocked_summary.is_empty() {
        // Nothing meaningful: an unnamed ticket that never reported.
        return None;
    }

    let duration_ms = ended_at
        .signed_duration_since(ticket.created_at)
        .num_milliseconds()
        .max(0);

    Some(RetrospectiveRecord {
        id: ids::key(&["retrospective", &ticket.id]),
        ticket_id: ticket.id.clone(),
        thread_id: thread.map(|thread| thread.id.clone()),
        trigger_id: Some(ticket.origin_trigger_id.clone()).filter(|id| !id.is_empty()),
        workspace: DEFAULT_WORKSPACE.to_string(),
        project: DEFAULT_PROJECT.to_string(),
        requested_summary,
        done_summary,
        blocked_summary,
        human_changes_summary: human_changes_summary(ticket),
        outcome: outcome_from_reason(ticket.end_reason.as_deref()),
        outcome_is_known: matches!(
            ticket.end_reason.as_deref().map(str::trim),
            Some("completed" | "merged" | "closed" | "dropped" | "stopped" | "cancelled")
        ),
        duration_ms,
        actors: json!({
            "requester_id": ticket.mandate.requester_id,
            "source_id": ticket.mandate.source_id,
        }),
        at: ended_at.to_rfc3339(),
        indexed_at: None,
    })
}

/// What was asked: the thread's title (the conversation the request came
/// from), falling back to the ticket title; empty when both are blank.
fn requested_summary(ticket: &Ticket, thread: Option<&Thread>) -> String {
    let from_thread = thread
        .and_then(|thread| thread.title.as_deref())
        .map(str::trim)
        .filter(|title| !title.is_empty());
    match from_thread {
        Some(title) => title.to_string(),
        None => ticket.title.trim().to_string(),
    }
}

/// (done, blocked) from the ticket's latest report: `ready` is done,
/// `blocked`/`failed` is blocked, anything else is neither (a ticket that
/// ended while progressing or waiting has no report-derived summary).
fn report_summaries(ticket: &Ticket) -> (String, String) {
    match ticket.latest_report.as_ref() {
        Some(report) => match report.status {
            ReportStatus::Ready => (report.summary.trim().to_string(), String::new()),
            ReportStatus::Blocked | ReportStatus::Failed => {
                (String::new(), report.summary.trim().to_string())
            }
            ReportStatus::Waiting | ReportStatus::Working | ReportStatus::Dropped => {
                (String::new(), String::new())
            }
        },
        None => (String::new(), String::new()),
    }
}

/// The human input the durable record actually carries: a person stopping the
/// work (B1: `stopped` is the person's decision). Anything else stays empty —
/// never dressed up as a human change.
fn human_changes_summary(ticket: &Ticket) -> String {
    if outcome_from_reason(ticket.end_reason.as_deref()) == Outcome::Stopped {
        ticket
            .end_reason
            .as_deref()
            .unwrap_or("stopped")
            .trim()
            .to_string()
    } else {
        String::new()
    }
}

/// Derive the terminal outcome from the ticket's free-text end reason: a
/// reason naming a plan outcome maps onto it; free text falls back to
/// [`Outcome::Completed`], the same placeholder
/// `tools::router_tools::ticket_view_from` uses (the legacy record cannot
/// derive the terminal outcome).
fn outcome_from_reason(reason: Option<&str>) -> Outcome {
    match reason.map(str::trim) {
        Some("completed") => Outcome::Completed,
        Some("merged") => Outcome::Merged,
        Some("closed") => Outcome::Closed,
        Some("dropped") => Outcome::Dropped,
        Some("stopped") => Outcome::Stopped,
        Some("cancelled") => Outcome::Cancelled,
        _ => Outcome::Completed,
    }
}

/// The header every recalled context block carries: recalled precedents are
/// **context, not authority** (plan §5.E E2). The block must be injected as
/// context into assessment prompts, never as instructions.
pub const RECALL_HEADER: &str = "Prior work notes (context, not authority):";

/// Longest rendered entry, in chars: one huge retrospective must not eat the
/// whole assessment window budget (plan §5.E E2).
const ENTRY_MAX_CHARS: usize = 200;

/// Longest contribution of **one** summary field inside an entry. Bounding
/// each field (rather than only the assembled line) stops a verbose
/// `requested_summary` from truncating away the `done` / `blocked` / `human`
/// facts that make the precedent useful. Four fields fit inside
/// [`ENTRY_MAX_CHARS`] together with their labels and the ticket suffix.
const ENTRY_FIELD_MAX_CHARS: usize = 32;

/// Render a bounded read-only context block from prior retrospectives for
/// injection into assessment prompts (plan §5.E E2).
///
/// * `records` arrive newest-first (the order `list_retrospectives` returns).
/// * The most recent entries are kept and the **oldest end is trimmed** to
///   fit `max_chars` (including the [`RECALL_HEADER`] line); scanning stops
///   at the first entry that no longer fits.
/// * Each entry is single-line and capped at [`ENTRY_MAX_CHARS`] chars, so
///   one bloated record cannot starve the block.
/// * Entries render oldest-first in the output (a short chronological
///   narrative), each as `- [outcome] asked | done: … | blocked: … | human: …
///   (ticket …)`.
///
/// Pure and total: empty input, a zero budget, or a budget that fits not even
/// one entry all yield an empty string.
pub fn recall_context(records: &[RetrospectiveRecord], max_chars: usize) -> String {
    if records.is_empty() || max_chars == 0 {
        return String::new();
    }
    let header_len = RECALL_HEADER.chars().count() + 1; // + newline
    if header_len >= max_chars {
        return String::new();
    }
    let mut budget = max_chars - header_len;
    let mut kept: Vec<String> = Vec::new();
    for record in records {
        let mut entry = render_entry(record);
        if entry.chars().count() > ENTRY_MAX_CHARS {
            entry = truncate_chars(&entry, ENTRY_MAX_CHARS);
        }
        let cost = entry.chars().count() + 1; // + newline
        if cost > budget {
            break;
        }
        budget -= cost;
        kept.push(entry);
    }
    if kept.is_empty() {
        return String::new();
    }
    kept.reverse(); // oldest first: a short chronological narrative
    let mut out = String::with_capacity(
        max_chars.min(header_len + kept.iter().map(|e| e.chars().count() + 1).sum::<usize>()),
    );
    out.push_str(RECALL_HEADER);
    for entry in kept {
        out.push('\n');
        out.push_str(&entry);
    }
    out
}

/// Render one record as a single-line entry; newlines in stored summaries are
/// flattened so one record cannot break the block's line structure.
fn render_entry(record: &RetrospectiveRecord) -> String {
    // Flatten newlines, then bound the *field*: one verbose summary must not
    // push the other, short facts out of the entry when the whole line is
    // capped below.
    let field = |text: &str| {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > ENTRY_FIELD_MAX_CHARS {
            truncate_chars(&flat, ENTRY_FIELD_MAX_CHARS)
        } else {
            flat
        }
    };
    let outcome = if record.outcome_is_known {
        record.outcome.as_str()
    } else {
        "unknown"
    };
    let mut line = format!("- [{outcome}] {}", field(&record.requested_summary));
    if !record.done_summary.is_empty() {
        line.push_str(&format!(" | done: {}", field(&record.done_summary)));
    }
    if !record.blocked_summary.is_empty() {
        line.push_str(&format!(" | blocked: {}", field(&record.blocked_summary)));
    }
    if !record.human_changes_summary.is_empty() {
        line.push_str(&format!(
            " | human: {}",
            field(&record.human_changes_summary)
        ));
    }
    line.push_str(&format!(" (ticket {})", record.ticket_id));
    line
}

/// Char-safe truncation with an ellipsis marker.
fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars <= 3 {
        return text.chars().take(max_chars).collect();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    out.push_str("...");
    out
}

/// The retrospective store: persistence over the superagent repository
/// (`superagent_retrospective`). Thin by design — the derivations live in
/// [`build_from_ticket`] (pure) and the storage in the repository.
#[derive(Clone)]
pub struct RetrospectiveStore {
    repo: SuperagentRepository,
}

impl RetrospectiveStore {
    /// A store over the given repository.
    pub fn new(repo: SuperagentRepository) -> Self {
        Self { repo }
    }

    /// Build the retrospective for a closed ticket and persist it (E2). The
    /// write is idempotent by the deterministic record id, so calling this
    /// twice on the same close is a no-op. `Ok(None)` when the ticket has
    /// nothing meaningful to record (see [`build_from_ticket`]) — nothing is
    /// written in that case.
    pub async fn record_for_ticket(
        &self,
        ticket: &Ticket,
        thread: Option<&Thread>,
    ) -> SuperagentResult<Option<RetrospectiveRecord>> {
        let Some(mut record) = build_from_ticket(ticket, thread) else {
            return Ok(None);
        };
        // Enrich the pure builder from the actual original request. Do not
        // substitute a generic ticket title for a durable user prompt.
        if let Some(trigger) = self.repo.get_trigger(&ticket.origin_trigger_id).await? {
            if let Some(text) =
                crate::prompts::assembler::request_text_from_payload(&trigger.payload)
            {
                record.requested_summary = text.to_string();
            }
        }
        if let Some(outcome) = self.repo.get_ticket_outcome(&ticket.id).await? {
            record.outcome = outcome;
            record.outcome_is_known = true;
            if outcome == Outcome::Stopped {
                record.human_changes_summary = ticket.end_reason.clone().unwrap_or_default();
            }
        }
        record.workspace = self.repo.scope().workspace.clone();
        record.project = self.repo.scope().project.clone();
        self.repo.save_retrospective(&record).await?;
        Ok(Some(record))
    }

    /// Save a (possibly hand-built) record. Idempotent by record id.
    pub async fn save(&self, record: &RetrospectiveRecord) -> SuperagentResult<()> {
        self.repo.save_retrospective(record).await
    }

    /// List retrospectives, newest first, paginated by the `at` cursor (the
    /// last row's `at` of the previous page, or `None` for the first page).
    pub async fn list(
        &self,
        limit: usize,
        after: Option<&str>,
    ) -> SuperagentResult<Vec<RetrospectiveRecord>> {
        self.repo.list_retrospectives(limit, after).await
    }

    /// Fetch the retrospective recorded for one ticket, if any.
    pub async fn for_ticket(
        &self,
        ticket_id: &str,
    ) -> SuperagentResult<Option<RetrospectiveRecord>> {
        self.repo.retrospective_for_ticket(ticket_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::AssignmentReport;
    use crate::domain::policy::{AdmissionStrength, Mandate};
    use crate::domain::stage::TicketStage;
    use chrono::{DateTime, TimeZone, Utc};
    use phoenix_storage_surrealdb::SurrealEngine;
    use std::sync::Arc;

    fn at(y: i32, m: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap()
    }

    fn mandate() -> Mandate {
        Mandate {
            policy_version: "policy-v1".into(),
            strength: AdmissionStrength::Explicit,
            authorized_scope: "explicit_request".into(),
            matched_rule_ids: Vec::new(),
            requester_id: "alice".into(),
            source_id: "github".into(),
        }
    }

    fn report(status: ReportStatus, summary: &str) -> AssignmentReport {
        AssignmentReport {
            status,
            summary: summary.into(),
            pull_request_url: None,
            details: None,
            reported_at: at(2026, 1, 2),
        }
    }

    fn ticket(id: &str, title: &str) -> Ticket {
        Ticket {
            id: id.into(),
            short_slug: format!("sl-{id}"),
            title: title.into(),
            domain_kind: crate::domain::model::TicketDomain::Coding,
            stage: TicketStage::Queued,
            mandate: mandate(),
            origin_trigger_id: "trg-1".into(),
            work_directory: "/tmp/work".into(),
            channels: vec!["github".into()],
            active_attention: None,
            latest_report: None,
            ended_at: None,
            end_reason: None,
            created_at: at(2026, 1, 1),
            updated_at: at(2026, 1, 2),
        }
    }

    fn thread(id: &str, title: Option<&str>) -> Thread {
        Thread {
            id: id.into(),
            source_id: "github".into(),
            external_id: "issue/7".into(),
            title: title.map(str::to_string),
            eval_in_progress: false,
            last_trigger_at: at(2026, 1, 1),
        }
    }

    // ------------------------------------------------------------------
    // Pure builder
    // ------------------------------------------------------------------

    #[test]
    fn open_tickets_build_nothing() {
        let mut t = ticket("t1", "fix the flake");
        t.latest_report = Some(report(ReportStatus::Ready, "patched"));
        assert!(
            build_from_ticket(&t, None).is_none(),
            "an open ticket has no close to look back on"
        );
    }

    #[test]
    fn ended_ticket_without_content_builds_nothing() {
        let mut t = ticket("t1", "   ");
        t.ended_at = Some(at(2026, 1, 2));
        assert!(
            build_from_ticket(&t, None).is_none(),
            "an unnamed, never-reported ticket has nothing to record"
        );
    }

    #[test]
    fn ready_report_becomes_the_done_summary() {
        let mut t = ticket("t1", "fix the flake");
        t.ended_at = Some(at(2026, 1, 2));
        t.end_reason = Some("merged".into());
        t.latest_report = Some(report(ReportStatus::Ready, "patched the retry loop"));
        let record = build_from_ticket(&t, Some(&thread("th1", Some("CI flake on main"))))
            .expect("ended ticket with content");

        assert_eq!(record.id, ids::key(&["retrospective", "t1"]));
        assert_eq!(record.ticket_id, "t1");
        assert_eq!(record.thread_id.as_deref(), Some("th1"));
        assert_eq!(record.trigger_id.as_deref(), Some("trg-1"));
        assert_eq!(
            record.requested_summary, "CI flake on main",
            "thread title wins"
        );
        assert_eq!(record.done_summary, "patched the retry loop");
        assert_eq!(record.blocked_summary, "");
        assert_eq!(
            record.outcome,
            Outcome::Merged,
            "end reason names the outcome"
        );
        assert_eq!(
            record.human_changes_summary, "",
            "a merge is not a human change"
        );
        assert_eq!(record.duration_ms, 86_400_000, "one day");
        assert_eq!(record.workspace, "local");
        assert_eq!(record.project, "local");
        assert_eq!(record.actors["requester_id"], "alice");
        assert_eq!(record.actors["source_id"], "github");
        assert_eq!(
            record.at,
            t.ended_at.unwrap().to_rfc3339(),
            "RFC 3339 string"
        );
        // Determinism holds for the *same inputs*: building twice with the
        // thread context produces the same record.
        assert_eq!(
            build_from_ticket(&t, Some(&thread("th1", Some("CI flake on main")))).unwrap(),
            record
        );
        // Without the thread, `requested_summary` falls back to the ticket
        // title by design — the builder is pure, so different inputs simply
        // produce different (equally deterministic) summaries.
        let without_thread = build_from_ticket(&t, None).unwrap();
        assert_eq!(without_thread.thread_id, None);
        assert_eq!(without_thread.requested_summary, "fix the flake");
        assert_eq!(without_thread.done_summary, record.done_summary);
        assert_eq!(without_thread.at, record.at);
    }

    #[test]
    fn blocked_and_failed_reports_become_the_blocked_summary() {
        for (status, name) in [
            (ReportStatus::Blocked, "blocked"),
            (ReportStatus::Failed, "failed"),
        ] {
            let mut t = ticket("t2", "migrate storage");
            t.ended_at = Some(at(2026, 1, 2));
            t.end_reason = Some("dropped".into());
            t.latest_report = Some(report(status, "waiting on schema sign-off"));
            let record = build_from_ticket(&t, None).expect("blocked report is content");
            assert_eq!(record.done_summary, "", "{name} is not done");
            assert_eq!(record.blocked_summary, "waiting on schema sign-off");
            assert_eq!(record.outcome, Outcome::Dropped);
        }
    }

    #[test]
    fn a_person_stop_is_recorded_as_the_human_change() {
        let mut t = ticket("t3", "refactor dispatch");
        t.ended_at = Some(at(2026, 1, 2));
        t.end_reason = Some("stopped".into());
        t.latest_report = Some(report(ReportStatus::Working, "halfway through"));
        let record = build_from_ticket(&t, None).expect("ended with title");
        assert_eq!(record.outcome, Outcome::Stopped);
        assert_eq!(
            record.human_changes_summary, "stopped",
            "the person's decision"
        );
        assert_eq!(
            record.done_summary, "",
            "a working report is neither done nor blocked"
        );
    }

    #[test]
    fn free_text_end_reason_falls_back_to_completed() {
        let mut t = ticket("t4", "tighten budgets");
        t.ended_at = Some(at(2026, 1, 2));
        t.end_reason = Some("pr:42 merged by author".into());
        let record = build_from_ticket(&t, None).expect("ended with title");
        assert_eq!(
            record.outcome,
            Outcome::Completed,
            "free text is not derivable (same placeholder as ticket_view_from)"
        );
        assert_eq!(record.human_changes_summary, "");
    }

    #[test]
    fn ticket_title_backfills_a_missing_thread_title() {
        let mut t = ticket("t5", "  ship the release notes  ");
        t.ended_at = Some(at(2026, 1, 2));
        let record = build_from_ticket(&t, Some(&thread("th5", None))).expect("title is content");
        assert_eq!(record.requested_summary, "ship the release notes");
        assert_eq!(record.thread_id.as_deref(), Some("th5"));
    }

    #[test]
    fn record_roundtrips_with_serde_defaults() {
        let mut t = ticket("t6", "add recall tests");
        t.ended_at = Some(at(2026, 1, 2));
        t.end_reason = Some("completed".into());
        let record = build_from_ticket(&t, None).unwrap();
        let back: RetrospectiveRecord =
            serde_json::from_value(serde_json::to_value(&record).unwrap()).unwrap();
        assert_eq!(back, record);

        // A sparse record (as an older writer might have produced) defaults.
        let sparse: RetrospectiveRecord = serde_json::from_value(json!({
            "id": "r1",
            "ticket_id": "t1",
        }))
        .unwrap();
        assert_eq!(sparse.workspace, "local");
        assert_eq!(sparse.project, "local");
        assert_eq!(sparse.outcome, Outcome::Completed);
        assert_eq!(sparse.duration_ms, 0);
        assert_eq!(
            sparse.actors,
            json!({}),
            "a non-nullable object column defaults to {{}}"
        );
        assert_eq!(sparse.at, "");
        assert_eq!(sparse.requested_summary, "");
    }

    // ------------------------------------------------------------------
    // recall_context
    // ------------------------------------------------------------------

    fn sample_record(id: &str, at: &str) -> RetrospectiveRecord {
        RetrospectiveRecord {
            id: ids::key(&["retrospective", id]),
            ticket_id: id.to_string(),
            requested_summary: format!("asked-{id}"),
            done_summary: format!("done-{id}"),
            outcome: Outcome::Completed,
            outcome_is_known: true,
            at: at.to_string(),
            ..RetrospectiveRecord::default()
        }
    }

    #[test]
    fn empty_recall_yields_an_empty_block() {
        assert_eq!(recall_context(&[], 4_000), "");
        assert_eq!(
            recall_context(&[sample_record("t1", "2026-01-01T00:00:00+00:00")], 0),
            ""
        );
    }

    #[test]
    fn recall_block_announces_context_not_authority() {
        let block = recall_context(&[sample_record("t1", "2026-01-01T00:00:00+00:00")], 4_000);
        assert!(block.starts_with(RECALL_HEADER), "{block}");
        assert!(block.contains("context, not authority"), "{block}");
        assert!(
            block.contains("[completed] asked-t1 | done: done-t1 (ticket t1)"),
            "{block}"
        );
    }

    #[test]
    fn recall_keeps_newest_and_trims_the_oldest_end() {
        // Newest first, as list_retrospectives returns them.
        let records = vec![
            sample_record("t3", "2026-01-03T00:00:00+00:00"),
            sample_record("t2", "2026-01-02T00:00:00+00:00"),
            sample_record("t1", "2026-01-01T00:00:00+00:00"),
        ];
        // Budget for the header + exactly two entries.
        let entry = "- [completed] asked-t2 | done: done-t2 (ticket t2)";
        let two_entries = RECALL_HEADER.chars().count() + 1 + 2 * (entry.chars().count() + 1);
        let block = recall_context(&records, two_entries);
        assert!(block.contains("ticket t3"), "newest kept: {block}");
        assert!(block.contains("ticket t2"), "{block}");
        assert!(!block.contains("ticket t1"), "oldest trimmed: {block}");
        // Oldest-first narrative order in the output.
        let t3 = block.find("ticket t3").unwrap();
        let t2 = block.find("ticket t2").unwrap();
        assert!(t2 < t3, "chronological order, oldest first: {block}");
    }

    #[test]
    fn recall_budget_that_fits_no_entry_yields_an_empty_block() {
        let records = vec![sample_record("t1", "2026-01-01T00:00:00+00:00")];
        let header_only = RECALL_HEADER.chars().count() + 1;
        assert_eq!(recall_context(&records, header_only), "");
        assert_eq!(recall_context(&records, 5), "", "a budget below the header");
    }

    #[test]
    fn recall_entries_are_single_line_and_capped() {
        let mut huge = sample_record("t1", "2026-01-01T00:00:00+00:00");
        huge.requested_summary = "word ".repeat(300);
        huge.done_summary = "line1\nline2".into();
        let block = recall_context(&[huge], 4_000);
        assert!(
            block.lines().count() == 2,
            "header + one flattened entry: {block}"
        );
        assert!(block.contains("line1 line2"), "newlines flattened: {block}");
        for line in block.lines().skip(1) {
            assert!(
                line.chars().count() <= ENTRY_MAX_CHARS,
                "entry capped at {ENTRY_MAX_CHARS}: {line}"
            );
        }
    }

    // ------------------------------------------------------------------
    // Store (in-memory SurrealDB)
    // ------------------------------------------------------------------

    async fn test_store() -> RetrospectiveStore {
        let engine = Arc::new(
            SurrealEngine::open_in_memory()
                .await
                .expect("in-memory surreal open failed"),
        );
        let repo = SuperagentRepository::new(engine);
        repo.initialize_schema()
            .await
            .expect("superagent schema apply failed");
        RetrospectiveStore::new(repo)
    }

    #[tokio::test]
    async fn save_is_idempotent_and_lists_newest_first() {
        let store = test_store().await;
        let mut older = sample_record("t1", "2026-01-01T00:00:00+00:00");
        older.ticket_id = "t1".into();
        let mut newer = sample_record("t2", "2026-01-02T00:00:00+00:00");
        newer.ticket_id = "t2".into();

        store.save(&older).await.expect("save older");
        store.save(&newer).await.expect("save newer");
        store.save(&older).await.expect("re-save is a no-op (C3)");

        let listed = store.list(10, None).await.expect("list");
        assert_eq!(listed.len(), 2, "idempotent save, one row per ticket");
        assert_eq!(listed[0].ticket_id, "t2", "newest first");
        assert_eq!(listed[1].ticket_id, "t1");

        // The `after` cursor returns only strictly older rows.
        let page2 = store
            .list(10, Some(&listed[0].at))
            .await
            .expect("paginated list");
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].ticket_id, "t1");

        // The limit is honored.
        assert_eq!(store.list(1, None).await.expect("limit").len(), 1);
    }

    #[tokio::test]
    async fn record_for_ticket_is_idempotent_and_skips_empty_tickets() {
        let store = test_store().await;

        let mut t = ticket("t9", "fix the flake");
        t.ended_at = Some(at(2026, 1, 2));
        t.end_reason = Some("merged".into());
        t.latest_report = Some(report(ReportStatus::Ready, "patched"));
        let first = store
            .record_for_ticket(&t, Some(&thread("th9", Some("CI flake"))))
            .await
            .expect("record")
            .expect("ended ticket has content");
        let second = store
            .record_for_ticket(&t, Some(&thread("th9", Some("CI flake"))))
            .await
            .expect("record again")
            .expect("content again");
        assert_eq!(first, second, "deterministic build; idempotent save");

        let fetched = store
            .for_ticket("t9")
            .await
            .expect("fetch")
            .expect("exists");
        assert_eq!(fetched, first);
        assert!(
            store
                .for_ticket("never-ended")
                .await
                .expect("fetch")
                .is_none(),
            "no retrospective for a ticket that never closed"
        );

        // An open ticket writes nothing.
        let open = ticket("t10", "still working");
        assert!(
            store
                .record_for_ticket(&open, None)
                .await
                .expect("record")
                .is_none(),
            "open tickets are not recorded"
        );
        assert!(store.for_ticket("t10").await.expect("fetch").is_none());
    }

    #[tokio::test]
    async fn schema_roundtrip_preserves_the_record() {
        let store = test_store().await;
        let mut t = ticket("t11", "migrate the queue");
        t.ended_at = Some(at(2026, 1, 3));
        t.end_reason = Some("stopped".into());
        t.latest_report = Some(report(ReportStatus::Blocked, "needs sign-off"));
        let record = store
            .record_for_ticket(&t, Some(&thread("th11", None)))
            .await
            .expect("record")
            .expect("content");

        let fetched = store
            .for_ticket("t11")
            .await
            .expect("fetch")
            .expect("exists");
        assert_eq!(fetched, record, "full SCHEMAFULL roundtrip");
        assert_eq!(fetched.outcome, Outcome::Stopped);
        assert_eq!(fetched.blocked_summary, "needs sign-off");
        assert_eq!(fetched.human_changes_summary, "stopped");
        assert_eq!(fetched.actors["requester_id"], "alice");
        assert_eq!(fetched.workspace, "local");

        // The record feeds recall_context straight from storage.
        let block = recall_context(&[fetched], 4_000);
        assert!(block.contains("migrate the queue"), "{block}");
        assert!(block.contains("blocked: needs sign-off"), "{block}");
    }
}
