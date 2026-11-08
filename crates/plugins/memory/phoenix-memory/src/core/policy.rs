//! Memory policy: lifecycle state, privacy, provenance and retention.
//!
//! These are the rules that decide what a memory *is allowed to do* once it exists.
//! They live beside the taxonomy because a record's type and a record's policy are
//! two different questions: a semantic fact and a user preference are both facts, but
//! only one of them may be re-shared.

use serde::{Deserialize, Serialize};

/// The lifecycle state of a record.
///
/// A record is never hard-deleted by the lifecycle machinery: it is marked, and the
/// mark is what retrieval and export read. That is what makes "the agent forgot" an
/// auditable event rather than a silent hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryState {
    /// The record is live and may be retrieved.
    Active,
    /// A newer record replaced it. The old record is kept for provenance.
    Superseded,
    /// The record was contradicted and the operator kept the other side.
    Refuted,
    /// The record outlived its retention window.
    Expired,
    /// The record was withdrawn at the operator's request (legacy state).
    Deleted,
    /// The record was soft-forgotten (`state = 'forgotten'`, `valid_until = time::now()`).
    Forgotten,
    /// The record was synthesized by a lifecycle job (consolidation, elaboration, reflection, dream).
    Derived,
    /// The record was gated below the calibration floor or flagged by reconciliation conflict.
    Uncertain,
}

impl MemoryState {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoryState::Active => "active",
            MemoryState::Superseded => "superseded",
            MemoryState::Refuted => "refuted",
            MemoryState::Expired => "expired",
            MemoryState::Deleted => "deleted",
            MemoryState::Forgotten => "forgotten",
            MemoryState::Derived => "derived",
            MemoryState::Uncertain => "uncertain",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(MemoryState::Active),
            "superseded" => Some(MemoryState::Superseded),
            "refuted" => Some(MemoryState::Refuted),
            "expired" => Some(MemoryState::Expired),
            "deleted" => Some(MemoryState::Deleted),
            "forgotten" => Some(MemoryState::Forgotten),
            "derived" => Some(MemoryState::Derived),
            "uncertain" => Some(MemoryState::Uncertain),
            _ => None,
        }
    }

    /// Whether a record in this state may still be retrieved.
    pub fn is_live(&self) -> bool {
        matches!(self, MemoryState::Active)
    }
}

/// How sensitive a record is.
///
/// The sensitivity is what decides whether a record may leave the machine: a `secret`
/// preference is never included in a shared context, an export, or a multi-agent
/// broadcast unless the operator explicitly asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    /// Safe to share with anyone.
    Public,
    /// Safe to share inside the workspace.
    Normal,
    /// Only for the owner of the scope it lives in.
    Private,
    /// Never leaves the local machine automatically.
    Secret,
}

impl Sensitivity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Sensitivity::Public => "public",
            Sensitivity::Normal => "normal",
            Sensitivity::Private => "private",
            Sensitivity::Secret => "secret",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "public" => Some(Sensitivity::Public),
            "normal" => Some(Sensitivity::Normal),
            "private" => Some(Sensitivity::Private),
            "secret" => Some(Sensitivity::Secret),
            _ => None,
        }
    }

    /// Whether a record with this sensitivity may be included in a shared context.
    pub fn is_shareable(&self) -> bool {
        matches!(self, Sensitivity::Public | Sensitivity::Normal)
    }
}

/// Whether the subject agreed to the record being used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    /// The subject agreed.
    Granted,
    /// The subject was asked and did not answer; the record is kept but not applied.
    Withheld,
    /// The subject withdrew agreement; the record is kept for audit but not applied.
    Revoked,
}

impl Consent {
    pub fn as_str(&self) -> &'static str {
        match self {
            Consent::Granted => "granted",
            Consent::Withheld => "withheld",
            Consent::Revoked => "revoked",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "granted" => Some(Consent::Granted),
            "withheld" => Some(Consent::Withheld),
            "revoked" => Some(Consent::Revoked),
            _ => None,
        }
    }

    /// Whether the record may be applied to the agent's behaviour.
    pub fn is_applicable(&self) -> bool {
        matches!(self, Consent::Granted)
    }
}

