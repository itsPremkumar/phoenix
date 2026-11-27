use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Contradicted,
    Uncertain,
    Inferred,
    Verified,
}

/// DL-05: a numeric confidence supplied by a caller. An omitted value stays
/// `None` with an explicit basis; it is never replaced by a neutral 0.5 and
/// presented as measured evidence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CallerConfidence {
    pub value: Option<f64>,
    pub basis: &'static str,
}

impl CallerConfidence {
    pub fn from_option(value: Option<f64>) -> Self {
        match value.filter(|value| value.is_finite()) {
            Some(value) => Self {
                value: Some(value.clamp(0.0, 1.0)),
                basis: "caller_supplied",
            },
            None => Self {
                value: None,
                basis: "caller_omitted",
            },
        }
    }
}

impl Confidence {
    pub fn as_str(&self) -> &'static str {
        match self {
            Confidence::Contradicted => "contradicted",
            Confidence::Uncertain => "uncertain",
            Confidence::Inferred => "inferred",
            Confidence::Verified => "verified",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "contradicted" => Confidence::Contradicted,
            "uncertain" => Confidence::Uncertain,
            "inferred" => Confidence::Inferred,
            "verified" => Confidence::Verified,
            _ => return None,
        })
    }

    pub fn decay(self) -> Self {
        match self {
            Confidence::Verified => Confidence::Verified,
            Confidence::Inferred => Confidence::Uncertain,
            Confidence::Uncertain => Confidence::Contradicted,
            Confidence::Contradicted => Confidence::Contradicted,
        }
    }

    pub fn promote(self) -> Self {
        match self {
            Confidence::Contradicted => Confidence::Uncertain,
            Confidence::Uncertain => Confidence::Inferred,
            Confidence::Inferred => Confidence::Verified,
            Confidence::Verified => Confidence::Verified,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub origin: String,
    pub recorded_at: DateTime<Utc>,
    pub last_verified: DateTime<Utc>,
}

impl Source {
    pub fn now(origin: impl Into<String>) -> Self {
        let now = Utc::now();
        Self {
            origin: origin.into(),
            recorded_at: now,
            last_verified: now,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Belief {
    pub key: String,
    pub value: String,
    pub confidence: Confidence,
    pub source: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub hits: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<DateTime<Utc>>,
}

impl Belief {
    pub fn seen_at(&self) -> DateTime<Utc> {
        self.last_used.unwrap_or(self.source.recorded_at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContradictionResult {
    NoContradiction,
    Contradicted {
        old_value: String,
        new_value: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpistemicStore {
    #[serde(default)]
    pub beliefs: std::collections::HashMap<String, Belief>,
    #[serde(default = "default_version")]
    pub version: u32,
}

fn default_version() -> u32 {
    1
}

impl EpistemicStore {
    pub fn new() -> Self {
        Self {
            beliefs: std::collections::HashMap::new(),
            version: 1,
        }
    }

    pub fn add_belief(
        &mut self,
        key: &str,
        value: &str,
        confidence: Confidence,
        origin: &str,
    ) -> ContradictionResult {
        let now = Utc::now();
        let existing = self.beliefs.get(key).cloned();
        if let Some(existing) = existing {
            if existing.value != value && existing.confidence != Confidence::Contradicted {
                let archive_key = format!("contradicted:{}:{}", now.timestamp(), key);
                let mut contradicted = existing.clone();
                contradicted.key = archive_key.clone();
                contradicted.confidence = Confidence::Contradicted;
                contradicted.notes = Some(format!(
                    "Contradicted by a new value from {origin} at {}",
                    now.to_rfc3339()
                ));
                self.beliefs.insert(archive_key, contradicted);

                let belief = Belief {
                    key: key.to_string(),
                    value: value.to_string(),
                    confidence,
                    source: Source {
                        origin: origin.to_string(),
                        recorded_at: now,
                        last_verified: now,
                    },
                    notes: None,
                    hits: 0,
                    last_used: None,
                };
                self.beliefs.insert(key.to_string(), belief);
                return ContradictionResult::Contradicted {
                    old_value: existing.value,
                    new_value: value.to_string(),
                };
            }
        }

        let belief = Belief {
            key: key.to_string(),
            value: value.to_string(),
            confidence,
            source: Source {
                origin: origin.to_string(),
                recorded_at: now,
                last_verified: now,
            },
            notes: None,
            hits: 0,
            last_used: None,
        };
        self.beliefs.insert(key.to_string(), belief);
        ContradictionResult::NoContradiction
    }

    pub fn get(&self, key: &str) -> Option<&Belief> {
        self.beliefs.get(key)
    }

    pub fn verify(&mut self, key: &str) -> bool {
        match self.beliefs.get_mut(key) {
            Some(belief) => {
                belief.source.last_verified = Utc::now();
                belief.confidence = Confidence::Verified;
                true
            }
            None => false,
        }
    }

    pub fn touch(&mut self, key: &str) -> bool {
        match self.beliefs.get_mut(key) {
            Some(belief) => {
                belief.hits += 1;
                belief.last_used = Some(Utc::now());
                true
            }
            None => false,
        }
    }

    pub fn apply_decay(&mut self, decay_days: i64) -> Vec<String> {
        let now = Utc::now();
        let mut decayed = Vec::new();
        for belief in self.beliefs.values_mut() {
            if belief.confidence == Confidence::Verified {
                continue;
            }
            let age = now.signed_duration_since(belief.seen_at()).num_days();
            if age >= decay_days {
                let previous = belief.confidence;
                belief.confidence = belief.confidence.decay();
                if belief.confidence != previous {
                    decayed.push(format!(
                        "{}: {} -> {} ({} day(s) since last use)",
                        belief.key,
                        previous.as_str(),
                        belief.confidence.as_str(),
                        age
                    ));
                }
            }
        }
        decayed
    }

    pub fn list_by_confidence(&self, confidence: Confidence) -> Vec<&Belief> {
        self.beliefs
            .values()
            .filter(|belief| belief.confidence == confidence)
            .collect()
    }

    pub fn list_contradictions(&self) -> Vec<&Belief> {
        self.list_by_confidence(Confidence::Contradicted)
    }

    pub fn list_by_key_prefix(&self, prefix: &str) -> Vec<&Belief> {
        self.beliefs
            .values()
            .filter(|belief| belief.key.starts_with(prefix))
            .collect()
    }

    pub fn delete_cold_beliefs(&mut self, max_age_days: i64) -> Vec<String> {
        let now = Utc::now();
        let cold: Vec<String> = self
            .beliefs
            .iter()
            .filter(|(_, belief)| {
                belief.hits == 0
                    && now.signed_duration_since(belief.seen_at()).num_days() >= max_age_days
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in &cold {
            self.beliefs.remove(key);
        }
        cold
    }

    pub fn backfill_from_content(&mut self, content: &str) -> usize {
        let now = Utc::now();
        let mut added = 0usize;
        for (heading, body) in split_sections(content) {
            let heading = heading.trim();
            if heading.is_empty() || body.trim().len() < 20 {
                continue;
            }
            let key = format!("MEMORY.md##{}", normalize_heading(heading));
            if self.beliefs.contains_key(&key) {
                continue;
            }
            let value: String = body.trim().chars().take(200).collect();
            self.beliefs.insert(
                key.clone(),
                Belief {
                    key,
                    value,
                    confidence: Confidence::Inferred,
                    source: Source {
                        origin: format!("MEMORY.md backfill ({})", now.format("%Y-%m-%d")),
                        recorded_at: now,
                        last_verified: now,
                    },
                    notes: None,
                    hits: 0,
                    last_used: None,
                },
            );
            added += 1;
        }
        added
    }

    pub fn len(&self) -> usize {
        self.beliefs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.beliefs.is_empty()
    }
}

pub fn split_sections(content: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    let mut heading: Option<String> = None;
    let mut body = String::new();
    for line in content.lines() {
        if line.trim_start().starts_with("## ") {
            if let Some(previous) = heading.take() {
                sections.push((previous, std::mem::take(&mut body)));
            }
            heading = Some(line.trim_start().trim_start_matches('#').trim().to_string());
        } else if heading.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(previous) = heading.take() {
        sections.push((previous, body));
    }
    sections
}

pub fn normalize_heading(heading: &str) -> String {
    heading
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|character| {
            if character.is_alphanumeric() {
                character
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn belief_digest(key: &str, value: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    hasher.update(b"\x00");
    hasher.update(value.as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn age_days(belief: &Belief) -> i64 {
    Utc::now()
        .signed_duration_since(belief.seen_at())
        .num_days()
}

pub const DEFAULT_COLD_AGE_DAYS: i64 = 90;

pub const DEFAULT_DECAY_DAYS: i64 = 30;

pub const DEFAULT_ARCHIVE_RETENTION_DAYS: i64 = 180;

pub fn prune_contradictions(store: &mut EpistemicStore, retention_days: i64) -> Vec<String> {
    let cutoff = Utc::now() - Duration::days(retention_days);
    let stale: Vec<String> = store
        .beliefs
        .iter()
        .filter(|(key, belief)| {
            key.starts_with("contradicted:") && belief.source.recorded_at < cutoff
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in &stale {
        store.beliefs.remove(key);
    }
    stale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backdate(store: &mut EpistemicStore, key: &str, days: i64) {
        if let Some(belief) = store.beliefs.get_mut(key) {
            let then = Utc::now() - Duration::days(days);
            belief.source.recorded_at = then;
            belief.source.last_verified = then;
            belief.last_used = Some(then);
        }
    }

    #[test]
    fn a_belief_is_recorded_with_its_source() {
        let mut store = EpistemicStore::new();
        assert_eq!(
            store.add_belief(
                "project:acme:ip",
                "10.0.0.1",
                Confidence::Inferred,
                "user:test"
            ),
            ContradictionResult::NoContradiction
        );
        let belief = store.get("project:acme:ip").expect("recorded");
        assert_eq!(belief.value, "10.0.0.1");
        assert_eq!(belief.confidence, Confidence::Inferred);
        assert_eq!(belief.source.origin, "user:test");
        assert_eq!(belief.hits, 0);
    }

    #[test]
    fn a_conflicting_value_archives_the_old_belief() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "old", Confidence::Verified, "user:a");
        let result = store.add_belief("k", "new", Confidence::Inferred, "user:b");
        assert_eq!(
            result,
            ContradictionResult::Contradicted {
                old_value: "old".into(),
                new_value: "new".into(),
            }
        );
        assert_eq!(store.get("k").unwrap().value, "new");
        let archived = store
            .beliefs
            .values()
            .find(|belief| belief.value == "old")
            .expect("archived");
        assert!(archived.key.starts_with("contradicted:"));
        assert_eq!(archived.confidence, Confidence::Contradicted);
        let live = store.list_by_key_prefix("k");
        assert_eq!(
            live.len(),
            1,
            "the archive must not match the original prefix"
        );
    }

    #[test]
    fn recording_the_same_value_is_not_a_contradiction() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        let result = store.add_belief("k", "v", Confidence::Verified, "user:b");
        assert_eq!(result, ContradictionResult::NoContradiction);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
    }

    #[test]
    fn a_verified_belief_is_immune_to_decay() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Verified, "user:a");
        backdate(&mut store, "k", 100);
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
    }

    #[test]
    fn an_unverified_belief_decays_one_step_at_a_time() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "k", 100);
        let decayed = store.apply_decay(30);
        assert_eq!(decayed.len(), 1);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Uncertain);
        store.apply_decay(30);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Contradicted);
        store.apply_decay(30);
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Contradicted);
    }

    #[test]
    fn a_belief_younger_than_the_window_does_not_decay() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Inferred);
    }

    #[test]
    fn a_recently_used_belief_does_not_decay_even_when_it_is_old() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "k", 100);
        store.touch("k");
        let decayed = store.apply_decay(30);
        assert!(decayed.is_empty());
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Inferred);
    }

    #[test]
    fn verifying_a_belief_raises_it_to_verified() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "v", Confidence::Uncertain, "user:a");
        assert!(store.verify("k"));
        assert_eq!(store.get("k").unwrap().confidence, Confidence::Verified);
        assert!(!store.verify("missing"));
    }

    #[test]
    fn a_cold_belief_is_removed_and_a_used_one_survives() {
        let mut store = EpistemicStore::new();
        store.add_belief("cold", "v", Confidence::Inferred, "user:a");
        store.add_belief("used", "v", Confidence::Inferred, "user:a");
        backdate(&mut store, "cold", 100);
        backdate(&mut store, "used", 100);
        store.touch("used");
        let removed = store.delete_cold_beliefs(90);
        assert!(removed.contains(&"cold".to_string()));
        assert!(
            !removed.contains(&"used".to_string()),
            "a belief that was used is not cold"
        );
        assert!(store.get("cold").is_none());
        assert!(store.get("used").is_some());
    }

    #[test]
    fn a_backfill_indexes_the_sections_and_skips_the_stubs() {
        let mut store = EpistemicStore::new();
        let content = "\
# Memory

## Rules

Never commit directly to the release branch.

## Empty

##
";
        let added = store.backfill_from_content(content);
        assert_eq!(added, 1);
        assert!(store.get("MEMORY.md##rules").is_some());
    }

    #[test]
    fn a_backfill_never_overwrites_an_existing_belief() {
        let mut store = EpistemicStore::new();
        store.add_belief(
            "MEMORY.md##rules",
            "something else",
            Confidence::Verified,
            "user:a",
        );
        let added = store.backfill_from_content("## Rules\n\nA long enough body to be indexed.\n");
        assert_eq!(added, 0);
        assert_eq!(
            store.get("MEMORY.md##rules").unwrap().confidence,
            Confidence::Verified
        );
    }

    #[test]
    fn the_confidence_ladder_parses_and_prints() {
        for confidence in [
            Confidence::Contradicted,
            Confidence::Uncertain,
            Confidence::Inferred,
            Confidence::Verified,
        ] {
            assert_eq!(Confidence::parse(confidence.as_str()), Some(confidence));
        }
        assert_eq!(Confidence::parse("nonsense"), None);
    }

    #[test]
    fn the_archived_contradictions_are_pruned_after_the_retention() {
        let mut store = EpistemicStore::new();
        store.add_belief("k", "old", Confidence::Inferred, "user:a");
        store.add_belief("k", "new", Confidence::Inferred, "user:b");
        assert_eq!(store.list_contradictions().len(), 1);
        let pruned = prune_contradictions(&mut store, 0);
        assert_eq!(pruned.len(), 1);
        assert!(store.list_contradictions().is_empty());
    }

    /// DL-05 regression: an omitted caller confidence is nullable and
    /// labelled, never a fabricated neutral score.
    #[test]
    fn an_omitted_caller_confidence_is_nullable_with_an_explicit_basis() {
        let omitted = CallerConfidence::from_option(None);
        assert_eq!(omitted.value, None);
        assert_eq!(omitted.basis, "caller_omitted");
        assert_eq!(
            serde_json::to_value(omitted).unwrap()["basis"],
            serde_json::json!("caller_omitted")
        );

        let supplied = CallerConfidence::from_option(Some(0.7));
        assert_eq!(supplied.value, Some(0.7));
        assert_eq!(supplied.basis, "caller_supplied");
    }

    #[test]
    fn the_digest_distinguishes_the_key_from_the_value() {
        assert_eq!(belief_digest("k", "v"), belief_digest("k", "v"));
        assert_ne!(belief_digest("k", "v"), belief_digest("k", "w"));
        assert_ne!(belief_digest("k", "v"), belief_digest("x", "v"));
    }
}
