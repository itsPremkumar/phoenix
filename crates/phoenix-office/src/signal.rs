//! Signals: obligations noticed in conversation, waiting to be triaged.
//!
//! A signal is not a commitment. It is the *observation* that something might be an
//! obligation. The triage routine turns signals into commitments, parked ideas, durable
//! intelligence, or dismissals. Keeping the two apart is what stops an agent from
//! manufacturing obligations out of every passing remark.
//!
//! The immediacy tier decides when the signal must surface, and it is deliberately
//! conservative: a signal only becomes `Realtime` when the cost of waiting is a
//! production incident.

use serde::{Deserialize, Serialize};

use crate::frontmatter::Document;

/// How soon a signal has to reach somebody.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalImmediacy {
    /// A production incident. Tell somebody now.
    Realtime,
    /// An urgent, named request. Tell somebody at the next natural pause.
    Prompt,
    /// Everything else. Batch it.
    Batch,
}

impl SignalImmediacy {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalImmediacy::Realtime => "realtime",
            SignalImmediacy::Prompt => "prompt",
            SignalImmediacy::Batch => "batch",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "realtime" => SignalImmediacy::Realtime,
            "prompt" => SignalImmediacy::Prompt,
            _ => SignalImmediacy::Batch,
        }
    }
}

/// Where a triaged signal goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalDestination {
    /// It became a tracked commitment.
    Commitment,
    /// It was parked for later.
    ParkedIdea,
    /// It became durable intelligence.
    Intelligence,
    /// It was not an obligation.
    Dismissed,
}

impl SignalDestination {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignalDestination::Commitment => "commitment",
            SignalDestination::ParkedIdea => "parked_idea",
            SignalDestination::Intelligence => "intelligence",
            SignalDestination::Dismissed => "dismissed",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "commitment" => SignalDestination::Commitment,
            "parked_idea" => SignalDestination::ParkedIdea,
            "intelligence" => SignalDestination::Intelligence,
            _ => SignalDestination::Dismissed,
        }
    }
}

/// What kind of obligation a signal looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObligationType {
    Commitment,
    Research,
    Testing,
    FollowUp,
    Note,
}

impl ObligationType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ObligationType::Commitment => "commitment",
            ObligationType::Research => "research",
            ObligationType::Testing => "testing",
            ObligationType::FollowUp => "follow_up",
            ObligationType::Note => "note",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "research" => ObligationType::Research,
            "testing" => ObligationType::Testing,
            "follow_up" => ObligationType::FollowUp,
            "note" => ObligationType::Note,
            _ => ObligationType::Commitment,
        }
    }
}

/// An obligation observed in conversation, awaiting triage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signal {
    /// A stable identifier for the signal.
    pub id: String,
    /// A one-line statement of what was noticed.
    pub subject: String,
    /// The detail behind the subject.
    pub detail: String,
    pub immediacy: SignalImmediacy,
    pub destination: SignalDestination,
    pub obligation_type: ObligationType,
    /// Where the signal came from: a thread id, a channel, a file.
    pub source: Option<String>,
    pub created_at: String,
}

impl Signal {
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        created_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            subject: subject.into(),
            detail: String::new(),
            immediacy: SignalImmediacy::Batch,
            destination: SignalDestination::Commitment,
            obligation_type: ObligationType::Commitment,
            source: None,
            created_at: created_at.into(),
        }
    }

    /// Whether the signal needs to reach somebody before the next batch.
    pub fn is_urgent(&self) -> bool {
        matches!(
            self.immediacy,
            SignalImmediacy::Realtime | SignalImmediacy::Prompt
        )
    }

    pub fn to_markdown(&self) -> String {
        let mut document = Document::default();
        document.set("id", &self.id);
        document.set("subject", &self.subject);
        document.set("immediacy", self.immediacy.as_str());
        document.set("destination", self.destination.as_str());
        document.set("obligation_type", self.obligation_type.as_str());
        if let Some(source) = &self.source {
            document.set("source", source);
        }
        document.set("created_at", &self.created_at);
        document.render(&self.detail)
    }

    pub fn parse(contents: &str) -> Option<Self> {
        let document = Document::parse(contents);
        let subject = document.get("subject")?.trim().to_string();
        if subject.is_empty() {
            return None;
        }
        Some(Self {
            id: document.get("id").unwrap_or("").to_string(),
            subject,
            immediacy: document
                .get("immediacy")
                .map(SignalImmediacy::parse)
                .unwrap_or(SignalImmediacy::Batch),
            destination: document
                .get("destination")
                .map(SignalDestination::parse)
                .unwrap_or(SignalDestination::Commitment),
            obligation_type: document
                .get("obligation_type")
                .map(ObligationType::parse)
                .unwrap_or(ObligationType::Commitment),
            source: document.get("source").map(str::to_string),
            created_at: document.get("created_at").unwrap_or("").to_string(),
            detail: document.body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_round_trips_through_markdown() {
        let mut signal = Signal::new("sig-1", "The release notes are missing", "2026-10-20");
        signal.detail = "The release went out without them.".to_string();
        signal.immediacy = SignalImmediacy::Prompt;
        signal.obligation_type = ObligationType::FollowUp;
        signal.source = Some("thread-7".to_string());

        let parsed = Signal::parse(&signal.to_markdown()).unwrap();
        assert_eq!(parsed.subject, "The release notes are missing");
        assert_eq!(parsed.immediacy, SignalImmediacy::Prompt);
        assert_eq!(parsed.obligation_type, ObligationType::FollowUp);
        assert_eq!(parsed.source.as_deref(), Some("thread-7"));
        assert!(parsed.detail.contains("without them"));
    }

    #[test]
    fn only_realtime_and_prompt_signals_are_urgent() {
        let mut signal = Signal::new("sig-1", "x", "2026-10-20");
        signal.immediacy = SignalImmediacy::Batch;
        assert!(!signal.is_urgent());
        signal.immediacy = SignalImmediacy::Prompt;
        assert!(signal.is_urgent());
        signal.immediacy = SignalImmediacy::Realtime;
        assert!(signal.is_urgent());
    }

    #[test]
    fn an_unknown_immediacy_falls_back_to_batch() {
        let document = "---\nsubject: X\nimmediacy: shouting\n---\nbody\n";
        let signal = Signal::parse(document).unwrap();
        assert_eq!(signal.immediacy, SignalImmediacy::Batch);
    }
}
