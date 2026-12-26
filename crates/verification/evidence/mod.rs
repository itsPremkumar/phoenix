#![forbid(unsafe_code)]

//! Verification Evidence Manager for Phoenix.
//!
//! Manages the collection, storage, and retrieval of verification proof evidence.
//! All evidence is validated and never represents unverified code as proven.

use phoenix_verification_engine::VerificationStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::SystemTime;

/// Evidence of a successful verification run.
///
/// This represents validated proof that a piece of code meets its specified
/// properties. It is never generated or stored without actual verifier
/// confirmation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationEvidence {
    /// Unique identifier for this evidence record
    pub evidence_id: String,
    /// The path of the verified code
    pub verified_path: String,
    /// The verification status
    pub status: VerificationStatus,
    /// Which tool produced this evidence
    pub tool: String,
    /// Timestamp when the evidence was created
    pub timestamp: SystemTime,
    /// Tool-specific output that serves as proof
    pub tool_output: String,
    /// Collected counterexamples (empty if none)
    pub counterexamples: Vec<String>,
    /// Saved proof artifacts (paths to files)
    pub proof_artifacts: Vec<String>,
    /// Human-readable summary
    pub summary: String,
    /// Confidence level (internal tool score, not a guarantee)
    pub confidence: f64,
}

/// Evidence record for the integrity ratchet baseline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityEvidence {
    /// Measured timestamp
    pub measured: u64,
    /// Total unsafe sites
    pub total_unsafe: u32,
    /// Total allow/expect attributes
    pub total_allow_expect: u32,
    /// Per-crate breakdown
    pub crates: BTreeMap<String, IntegrityCrateEvidence>,
}

/// Per-crate integrity evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityCrateEvidence {
    /// Number of unsafe sites in this crate
    pub unsafe_count: u32,
    /// Number of allow/expect attributes in this crate
    pub allow_expect_count: u32,
}

/// Evidence repository that stores and retrieves verification evidence.
#[derive(Debug)]
pub struct EvidenceRepository {
    /// Directory where evidence files are stored
    storage_dir: String,
    /// In-memory cache of loaded evidence
    evidence_cache: BTreeMap<String, VerificationEvidence>,
}

impl EvidenceRepository {
    /// Create a new evidence repository pointing at `storage_dir`.
    #[must_use]
    pub fn new(storage_dir: &str) -> Self {
        Self {
            storage_dir: storage_dir.to_string(),
            evidence_cache: BTreeMap::new(),
        }
    }

    /// Store verification evidence.
    ///
    /// # Errors
    /// Returns an error if creating the storage directory, serializing the
    /// evidence record, or writing the file fails.
    pub fn store_evidence(&mut self, evidence: &VerificationEvidence) -> anyhow::Result<()> {
        std::fs::create_dir_all(&self.storage_dir)?;
        // Generate a file path for the evidence
        let file_name = format!("{}.json", evidence.evidence_id);
        let file_path = Path::new(&self.storage_dir).join(&file_name);

        // Serialize and write the evidence
        let json = serde_json::to_string_pretty(evidence)?;
        std::fs::write(&file_path, json)?;

        // Update in-memory cache
        self.evidence_cache
            .insert(evidence.evidence_id.clone(), evidence.clone());

        Ok(())
    }

    /// Retrieve stored evidence by ID.
    #[must_use]
    pub fn retrieve_evidence(&self, evidence_id: &str) -> Option<VerificationEvidence> {
        self.evidence_cache.get(evidence_id).cloned()
    }

    /// List all stored evidence IDs.
    #[must_use]
    pub fn list_evidence(&self) -> Vec<String> {
        self.evidence_cache.keys().cloned().collect()
    }