/// The kind of edge in the memory knowledge graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    /// The target was distilled from the source.
    DerivedFrom,
    /// The target is evidence for the source.
    Supports,
    /// The target contradicts the source.
    Contradicts,
    /// The target replaces the source.
    Supersedes,
    /// The two records are about the same thing.
    RelatesTo,
    /// The target is a component of the source.
    PartOf,
    /// The target caused the source.
    Causes,
}

impl RelationKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            RelationKind::DerivedFrom => "derived_from",
            RelationKind::Supports => "supports",
            RelationKind::Contradicts => "contradicts",
            RelationKind::Supersedes => "supersedes",
            RelationKind::RelatesTo => "relates_to",
            RelationKind::PartOf => "part_of",
            RelationKind::Causes => "causes",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "derived_from" => Some(RelationKind::DerivedFrom),
            "supports" => Some(RelationKind::Supports),
            "contradicts" => Some(RelationKind::Contradicts),
            "supersedes" => Some(RelationKind::Supersedes),
            "relates_to" => Some(RelationKind::RelatesTo),
            "part_of" => Some(RelationKind::PartOf),
            "causes" => Some(RelationKind::Causes),
            _ => None,
        }
    }

    /// Whether following this edge should pull the target into a recall.
    pub fn is_traversable(&self) -> bool {
        matches!(
            self,
            RelationKind::DerivedFrom
                | RelationKind::Supports
                | RelationKind::RelatesTo
                | RelationKind::PartOf
        )
    }
}

/// One link in a record's provenance chain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceSource {
    /// What produced the record: `user`, `agent`, `tool`, `document`, `background_review`.
    pub kind: String,
    /// The stable reference to the source: a message id, a tool call id, a file path.
    #[serde(default)]
    pub reference: Option<String>,
    /// When the source was observed.
    #[serde(default)]
    pub observed_at: Option<String>,
    /// A short human-readable note.
    #[serde(default)]
    pub note: Option<String>,
}

impl ProvenanceSource {
    pub fn new(kind: impl Into<String>) -> Self {
        ProvenanceSource {
            kind: kind.into(),
            reference: None,
            observed_at: None,
            note: None,
        }
    }

    pub fn with_reference(mut self, reference: impl Into<String>) -> Self {
        self.reference = Some(reference.into());
        self
    }
}

/// The chain of sources that produced a record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    #[serde(default)]
    pub sources: Vec<ProvenanceSource>,
}

impl Provenance {
    pub fn new() -> Self {
        Provenance::default()
    }

    pub fn single(source: ProvenanceSource) -> Self {
        Provenance {
            sources: vec![source],
        }
    }

    pub fn push(&mut self, source: ProvenanceSource) {
        self.sources.push(source);
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Encode the chain for storage.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    /// Read a chain back. A malformed chain is read as empty rather than failing the
    /// whole read: a damaged provenance note must not make a record unreachable.
    pub fn from_json(value: &str) -> Self {
        serde_json::from_str(value).unwrap_or_default()
    }
}

/// The emotional tone of a memory.
///
/// Not every memory has a tone — a preference about punctuation has none — but the
/// ones that do carry information the agent can use. A record about a failed
/// deployment is unpleasant and arousing; a record about a fact is neither. The
/// tone is what lets the system keep the memorable thing and drop the flat one.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Affect {
    /// The tone, in `[-1, 1]`. Negative is unpleasant.
    pub valence: f64,
    /// The intensity, in `[0, 1]`.
    pub arousal: f64,
}

impl Affect {
    /// A neutral record.
    pub fn neutral() -> Self {
        Affect::default()
    }

    /// An unpleasant, strongly felt record.
    pub fn negative() -> Self {
        Affect {
            valence: -0.7,
            arousal: 0.7,
        }
    }

    /// A pleasant, calm record.
    pub fn positive() -> Self {
        Affect {
            valence: 0.6,
            arousal: 0.3,
        }
    }

