//! Backend-neutral memory records and pure vector helpers.
//! Recovered from the existing contract vocabulary, without database code.

use crate::MemoryRow;

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryRelationRow {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    pub relation: String,
    pub weight: f64,
    pub metadata: String,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryPreferenceRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub key: String,
    pub value: String,
    pub category: String,
    pub sensitivity: String,
    pub consent: String,
    pub confidence: f64,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemorySummaryRow {
    pub id: String,
    pub scope: String,
    pub thread_id: Option<String>,
    pub kind: String,
    pub content: String,
    pub covers_from: Option<String>,
    pub covers_to: Option<String>,
    pub message_count: i64,
    pub source_ids: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryConflictRow {
    pub id: String,
    pub scope: String,
    pub subject: String,
    pub predicate: Option<String>,
    pub record_a: String,
    pub record_b: String,
    pub detail: String,
    pub status: String,
    pub resolution: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryLifecycleRow {
    pub kind: String,
    pub retention_days: i64,
    pub max_items: i64,
    pub decay: f64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryRecordFilter {
    pub kind: Option<String>,
    pub excluded_kinds: Vec<String>,
    pub scope: Option<String>,
    pub agent_id: Option<String>,
    pub state: Option<String>,
    pub live_only: bool,
    pub valid_at: Option<String>,
    pub contains: Option<String>,
}

impl MemoryRecordFilter {
    pub fn scoped(scope: impl Into<String>) -> Self {
        Self {
            scope: Some(scope.into()),
            ..Default::default()
        }
    }
    pub fn of_kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexicalHit {
    pub record_id: String,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct VectorCandidate {
    pub row: MemoryRow,
    pub embedding: Vec<f32>,
    pub embedding_dim: i64,
    pub embedding_model: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NativeMemoryHit {
    pub row: MemoryRow,
    pub fusion: f64,
    pub lexical_rank: Option<usize>,
    pub vector_rank: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryRecordPatch {
    pub content: Option<String>,
    pub summary: Option<String>,
    pub confidence: Option<f64>,
    pub salience: Option<f64>,
    pub importance: Option<f64>,
    pub uncertainty: Option<f64>,
    pub state: Option<String>,
    pub expires_at: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub affect_valence: Option<f64>,
    pub affect_arousal: Option<f64>,
}

impl MemoryRecordPatch {
    pub fn with_state(state: &str) -> Self {
        Self {
            state: Some(state.into()),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MemoryAffect {
    pub valence: f64,
    pub arousal: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryHealthCounters {
    pub live: usize,
    pub expired: usize,
    pub superseded: usize,
    pub refuted: usize,
    pub embedded: usize,
    pub vectors: usize,
    pub missing_from_index: usize,
    pub orphaned_index: usize,
    pub open_conflicts: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryAge {
    pub kind: String,
    pub count: usize,
    pub average_age_days: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryCapture {
    pub source_kind: String,
    pub kind: String,
    pub count: usize,
    pub last_captured_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConsolidationProposalRow {
    pub id: String,
    pub scope: String,
    pub plan: String,
    pub status: String,
    pub note: Option<String>,
    pub created_at: String,
    pub applied_at: Option<String>,
}

pub fn decode_embedding(bytes: &[u8], dim: i64) -> Option<Vec<f32>> {
    let dim = usize::try_from(dim).ok().filter(|dim| *dim > 0)?;
    let expected = dim.checked_mul(std::mem::size_of::<f32>())?;
    if bytes.len() < expected {
        return None;
    }
    let mut vector = Vec::with_capacity(dim);
    for chunk in bytes[..expected].chunks_exact(4) {
        let value = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        if !value.is_finite() {
            return None;
        }
        vector.push(value);
    }
    Some(vector)
}

pub fn encode_embedding(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len()
        || a.is_empty()
        || a.len() > 8192
        || a.iter().chain(b).any(|value| !value.is_finite())
    {
        return 0.0;
    }
    let dot = a
        .iter()
        .zip(b)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum::<f64>();
    let norm = |values: &[f32]| {
        values
            .iter()
            .map(|value| f64::from(*value).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    let denominator = norm(a) * norm(b);
    if denominator == 0.0 {
        0.0
    } else {
        (dot / denominator).clamp(-1.0, 1.0)
    }
}