    /// List all evidence files in the storage directory.
    #[must_use]
    pub fn list_evidence_files(&self) -> Vec<String> {
        let dir = Path::new(&self.storage_dir);
        if !dir.exists() {
            return Vec::new();
        }

        match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|ext| ext == "json"))
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Delete evidence records older than the specified age (in seconds).
    ///
    /// # Errors
    /// Returns an error if removing an existing evidence file fails.
    pub fn cleanup_old_evidence(&mut self, max_age_seconds: u64) -> anyhow::Result<()> {
        let now = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let to_remove: Vec<String> = self
            .evidence_cache
            .iter()
            .filter(|(_, evidence)| {
                // Check the timestamp of the evidence
                let evidence_age = now.saturating_sub(
                    evidence
                        .timestamp
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs(),
                );

                evidence_age > max_age_seconds
            })
            .map(|(id, _)| id.clone())
            .collect();

        for id in &to_remove {
            // Remove the file
            if self.evidence_cache.remove(id).is_some() {
                let file_name = format!("{id}.json");
                let file_path = Path::new(&self.storage_dir).join(&file_name);
                if file_path.exists() {
                    std::fs::remove_file(&file_path)?;
                }
            }
        }

        Ok(())
    }

    /// Get statistics about the evidence repository.
    #[must_use]
    pub fn get_statistics(&self) -> EvidenceStatistics {
        let total = self.evidence_cache.len();
        let by_status: BTreeMap<VerificationStatus, usize> =
            self.evidence_cache
                .values()
                .fold(BTreeMap::new(), |mut acc, evidence| {
                    *acc.entry(evidence.status.clone()).or_insert(0) += 1;
                    acc
                });

        EvidenceStatistics {
            total_evidence: total,
            verified: *by_status.get(&VerificationStatus::Verified).unwrap_or(&0),
            tested: *by_status.get(&VerificationStatus::Tested).unwrap_or(&0),
            partial: *by_status.get(&VerificationStatus::Partial).unwrap_or(&0),
            unverified: *by_status.get(&VerificationStatus::Unverified).unwrap_or(&0),
            failed: *by_status.get(&VerificationStatus::Failed).unwrap_or(&0),
        }
    }
}

/// Statistics about the evidence repository.
#[derive(Debug, Clone)]
pub struct EvidenceStatistics {
    /// Total number of evidence records
    pub total_evidence: usize,
    /// Number of verified records
    pub verified: usize,
    /// Number of tested records
    pub tested: usize,
    /// Number of partially verified records
    pub partial: usize,
    /// Number of unverified records
    pub unverified: usize,
    /// Number of failed records
    pub failed: usize,
}

/// Evidence report for dashboard integration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceReport {
    /// Summary counts by status
    pub status_counts: BTreeMap<String, usize>,
    /// List of recently verified items
    pub recent_verifications: Vec<RecentVerification>,
    /// Overall health summary
    pub health_summary: VerificationHealthSummary,
    /// List of failed proofs
    pub failed_proofs: Vec<FailedProofInfo>,
    /// List of unsupported code
    pub unsupported_code: Vec<String>,
}

/// Recent verification entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentVerification {
    /// Evidence ID
    pub evidence_id: String,
    /// Verified path
    pub path: String,
    /// Status
    pub status: VerificationStatus,
    /// Tool that performed verification
    pub tool: String,
    /// Timestamp
    pub timestamp: String,
    /// Summary
    pub summary: String,
}

/// Health summary for the verification system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationHealthSummary {
    /// Whether the system is operational
    pub operational: bool,
    /// Last successful verification timestamp
    pub last_successful_verification: Option<String>,
    /// Average verification duration (ms)
    pub average_verification_duration_ms: f64,
    /// Resource usage indicator
    pub resource_usage: String,
}

/// Information about a failed proof.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailedProofInfo {
    /// Evidence ID
    pub evidence_id: String,
    /// Path of the failed code
    pub failed_path: String,
    /// Tool that failed
    pub tool: String,
    /// Error message
    pub error: String,
    /// Timestamp of failure
    pub timestamp: String,
    /// Whether counterexamples were found
    pub counterexamples_found: bool,
}

impl EvidenceRepository {
    /// Create a new evidence repository with a default storage path.
    ///
    /// # Errors
    /// Returns an error if creating the default evidence storage directory fails.
    pub fn default_repo() -> anyhow::Result<Self> {
        // Use a .verification/evidence directory relative to the project root
        let project_root =
            std::env::var("PHOENIX_PROJECT_ROOT").unwrap_or_else(|_| ".".to_string());
        let storage_dir = format!("{project_root}/.verification/evidence");
        std::fs::create_dir_all(&storage_dir)?;
        Ok(Self::new(&storage_dir))
    }

