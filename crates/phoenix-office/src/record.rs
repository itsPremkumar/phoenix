//! The office records.
//!
//! Every record is a Markdown file with a typed frontmatter header. The header is the
//! machine-readable half and the body is the human-readable half, and they are written
//! together so they cannot drift.
//!
//! The record types are deliberately *closed*: a status is one of a fixed set, an urgency
//! is one of a fixed set, and a resolution path is one of a fixed set. An open vocabulary
//! would let a typo become a record that no routine can find, and a routine that cannot
//! find a record is a routine that silently does nothing.

use chrono::{DateTime, Utc};

use crate::frontmatter::Document;

/// Where a commitment stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommitmentStatus {
    Open,
    /// Waiting on somebody else.
    Waiting,
    /// Handed to somebody else, with a follow-up expected.
    Delegated,
    /// Blocked on something outside the operator's control.
    Blocked,
    Resolved,
}

impl CommitmentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CommitmentStatus::Open => "open",
            CommitmentStatus::Waiting => "waiting",
            CommitmentStatus::Delegated => "delegated",
            CommitmentStatus::Blocked => "blocked",
            CommitmentStatus::Resolved => "resolved",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "waiting" => CommitmentStatus::Waiting,
            "delegated" => CommitmentStatus::Delegated,
            "blocked" => CommitmentStatus::Blocked,
            "resolved" => CommitmentStatus::Resolved,
            _ => CommitmentStatus::Open,
        }
    }
}

/// How soon a commitment matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Urgency {
    Critical,
    High,
    Medium,
    Low,
}

impl Urgency {
    pub fn as_str(&self) -> &'static str {
        match self {
            Urgency::Critical => "critical",
            Urgency::High => "high",
            Urgency::Medium => "medium",
            Urgency::Low => "low",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "critical" => Urgency::Critical,
            "high" => Urgency::High,
            "medium" => Urgency::Medium,
            _ => Urgency::Low,
        }
    }

    /// Infer the urgency from a deadline.
    ///
    /// The thresholds are fixed because a routine that computes urgency differently from
    /// the one that wrote the record would disagree with itself.
    pub fn from_due(due: Option<&str>, now: DateTime<Utc>) -> Self {
        let Some(due) = due else {
            return Urgency::Low;
        };
        let Ok(deadline) = DateTime::parse_from_rfc3339(due) else {
            // A date without a time is treated as the end of that day.
            let Some(date) = due.get(..10) else {
                return Urgency::Low;
            };
            let Some(deadline) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok() else {
                return Urgency::Low;
            };
            let deadline = deadline
                .and_hms_opt(23, 59, 59)
                .and_then(|value| value.and_utc().into());
            return Self::from_duration(deadline.map(|value| value - now), now);
        };
        Self::from_duration(Some(deadline.with_timezone(&Utc) - now), now)
    }

    fn from_duration(remaining: Option<chrono::Duration>, now: DateTime<Utc>) -> Self {
        let Some(remaining) = remaining else {
            return Urgency::Low;
        };
        if remaining <= chrono::Duration::zero() {
            // Overdue is critical: it has already cost something.
            return Urgency::Critical;
        }
        let days = remaining.num_days();
        if days == 0 {
            return Urgency::Critical;
        }
        if days <= 3 {
            return Urgency::High;
        }
        if days <= 14 {
            return Urgency::Medium;
        }
        let _ = now;
        Urgency::Low
    }
}

/// What it will take to close a commitment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolutionPath {
    /// The agent can do the work itself.
    AgentCanHandle,
    /// Somebody has to answer.
    NeedsReply,
    /// Somebody has to choose.
    NeedsDecision,
    /// Nothing more will happen; it is a note.
    NoteOnly,
}

impl ResolutionPath {
    pub fn as_str(&self) -> &'static str {
        match self {
            ResolutionPath::AgentCanHandle => "agent_can_handle",
            ResolutionPath::NeedsReply => "needs_reply",
            ResolutionPath::NeedsDecision => "needs_decision",
            ResolutionPath::NoteOnly => "note_only",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "needs_reply" => ResolutionPath::NeedsReply,
            "needs_decision" => ResolutionPath::NeedsDecision,
            "note_only" => ResolutionPath::NoteOnly,
            _ => ResolutionPath::AgentCanHandle,
        }
    }
}

/// A tracked obligation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commitment {
    pub title: String,
    pub status: CommitmentStatus,
    pub urgency: Urgency,
    /// The deadline, as an RFC 3339 timestamp or a `YYYY-MM-DD` date.
    pub due: Option<String>,
    /// The date after which the commitment stops being relevant.
    pub stale_after: Option<String>,
    pub owner: Option<String>,
    /// Who the work was handed to.
    pub delegated_to: Option<String>,
    pub resolution_path: Option<ResolutionPath>,
    /// The signal this commitment was created from.
    pub source_signal: Option<String>,
    /// Who closed it.
    pub resolved_by: Option<String>,
    pub tags: Vec<String>,
    pub body: String,
}

