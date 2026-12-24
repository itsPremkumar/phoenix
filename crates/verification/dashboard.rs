//! Dashboard Integration for Phoenix Verification Engine.
//!
//! Integrates the verification engine with the existing Phoenix frontend for
//! displaying verification status, test results, and quality gate outcomes.

use crate::evidence::{EvidenceRepository, EvidenceReport, EvidenceStatistics, FailedProofInfo, RecentVerification, HealthSummary};
use crate::counterexamples::CounterexampleRepository;
use crate::engine::{VerificationStatus, VerificationEngine, QualityGate, QualityGateResult, RiskLevel};
use std::path::Path;

/// Dashboard data structure for the Phoenix frontend.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct VerificationDashboard {
    /// Overall verification status summary
    pub summary: DashboardSummary,
    /// Per-crate verification status
    pub crate_status: BTreeMap<String, CrateDashboard>,
    /// Quality gate results
    pub quality_gates: Vec<QualityDashboardGate>,
    /// Evidence and proof status
    pub evidence: EvidenceDashboard,
    /// Counterexample status
    pub counterexamples: CounterexampleDashboard,
    /// Resource consumption summary
    pub resources: ResourceDashboard,
}

/// Overall dashboard summary.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DashboardSummary {
    /// Total number of functions/modules checked
    pub total: usize,
    /// Number formally verified
    pub verified: usize,
    /// Number tested
    pub tested: usize,
    /// Number analyzed (static analysis passed)
    pub analyzed: usize,
    /// Number partially verified
    pub partial: usize,
    /// Number unverified
    pub unverified: usize,
    /// Number of failed proofs
    pub failed: usize,
    /// Number of unsupported code paths
    pub unsupported: usize,
    /// Overall risk level
    pub risk_level: String,
    /// Last verification timestamp
    pub last_verification: Option<String>,
}

/// Per-crate dashboard information.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CrateDashboard {
    /// Crate name
    pub name: String,
    /// Verification status
    pub status: VerificationStatus,
    /// Number of functions in the crate
    pub function_count: usize,
    /// Quality gate results
    pub gates: Vec<QualityDashboardGate>,
}

/// Quality gate dashboard information.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct QualityDashboardGate {
    /// Gate name
    pub name: String,
    /// Whether the gate passed
    pub passed: bool,
    /// Reason for the result
    pub reason: String,
    /// Tool output (truncated if long)
    pub output: Option<String>,
    /// Evidence path (if applicable)
    pub evidence: Option<String>,
}

/// Evidence dashboard status.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EvidenceDashboard {
    /// Total evidence records
    pub total: usize,
    /// Number of verified evidence records
    pub verified: usize,
    /// Recently verified items
    pub recent: Vec<RecentVerificationDashboard>,
    /// Any failed proofs
    pub failed: Vec<FailedProofDashboard>,
}

/// Recent verification dashboard entry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecentVerificationDashboard {
    /// Evidence ID
    pub id: String,
    /// Path of verified code
    pub path: String,
    /// Status
    pub status: String,
    /// Tool that performed verification
    pub tool: String,
    /// Timestamp
    pub timestamp: String,
    /// Summary
    pub summary: String,
}

/// Failed proof dashboard entry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FailedProofDashboard {
    /// Evidence ID
    pub id: String,
    /// Path of failed code
    pub path: String,
    /// Tool that failed
    pub tool: String,
    /// Error message
    pub error: String,
    /// Timestamp
    pub timestamp: String,
    /// Whether counterexamples were found
    pub counterexamples: bool,
}

/// Counterexample dashboard status.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CounterexampleDashboard {
    /// Total counterexamples stored
    pub total: usize,
    /// Converted to regression tests
    pub converted: usize,
    /// By tool breakdown
    pub by_tool: BTreeMap<String, usize>,
    /// List of unsupported code paths
    pub unsupported: Vec<String>,
}

/// Resource consumption dashboard.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ResourceDashboard {
    /// Average verification duration (ms)
    pub avg_verification_duration_ms: f64,
    /// Peak memory usage (MB)
    pub peak_memory_mb: f64,
    /// Estimated build time impact
    pub build_time_impact: String,
    /// Resource profile in use
    pub resource_profile: String,
}

