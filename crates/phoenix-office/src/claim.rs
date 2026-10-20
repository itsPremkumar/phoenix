//! Write-before-claim: the agent may not say it recorded something until it did.
//!
//! The failure this prevents is specific and common. An agent decides to capture a
//! commitment, says "I've captured that", and then the write fails — a full disk, a
//! permission error, a path that was never created. The user believes the obligation is
//! tracked. It is not. Nothing will ever remind them of it.
//!
//! The fix is not a prompt rule. Prompts are advisory. The fix is a *postcondition*: the
//! agent opens a claim before it writes, the write resolves it, and a confirmation
//! phrase is refused while a claim is still open.
//!
//! The ledger is in memory and scoped to a run. A claim that is never resolved simply
//! expires with the run.

use std::sync::Mutex;

use chrono::Utc;

/// Phrases that assert something was persisted.
///
/// These are matched case-insensitively as whole words. The list is deliberately narrow:
/// it names the specific claims that would mislead somebody, not every past-tense verb.
pub const CONFIRMATION_PHRASES: &[&str] = &[
    "captured",
    "recorded",
    "tracked",
    "noted",
    "saved",
    "logged",
    "filed",
    "added to",
];

/// An open claim: the agent intends to persist something, and has not yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// The claim's identifier.
    pub id: String,
    /// What the agent said it was going to record.
    pub subject: String,
    /// When the claim was opened.
    pub opened_at: String,
}

/// The set of claims open in a run.
#[derive(Debug, Default)]
pub struct ClaimLedger {
    claims: Mutex<Vec<Claim>>,
}

impl ClaimLedger {
    pub fn new() -> Self {
        Self {
            claims: Mutex::new(Vec::new()),
        }
    }

    /// Open a claim and return its identifier.
    pub fn begin(&self, subject: &str) -> String {
        let claim = Claim {
            id: uuid::Uuid::new_v4().to_string(),
            subject: subject.to_string(),
            opened_at: Utc::now().to_rfc3339(),
        };
        let id = claim.id.clone();
        let mut claims = self.lock();
        claims.push(claim);
        id
    }

    /// Resolve one claim by identifier.
    pub fn resolve(&self, id: &str) -> bool {
        let mut claims = self.lock();
        let before = claims.len();
        claims.retain(|claim| claim.id != id);
        claims.len() != before
    }

    /// Resolve every claim whose subject appears in `evidence`.
    ///
    /// This is how a successful write clears the claims it satisfies. The match is on
    /// normalised text, so a write of "Ship the release" resolves a claim about "ship the
    /// release" regardless of case or surrounding whitespace.
    pub fn resolve_matching(&self, evidence: &str) -> Vec<String> {
        let normalised = normalise(evidence);
        if normalised.is_empty() {
            return Vec::new();
        }
        let mut claims = self.lock();
        let mut resolved = Vec::new();
        claims.retain(|claim| {
            let subject = normalise(&claim.subject);
            let matches = !subject.is_empty() && normalised.contains(&subject);
            if matches {
                resolved.push(claim.id.clone());
            }
            !matches
        });
        resolved
    }

    /// The claims that are still open.
    pub fn pending(&self) -> Vec<Claim> {
        self.lock().clone()
    }

    /// Whether any claim is still open.
    pub fn has_pending(&self) -> bool {
        !self.lock().is_empty()
    }