impl Commitment {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            status: CommitmentStatus::Open,
            urgency: Urgency::Low,
            due: None,
            stale_after: None,
            owner: None,
            delegated_to: None,
            resolution_path: None,
            source_signal: None,
            resolved_by: None,
            tags: Vec::new(),
            body: String::new(),
        }
    }

    /// Whether the commitment is still outstanding.
    pub fn is_open(&self) -> bool {
        self.status != CommitmentStatus::Resolved
    }

    /// Whether the commitment has passed its staleness date.
    pub fn is_stale(&self, now: DateTime<Utc>) -> bool {
        let Some(stale_after) = &self.stale_after else {
            return false;
        };
        let Some(date) = stale_after.get(..10) else {
            return false;
        };
        let Ok(date) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
            return false;
        };
        date < now.date_naive()
    }

    pub fn to_markdown(&self) -> String {
        let mut document = Document::default();
        document.set("title", &self.title);
        document.set("status", self.status.as_str());
        document.set("urgency", self.urgency.as_str());
        if let Some(due) = &self.due {
            document.set("due", due);
        }
        if let Some(stale_after) = &self.stale_after {
            document.set("stale_after", stale_after);
        }
        if let Some(owner) = &self.owner {
            document.set("owner", owner);
        }
        if let Some(delegated_to) = &self.delegated_to {
            document.set("delegated_to", delegated_to);
        }
        if let Some(resolution_path) = self.resolution_path {
            document.set("resolution_path", resolution_path.as_str());
        }
        if let Some(source_signal) = &self.source_signal {
            document.set("source_signal", source_signal);
        }
        if let Some(resolved_by) = &self.resolved_by {
            document.set("resolved_by", resolved_by);
        }
        if !self.tags.is_empty() {
            document.set_list("tags", &self.tags);
        }
        document.render(&self.body)
    }

    pub fn parse(contents: &str) -> Option<Self> {
        let document = Document::parse(contents);
        let title = document.get("title")?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title,
            status: document
                .get("status")
                .map(CommitmentStatus::parse)
                .unwrap_or(CommitmentStatus::Open),
            urgency: document
                .get("urgency")
                .map(Urgency::parse)
                .unwrap_or(Urgency::Low),
            due: document.get("due").map(str::to_string),
            stale_after: document.get("stale_after").map(str::to_string),
            owner: document.get("owner").map(str::to_string),
            delegated_to: document.get("delegated_to").map(str::to_string),
            resolution_path: document.get("resolution_path").map(ResolutionPath::parse),
            source_signal: document.get("source_signal").map(str::to_string),
            resolved_by: document.get("resolved_by").map(str::to_string),
            tags: document.list("tags"),
            body: document.body,
        })
    }
}

/// How severe a piece of technical debt is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DebtSeverity {
    High,
    Medium,
    Low,
}

impl DebtSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            DebtSeverity::High => "high",
            DebtSeverity::Medium => "medium",
            DebtSeverity::Low => "low",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "high" => DebtSeverity::High,
            "medium" => DebtSeverity::Medium,
            _ => DebtSeverity::Low,
        }
    }
}

/// What kind of debt it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DebtCategory {
    Refactor,
    Performance,
    Security,
    Testing,
    Documentation,
    Architecture,
}

impl DebtCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            DebtCategory::Refactor => "refactor",
            DebtCategory::Performance => "performance",
            DebtCategory::Security => "security",
            DebtCategory::Testing => "testing",
            DebtCategory::Documentation => "documentation",
            DebtCategory::Architecture => "architecture",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "performance" => DebtCategory::Performance,
            "security" => DebtCategory::Security,
            "testing" => DebtCategory::Testing,
            "documentation" => DebtCategory::Documentation,
            "architecture" => DebtCategory::Architecture,
            _ => DebtCategory::Refactor,
        }
    }
}

/// A tracked piece of technical debt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebtRecord {
    pub title: String,
    pub detected_at: String,
    pub repo: Option<String>,
    pub severity: DebtSeverity,
    pub category: DebtCategory,
    pub source: Option<String>,
    pub source_pr: Option<String>,
    pub body: String,
}

