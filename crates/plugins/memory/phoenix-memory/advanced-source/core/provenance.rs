use serde::{Deserialize, Serialize};

/// Who/what produced a memory, used for authority and reconciliation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Stated by the user and confirmed.
    UserConfirmed,
    /// Observed as a tool/observation output.
    ToolObserved,
    /// Extracted from an imported document.
    ImportedDocument,
    /// Inferred by a model (lower authority until approved).
    ModelInferred,
    /// Derived by the system (e.g. consolidation/dreaming).
    SystemDerived,
}

impl SourceKind {
    /// Higher authority wins conflicts during reconciliation.
    pub fn authority_rank(&self) -> u8 {
        match self {
            SourceKind::UserConfirmed => 5,
            SourceKind::ToolObserved => 4,
            SourceKind::ImportedDocument => 3,
            SourceKind::SystemDerived => 2,
            SourceKind::ModelInferred => 1,
        }
    }
}

/// A byte/character span inside the source reference (for exact citation).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// A pointer to the origin of a fact, with an optional quote span.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub kind: SourceKind,
    /// Stable id of the thread / message / document / tool-run.
    pub ref_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    /// Free-form note (e.g. "line 42", "table 3").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Full provenance/lineage of a record: where it came from and how it evolved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    pub sources: Vec<SourceRef>,
    /// Record id that this one supersedes (if any).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    /// Ids of conflicting records kept as uncertainty rather than overwritten.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
}