    /// The record with its tone clamped into range.
    pub fn clamped(self) -> Self {
        Affect {
            valence: if self.valence.is_finite() {
                self.valence.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            arousal: if self.arousal.is_finite() {
                self.arousal.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }

    /// How much the record is felt, in `[0, 1]`.
    ///
    /// Arousal dominates: a strongly felt memory survives longer than a calm one,
    /// whether it is pleasant or not.
    pub fn intensity(&self) -> f64 {
        self.arousal.clamp(0.0, 1.0)
    }

    /// Infer the tone of a text.
    ///
    /// The model may state a tone when it writes a memory, but it usually will not,
    /// and a memory whose tone is always neutral never uses the affect dimension at
    /// all. This is a small lexical inference: it reads the emotional words in the
    /// text and gives a record a tone, so a memory about a failure fades more slowly
    /// than a memory about a preference.
    ///
    /// It is deliberately crude. A record that states its own tone keeps that tone.
    pub fn infer(text: &str) -> Self {
        let lowered = text.to_lowercase();
        let mut valence = 0.0f64;
        let mut arousal = 0.0f64;
        let mut count = 0usize;
        for (word, weight) in POSITIVE_WORDS {
            if contains_word(&lowered, word) {
                valence += weight;
                arousal += weight * 0.4;
                count += 1;
            }
        }
        for (word, weight) in NEGATIVE_WORDS {
            if contains_word(&lowered, word) {
                valence -= weight;
                arousal += weight * 0.6;
                count += 1;
            }
        }
        if count == 0 {
            return Affect::neutral();
        }
        // The tone is the average of the emotional words, not their sum: a long
        // sentence is not more emotional than a short one.
        let scale = count as f64;
        Affect {
            valence: (valence / scale).clamp(-1.0, 1.0),
            arousal: (arousal / scale).clamp(0.0, 1.0),
        }
    }
}

/// The words that read as pleasant.
const POSITIVE_WORDS: &[(&str, f64)] = &[
    ("works", 0.6),
    ("working", 0.5),
    ("fixed", 0.7),
    ("passes", 0.7),
    ("passed", 0.7),
    ("success", 0.8),
    ("succeeded", 0.8),
    ("resolved", 0.6),
    ("improved", 0.6),
    ("faster", 0.5),
    ("better", 0.5),
    ("complete", 0.5),
    ("clean", 0.4),
    ("good", 0.4),
];

/// The words that read as unpleasant.
const NEGATIVE_WORDS: &[(&str, f64)] = &[
    ("failed", 0.8),
    ("fails", 0.8),
    ("failure", 0.9),
    ("error", 0.6),
    ("crash", 0.8),
    ("broke", 0.7),
    ("broken", 0.7),
    ("timeout", 0.6),
    ("timed out", 0.7),
    ("denied", 0.6),
    ("rejected", 0.6),
    ("regression", 0.7),
    ("corrupt", 0.9),
    ("lost", 0.6),
    ("stuck", 0.6),
    ("hang", 0.6),
    ("hangs", 0.6),
    ("bad", 0.4),
];

/// Whether the text contains a word, as a whole word.
fn contains_word(text: &str, word: &str) -> bool {
    text.split(|character: char| !character.is_alphanumeric())
        .any(|token| token == word)
}

/// The retention policy for one memory type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetentionPolicy {
    /// How long a record lives, in days. Zero means "until revoked".
    pub retention_days: u64,
    /// The maximum number of live records of this type in a scope. Zero means unbounded.
    pub max_items: usize,
    /// How fast the record's relevance decays per day, in `[0, 1]`.
    pub decay: f64,
}

impl RetentionPolicy {
    pub fn new(retention_days: u64) -> Self {
        RetentionPolicy {
            retention_days,
            max_items: 0,
            decay: 0.0,
        }
    }

    pub fn with_max_items(mut self, max_items: usize) -> Self {
        self.max_items = max_items;
        self
    }

    pub fn with_decay(mut self, decay: f64) -> Self {
        self.decay = decay.clamp(0.0, 1.0);
        self
    }
}
