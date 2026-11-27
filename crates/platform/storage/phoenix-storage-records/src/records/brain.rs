#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainFileRow {
    pub id: String,
    pub name: String,
    pub role: String,
    pub owns: Option<String>,
    pub digest: String,
    pub bytes: i64,
    pub last_backup_path: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrainProposalRow {
    pub id: String,
    pub owner_id: Option<String>,
    pub target_kind: String,
    pub target_name: String,
    pub content: Option<String>,
    pub diff: Option<String>,
    pub rationale: String,
    pub evidence_refs: String,
    pub confidence: Option<f64>,
    pub status: String,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct NewBrainProposal {
    pub owner_id: Option<String>,
    pub target_kind: String,
    pub target_name: String,
    pub content: Option<String>,
    pub diff: Option<String>,
    pub rationale: String,
    pub evidence_refs: Vec<String>,
    /// DL-05: a caller-omitted confidence stays `None`; it must never be
    /// replaced by a neutral 0.5 and presented as measured evidence.
    pub confidence: Option<f64>,
}
