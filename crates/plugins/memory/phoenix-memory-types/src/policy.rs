use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryState {
    Active,
    Superseded,
    Refuted,
    Expired,
    Deleted,
    Forgotten,
    Derived,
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

    pub fn is_live(&self) -> bool {
        matches!(self, MemoryState::Active)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Public,
    Normal,
    Private,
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

    pub fn is_shareable(&self) -> bool {
        matches!(self, Sensitivity::Public | Sensitivity::Normal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    Granted,
    Withheld,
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

    pub fn is_applicable(&self) -> bool {
        matches!(self, Consent::Granted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    DerivedFrom,
    Supports,
    Contradicts,
    Supersedes,
    RelatesTo,
    PartOf,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceSource {
    pub kind: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub observed_at: Option<String>,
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

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn from_json(value: &str) -> Self {
        serde_json::from_str(value).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct Affect {
    pub valence: f64,
    pub arousal: f64,
}

impl Affect {
    pub fn neutral() -> Self {
        Affect::default()
    }

    pub fn negative() -> Self {
        Affect {
            valence: -0.7,
            arousal: 0.7,
        }
    }

    pub fn positive() -> Self {
        Affect {
            valence: 0.6,
            arousal: 0.3,
        }
    }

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

    pub fn intensity(&self) -> f64 {
        self.arousal.clamp(0.0, 1.0)
    }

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
        let scale = count as f64;
        Affect {
            valence: (valence / scale).clamp(-1.0, 1.0),
            arousal: (arousal / scale).clamp(0.0, 1.0),
        }
    }
}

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

fn contains_word(text: &str, word: &str) -> bool {
    text.split(|character: char| !character.is_alphanumeric())
        .any(|token| token == word)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetentionPolicy {
    pub retention_days: u64,
    pub max_items: usize,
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