impl DebtRecord {
    pub fn new(title: impl Into<String>, detected_at: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            detected_at: detected_at.into(),
            repo: None,
            severity: DebtSeverity::Medium,
            category: DebtCategory::Refactor,
            source: None,
            source_pr: None,
            body: String::new(),
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut document = Document::default();
        document.set("title", &self.title);
        document.set("detected_at", &self.detected_at);
        if let Some(repo) = &self.repo {
            document.set("repo", repo);
        }
        document.set("severity", self.severity.as_str());
        document.set("category", self.category.as_str());
        if let Some(source) = &self.source {
            document.set("source", source);
        }
        if let Some(source_pr) = &self.source_pr {
            document.set("source_pr", source_pr);
        }
        document.render(&self.body)
    }

    pub fn parse(contents: &str) -> Option<Self> {
        let document = Document::parse(contents);
        let title = document.get("title")?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title,
            detected_at: document.get("detected_at").unwrap_or("").to_string(),
            repo: document.get("repo").map(str::to_string),
            severity: document
                .get("severity")
                .map(DebtSeverity::parse)
                .unwrap_or(DebtSeverity::Medium),
            category: document
                .get("category")
                .map(DebtCategory::parse)
                .unwrap_or(DebtCategory::Refactor),
            source: document.get("source").map(str::to_string),
            source_pr: document.get("source_pr").map(str::to_string),
            body: document.body,
        })
    }
}

/// How interesting a parked idea is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Relevance {
    High,
    Medium,
    Low,
}

impl Relevance {
    pub fn as_str(&self) -> &'static str {
        match self {
            Relevance::High => "high",
            Relevance::Medium => "medium",
            Relevance::Low => "low",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "high" => Relevance::High,
            "medium" => Relevance::Medium,
            _ => Relevance::Low,
        }
    }
}

/// An idea set aside for later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedIdea {
    pub title: String,
    pub parked_at: String,
    pub source: Option<String>,
    pub relevance: Relevance,
    pub tags: Vec<String>,
    pub body: String,
}

impl ParkedIdea {
    pub fn new(title: impl Into<String>, parked_at: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            parked_at: parked_at.into(),
            source: None,
            relevance: Relevance::Medium,
            tags: Vec::new(),
            body: String::new(),
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut document = Document::default();
        document.set("title", &self.title);
        document.set("parked_at", &self.parked_at);
        if let Some(source) = &self.source {
            document.set("source", source);
        }
        document.set("relevance", self.relevance.as_str());
        if !self.tags.is_empty() {
            document.set_list("tags", &self.tags);
        }
        document.render(&self.body)
    }

    pub fn parse(contents: &str) -> Option<Self> {
        let document = Document::parse(contents);
        let title = document.get("title")?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title,
            parked_at: document.get("parked_at").unwrap_or("").to_string(),
            source: document.get("source").map(str::to_string),
            relevance: document
                .get("relevance")
                .map(Relevance::parse)
                .unwrap_or(Relevance::Medium),
            tags: document.list("tags"),
            body: document.body,
        })
    }
}

/// A decision that was made, with the reasoning kept alongside it.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub title: String,
    pub decided_at: String,
    pub context: Option<String>,
    pub participants: Vec<String>,
    /// How sure the decision-maker was, in `[0, 1]`.
    pub confidence: Option<f64>,
    /// Whether the decision can be taken back.
    pub reversible: bool,
    pub outcome: Option<String>,
    pub outcome_positive: Option<bool>,
    pub body: String,
}

