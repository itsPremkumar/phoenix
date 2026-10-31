//! Stable memory row vocabulary shared with the real SurrealDB repository.

#[derive(Debug, Clone)]
pub struct MemoryRow {
    pub id: String,
    pub kind: String,
    pub scope: String,
    pub workspace: Option<String>,
    pub agent_id: Option<String>,
    pub content: String,
    pub summary: Option<String>,
    pub source_kind: Option<String>,
    pub source_ref: Option<String>,
    pub confidence: f64,
    pub salience: f64,
    pub tags: String,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: Option<String>,
    pub content_hash: Option<String>,
    pub superseded_by: Option<String>,
    pub metadata: Option<String>,
    pub memory_key: Option<String>,
    pub provenance: Option<String>,
    pub state: Option<String>,
    pub importance: f64,
    pub uncertainty: f64,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub observed_at: Option<String>,
    pub accessed_at: Option<String>,
    pub access_count: i64,
    pub embedding: Option<Vec<u8>>,
    pub embedding_dim: Option<i64>,
    pub embedding_model: Option<String>,
    pub affect_valence: f64,
    pub affect_arousal: f64,
    pub success_count: i64,
    pub failure_count: i64,
    pub last_reinforced_at: Option<String>,
}

impl MemoryRow {
    /// Construct a data record with neutral defaults, without opening a datastore.
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        scope: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: id.into(),
            kind: kind.into(),
            scope: scope.into(),
            content: content.into(),
            workspace: None,
            agent_id: None,
            summary: None,
            source_kind: None,
            source_ref: None,
            confidence: 0.5,
            salience: 0.5,
            tags: String::new(),
            created_at: now.clone(),
            updated_at: now,
            expires_at: None,
            content_hash: None,
            superseded_by: None,
            metadata: None,
            memory_key: None,
            provenance: None,
            state: Some("active".into()),
            importance: 0.5,
            uncertainty: 0.5,
            valid_from: None,
            valid_to: None,
            observed_at: None,
            accessed_at: None,
            access_count: 0,
            embedding: None,
            embedding_dim: None,
            embedding_model: None,
            affect_valence: 0.0,
            affect_arousal: 0.0,
            success_count: 0,
            failure_count: 0,
            last_reinforced_at: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingMemoryProposalRow {
    pub id: String,
    pub proposal_json: String,
    pub reason: String,
    pub created_at: String,
}
