use std::sync::Mutex;

use chrono::Utc;

pub const CONFIRMATION_PHRASES: &[&str] = &[
    "captured", "recorded", "tracked", "noted", "saved", "logged", "filed", "added to",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub id: String,
    pub subject: String,
    pub opened_at: String,
}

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

    pub fn resolve(&self, id: &str) -> bool {
        let mut claims = self.lock();
        let before = claims.len();
        claims.retain(|claim| claim.id != id);
        claims.len() != before
    }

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

    pub fn pending(&self) -> Vec<Claim> {
        self.lock().clone()
    }

    pub fn has_pending(&self) -> bool {
        !self.lock().is_empty()
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Claim>> {
        self.claims
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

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