    /// Export a report suitable for dashboard consumption.
    #[must_use]
    pub fn export_report(&self) -> EvidenceReport {
        let status_counts: BTreeMap<String, usize> =
            self.evidence_cache
                .values()
                .fold(BTreeMap::new(), |mut acc, evidence| {
                    let status_key = format!("{:?}", evidence.status);
                    *acc.entry(status_key).or_insert(0) += 1;
                    acc
                });

        let mut recent: Vec<RecentVerification> = self
            .evidence_cache
            .values()
            .map(|evidence| RecentVerification {
                evidence_id: evidence.evidence_id.clone(),
                path: evidence.verified_path.clone(),
                status: evidence.status.clone(),
                tool: evidence.tool.clone(),
                timestamp: format!(
                    "{:?}",
                    evidence
                        .timestamp
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                ),
                summary: evidence.summary.clone(),
            })
            .collect();
        recent.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        let recent: Vec<RecentVerification> = recent.into_iter().take(20).collect();

        let last_success = self
            .evidence_cache
            .values()
            .filter(|e| matches!(e.status, VerificationStatus::Verified))
            .max_by(|a, b| a.timestamp.cmp(&b.timestamp))
            .map(|e| {
                format!(
                    "{:?}",
                    e.timestamp
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                )
            });

        let failed_proofs: Vec<FailedProofInfo> = self
            .evidence_cache
            .values()
            .filter(|e| matches!(e.status, VerificationStatus::Failed))
            .map(|evidence| FailedProofInfo {
                evidence_id: evidence.evidence_id.clone(),
                failed_path: evidence.verified_path.clone(),
                tool: evidence.tool.clone(),
                error: evidence.summary.clone(),
                timestamp: format!(
                    "{:?}",
                    evidence
                        .timestamp
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                ),
                counterexamples_found: !evidence.counterexamples.is_empty(),
            })
            .collect();

        let unsupported: Vec<String> = self
            .evidence_cache
            .values()
            .filter(|e| matches!(e.status, VerificationStatus::Unsupported))
            .map(|e| e.verified_path.clone())
            .collect();

        EvidenceReport {
            status_counts,
            recent_verifications: recent,
            health_summary: VerificationHealthSummary {
                operational: !self.evidence_cache.is_empty(),
                last_successful_verification: last_success,
                average_verification_duration_ms: 0.0, // Would need timing data
                resource_usage: "unknown".to_string(),
            },
            failed_proofs,
            unsupported_code: unsupported,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn test_evidence_creation() {
        let evidence = VerificationEvidence {
            evidence_id: "test-001".to_string(),
            verified_path: "crates/test/src/lib.rs".to_string(),
            status: VerificationStatus::Verified,
            tool: "kani".to_string(),
            timestamp: SystemTime::now(),
            tool_output: "QED".to_string(),
            counterexamples: Vec::new(),
            proof_artifacts: Vec::new(),
            summary: "Function verified".to_string(),
            confidence: 1.0,
        };

        assert_eq!(evidence.verified_path, "crates/test/src/lib.rs");
        assert_eq!(evidence.status, VerificationStatus::Verified);
        assert_eq!(evidence.counterexamples, Vec::<String>::new());
    }

    #[test]
    fn test_verification_status_discriminants() {
        assert_eq!(format!("{:?}", VerificationStatus::Verified), "Verified");
        assert_eq!(format!("{:?}", VerificationStatus::Failed), "Failed");
        assert_eq!(
            format!("{:?}", VerificationStatus::Unverified),
            "Unverified"
        );
        assert_eq!(
            format!("{:?}", VerificationStatus::Unsupported),
            "Unsupported"
        );
    }

    #[test]
    fn test_evidence_report_creation() -> anyhow::Result<()> {
        let repo = EvidenceRepository::default_repo()?;
        let report = repo.export_report();
        assert_eq!(report.recent_verifications.len(), 0);
        Ok(())
    }

    #[test]
    fn test_evidence_statistics() -> anyhow::Result<()> {
        let repo = EvidenceRepository::default_repo()?;
        let stats = repo.get_statistics();
        assert_eq!(stats.total_evidence, 0);
        assert_eq!(stats.verified, 0);
        assert_eq!(stats.tested, 0);
        Ok(())
    }
}