impl Decision {
    pub fn new(title: impl Into<String>, decided_at: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            decided_at: decided_at.into(),
            context: None,
            participants: Vec::new(),
            confidence: None,
            reversible: false,
            outcome: None,
            outcome_positive: None,
            body: String::new(),
        }
    }

    pub fn to_markdown(&self) -> String {
        let mut document = Document::default();
        document.set("title", &self.title);
        document.set("decided_at", &self.decided_at);
        if let Some(context) = &self.context {
            document.set("context", context);
        }
        if !self.participants.is_empty() {
            document.set_list("participants", &self.participants);
        }
        if let Some(confidence) = self.confidence {
            document.set("confidence", format!("{confidence:.2}"));
        }
        document.set("reversible", self.reversible.to_string());
        if let Some(outcome) = &self.outcome {
            document.set("outcome", outcome);
        }
        if let Some(positive) = self.outcome_positive {
            document.set("outcome_positive", positive.to_string());
        }
        document.render(&self.body)
    }

    pub fn parse(contents: &str) -> Option<Self> {
        let document = Document::parse(contents);
        let title = document.get("title")?.trim().to_string();
        if title.is_empty() {
            return None;
        }
        Some(Self {
            title,
            decided_at: document.get("decided_at").unwrap_or("").to_string(),
            context: document.get("context").map(str::to_string),
            participants: document.list("participants"),
            confidence: document
                .get("confidence")
                .and_then(|value| value.parse().ok()),
            reversible: document
                .get("reversible")
                .map(|value| value.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            outcome: document.get("outcome").map(str::to_string),
            outcome_positive: document
                .get("outcome_positive")
                .map(|value| value.eq_ignore_ascii_case("true")),
            body: document.body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 20, 12, 0, 0).unwrap()
    }

    #[test]
    fn urgency_is_inferred_from_the_deadline() {
        let now = now();
        assert_eq!(
            Urgency::from_due(Some("2026-10-19"), now),
            Urgency::Critical,
            "an overdue commitment is critical"
        );
        assert_eq!(
            Urgency::from_due(Some("2026-10-20"), now),
            Urgency::Critical
        );
        assert_eq!(Urgency::from_due(Some("2026-10-22"), now), Urgency::High);
        assert_eq!(Urgency::from_due(Some("2026-10-30"), now), Urgency::Medium);
        assert_eq!(Urgency::from_due(Some("2027-01-01"), now), Urgency::Low);
        assert_eq!(Urgency::from_due(None, now), Urgency::Low);
    }

    #[test]
    fn a_commitment_round_trips_through_markdown() {
        let mut commitment = Commitment::new("Ship the release");
        commitment.status = CommitmentStatus::Waiting;
        commitment.urgency = Urgency::High;
        commitment.due = Some("2026-10-25".to_string());
        commitment.delegated_to = Some("sarah".to_string());
        commitment.resolution_path = Some(ResolutionPath::NeedsReply);
        commitment.tags = vec!["release".to_string()];
        commitment.body = "Waiting on the release notes.".to_string();

        let parsed = Commitment::parse(&commitment.to_markdown()).unwrap();
        assert_eq!(parsed.title, "Ship the release");
        assert_eq!(parsed.status, CommitmentStatus::Waiting);
        assert_eq!(parsed.urgency, Urgency::High);
        assert_eq!(parsed.due.as_deref(), Some("2026-10-25"));
        assert_eq!(parsed.delegated_to.as_deref(), Some("sarah"));
        assert_eq!(parsed.resolution_path, Some(ResolutionPath::NeedsReply));
        assert_eq!(parsed.tags, vec!["release"]);
        assert_eq!(parsed.body.trim(), "Waiting on the release notes.");
    }

    #[test]
    fn a_commitment_past_its_staleness_date_is_stale() {
        let mut commitment = Commitment::new("Old thing");
        commitment.stale_after = Some("2026-10-01".to_string());
        assert!(commitment.is_stale(now()));
        commitment.stale_after = Some("2026-12-01".to_string());
        assert!(!commitment.is_stale(now()));
    }

    #[test]
    fn an_unknown_status_falls_back_to_open_rather_than_vanishing() {
        let document = "---\ntitle: X\nstatus: something-new\n---\nbody\n";
        let commitment = Commitment::parse(document).unwrap();
        assert_eq!(commitment.status, CommitmentStatus::Open);
    }

    #[test]
    fn a_debt_record_round_trips() {
        let mut debt = DebtRecord::new("The parser is quadratic", "2026-10-01");
        debt.severity = DebtSeverity::High;
        debt.category = DebtCategory::Performance;
        debt.repo = Some("nearai-ironclaw".to_string());
        let parsed = DebtRecord::parse(&debt.to_markdown()).unwrap();
        assert_eq!(parsed.severity, DebtSeverity::High);
        assert_eq!(parsed.category, DebtCategory::Performance);
        assert_eq!(parsed.repo.as_deref(), Some("nearai-ironclaw"));
    }

    #[test]
    fn a_decision_round_trips() {
        let mut decision = Decision::new("Use SQLite", "2026-10-01");
        decision.reversible = true;
        decision.confidence = Some(0.8);
        decision.participants = vec!["prem".to_string()];
        let parsed = Decision::parse(&decision.to_markdown()).unwrap();
        assert!(parsed.reversible);
        assert_eq!(parsed.confidence, Some(0.8));
        assert_eq!(parsed.participants, vec!["prem"]);
    }

    #[test]
    fn a_parked_idea_round_trips() {
        let mut idea = ParkedIdea::new("Rewrite the router", "2026-10-01");
        idea.relevance = Relevance::High;
        idea.tags = vec!["architecture".to_string()];
        let parsed = ParkedIdea::parse(&idea.to_markdown()).unwrap();
        assert_eq!(parsed.relevance, Relevance::High);
        assert_eq!(parsed.tags, vec!["architecture"]);
    }

    #[test]
    fn a_record_without_a_title_is_not_a_record() {
        assert!(Commitment::parse("---\nstatus: open\n---\nbody\n").is_none());
    }
}