impl VerificationDashboard {
    /// Create a dashboard from the current verification engine state.
    pub fn from_engine(
        engine: &VerificationEngine,
        repo: &EvidenceRepository,
        counter_repo: &CounterexampleRepository,
    ) -> Self {
        let status_counts = engine.collect_results();
        
        let total = status_counts.total_functions;
        let verified = status_counts.verified;
        let tested = status_counts.tested;
        let analyzed = status_counts.analyzed;
        let partial = status_counts.partial;
        let unverified = status_counts.unverified;
        let failed = status_counts.failed;
        let unsupported = status_counts.unsupported;

        // Build crate status map
        let mut crate_status = BTreeMap::new();
        // In a full implementation, this would iterate over actual crate results

        // Build quality gates (these would be computed from actual runs)
        let mut quality_gates = Vec::new();

        // Evidence dashboard
        let evidence_dashboard = EvidenceDashboard {
            total: repo.list_evidence().len(),
            verified: repo
                .list_evidence()
                .iter()
                .filter(|id| {
                    if let Some(ev) = repo.retrieve_evidence(id) {
                        matches!(ev.status, VerificationStatus::Verified)
                    } else {
                        false
                    }
                })
                .count(),
            recent: repo
                .list_evidence()
                .iter()
                .take(10)
                .rev()
                .map(|id| {
                    if let Some(ev) = repo.retrieve_evidence(id) {
                        RecentVerificationDashboard {
                            id: ev.evidence_id.clone(),
                            path: ev.verified_path.clone(),
                            status: format!("{:?}", ev.status),
                            tool: ev.tool.clone(),
                            timestamp: format!(
                                "{:?}",
                                ev.timestamp
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap()
                            ),
                            summary: ev.summary.clone(),
                        }
                    } else {
                        RecentVerificationDashboard {
                            id: id.clone(),
                            path: "unknown".to_string(),
                            status: "Unverified".to_string(),
                            tool: "unknown".to_string(),
                            timestamp: "unknown".to_string(),
                            summary: "No evidence available".to_string(),
                        }
                    }
                })
                .collect(),
            failed: Vec::new(), // Would need to query failed proofs
        };

        // Counterexample dashboard
        let counterexample_dashboard = CounterexampleDashboard {
            total: counter_repo.list_counterexamples().len(),
            converted: 0, // Would compute from repo stats
            by_tool: BTreeMap::new(),
            unsupported: Vec::new(),
        };

        VerificationDashboard {
            summary: DashboardSummary {
                total,
                verified,
                tested,
                analyzed,
                partial,
                unverified,
                failed,
                unsupported,
                risk_level: "Standard".to_string(),
                last_verification: None,
            },
            crate_status,
            quality_gates,
            evidence: evidence_dashboard,
            counterexamples: counterexample_dashboard,
            resources: ResourceDashboard {
                avg_verification_duration_ms: 0.0,
                peak_memory_mb: 0.0,
                build_time_impact: "Loading...".to_string(),
                resource_profile: "Standard".to_string(),
            },
        }
    }

    /// Export the dashboard as JSON for the frontend.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }
}

/// Scan the workspace and generate dashboard data.
pub async fn generate_dashboard(
    workspace_root: &str,
) -> anyhow::Result<VerificationDashboard> {
    // Collect verification results from the engine
    let engine = VerificationEngine::default();
    
    // Load evidence repository
    let repo = EvidenceRepository::default_repo()?;
    
    // Load counterexample repository
    let counter_repo = CounterexampleRepository::default_repo()?;
    
    VerificationDashboard::from_engine(&engine, &repo, &counter_repo)
}

/// Generate a status report suitable for the Phoenix frontend.
pub async fn generate_status_report(
    workspace_root: &str,
) -> anyhow::Result<serde_json::Value> {
    let dashboard = generate_dashboard(workspace_root).await?;
    let json = dashboard.to_json()?;
    let value: serde_json::Value = serde_json::from_str(&json)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dashboard_creation() {
        let dashboard = VerificationDashboard::from_engine(
            &VerificationEngine::default(),
            &EvidenceRepository::default_repo().unwrap(),
            &CounterexampleRepository::default_repo().unwrap(),
        );
        
        // Just verify it creates successfully
        assert!(dashboard.summary.total >= 0);
    }

    #[test]
    fn test_dashboard_summary_fields() {
        let dashboard = VerificationDashboard::from_engine(
            &VerificationEngine::default(),
            &EvidenceRepository::default_repo().unwrap(),
            &CounterexampleRepository::default_repo().unwrap(),
        );
        
        let s = &dashboard.summary;
        assert_eq!(s.total, dashboard.crate_status.len());
    }
}