//! Recovered backend-neutral contracts; no database implementation.

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactLineage {
    pub id: String,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub path: String,
    pub kind: String,
    pub digest: String,
    pub previous_digest: Option<String>,
    pub tool: Option<String>,
    pub bytes: i64,
    pub created_at: String,
}

pub fn content_digest(content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content);
    let digest = hasher.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
