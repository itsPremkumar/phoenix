//! Knowledge Graph Domain (KG) Specification.
//!
//! Models what Phoenix knows: Entities, Concepts, Documents, Chunks, and Claims,
//! with strict cryptographic provenance, bi-temporal validity, and contradiction tracking.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Person,
    Organization,
    Project,
    Concept,
    Topic,
    Document,
    DocumentChunk,
    Repository,
    CodeSymbol,
    Location,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Unverified,
    SourceSupported,
    UserConfirmed,
    ModelInferred,
    Contradicted,
    Retracted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeEntity {
    pub id: String,
    pub canonical_id: String,
    pub name: String,
    pub kind: EntityKind,
    pub description: Option<String>,
    pub properties: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeClaim {
    pub id: String,
    pub subject_entity_id: String,
    pub predicate: String,
    pub object_value: String,
    pub confidence: f32,
    pub status: ClaimStatus,
    /// Bi-temporal validity: observation time vs asserted fact lifetime
    pub valid_from: Option<DateTime<Utc>>,
    pub valid_until: Option<DateTime<Utc>>,
    pub source_chunk_hash: String,
    pub contradiction_notes: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvenanceRecord {
    pub claim_id: String,
    pub chunk_id: String,
    pub document_id: String,
    pub source_uri: Option<String>,
    pub chunk_hash: String,
    pub quote_excerpt: String,
    pub verified_at: DateTime<Utc>,
}