    /// Drop every open claim. Called when a run ends, so a claim cannot outlive it.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Claim>> {
        // A poisoned lock means a thread panicked while holding it. The claims are still
        // readable, and dropping them is safe, so the poison is recovered rather than
        // propagated: a panic in one run must not wedge the ledger for the next.
        self.claims
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Lowercase, collapse whitespace, and strip punctuation.
fn normalise(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut pending_space = false;
    for character in text.chars() {
        if character.is_alphanumeric() {
            if pending_space && !output.is_empty() {
                output.push(' ');
            }
            pending_space = false;
            output.push(character.to_lowercase().next().unwrap_or(character));
        } else {
            pending_space = true;
        }
    }
    output.trim().to_string()
}

/// Whether `text` contains a confirmation phrase.
pub fn contains_confirmation(text: &str) -> bool {
    let lowered = text.to_lowercase();
    CONFIRMATION_PHRASES.iter().any(|phrase| {
        let needle = phrase.to_lowercase();
        let mut start = 0;
        while let Some(index) = lowered[start..].find(&needle) {
            let absolute = start + index;
            let before_ok = absolute == 0
                || !lowered[..absolute]
                    .chars()
                    .next_back()
                    .map(char::is_alphanumeric)
                    .unwrap_or(false);
            let after = absolute + needle.len();
            let after_ok = after >= lowered.len()
                || !lowered[after..]
                    .chars()
                    .next()
                    .map(char::is_alphanumeric)
                    .unwrap_or(false);
            if before_ok && after_ok {
                return true;
            }
            start = absolute + needle.len();
        }
        false
    })
}

/// The claim that a confirmation phrase in `text` would be lying about.
///
/// Returns `None` when there is nothing pending, or when the text contains no
/// confirmation phrase. A returned claim means the agent is about to assert something it
/// has not yet done.
pub fn unfulfilled_confirmation(text: &str, pending: &[Claim]) -> Option<Claim> {
    if pending.is_empty() {
        return None;
    }
    if !contains_confirmation(text) {
        return None;
    }
    pending.first().cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_is_opened_and_resolved_by_id() {
        let ledger = ClaimLedger::new();
        let id = ledger.begin("ship the release");
        assert!(ledger.has_pending());
        assert_eq!(ledger.pending().len(), 1);
        assert!(ledger.resolve(&id));
        assert!(!ledger.has_pending());
        assert!(!ledger.resolve(&id));
    }

    #[test]
    fn a_write_resolves_the_claim_it_satisfies() {
        let ledger = ClaimLedger::new();
        ledger.begin("Ship the release");
        ledger.begin("book the venue");
        let resolved = ledger.resolve_matching("Ship the release");
        assert_eq!(resolved.len(), 1);
        assert_eq!(ledger.pending().len(), 1);
        assert_eq!(ledger.pending()[0].subject, "book the venue");
    }

    #[test]
    fn the_subject_match_ignores_case_and_spacing() {
        let ledger = ClaimLedger::new();
        ledger.begin("  Ship   The Release ");
        assert_eq!(ledger.resolve_matching("ship the release").len(), 1);
    }

    #[test]
    fn an_unrelated_write_resolves_nothing() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        assert!(ledger.resolve_matching("write a haiku").is_empty());
        assert_eq!(ledger.pending().len(), 1);
    }

    #[test]
    fn a_confirmation_phrase_is_detected() {
        assert!(contains_confirmation("I've captured that commitment."));
        assert!(contains_confirmation("TRACKED it"));
        assert!(contains_confirmation("added to the list"));
        assert!(!contains_confirmation("I will capture it tomorrow"));
        assert!(!contains_confirmation("recaptured the cat"));
    }

    #[test]
    fn a_confirmation_while_a_claim_is_open_is_unfulfilled() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        let pending = ledger.pending();
        let claim = unfulfilled_confirmation("Captured that for you.", &pending);
        assert!(claim.is_some());
        assert_eq!(claim.unwrap().subject, "ship the release");
    }

    #[test]
    fn a_confirmation_with_nothing_pending_is_fine() {
        let pending: Vec<Claim> = Vec::new();
        assert!(unfulfilled_confirmation("Captured that for you.", &pending).is_none());
    }

    #[test]
    fn plain_text_while_a_claim_is_open_is_fine() {
        let ledger = ClaimLedger::new();
        ledger.begin("ship the release");
        let pending = ledger.pending();
        assert!(unfulfilled_confirmation("Let me look that up first.", &pending).is_none());
    }

    #[test]
    fn clearing_drops_every_open_claim() {
        let ledger = ClaimLedger::new();
        ledger.begin("a");
        ledger.begin("b");
        ledger.clear();
        assert!(!ledger.has_pending());
    }
}
