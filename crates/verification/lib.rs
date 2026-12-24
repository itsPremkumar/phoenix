//! Phoenix Formal Verification & Quality Engineering Engine
//!
//! # Overview
//!
//! This crate provides a comprehensive formal verification and quality engineering
//! subsystem for the Phoenix AI Agent platform. It integrates multiple verification
//! tools and manages the verification lifecycle from specification generation
//! through proof execution to evidence collection.
//!
//! # Modules
//!
//! - `engine` - Main verification orchestration and status management
//! - `specifications` - Automatic specification generation for critical functions
//! - `harness` - Integration with verification tools (Kani, Creusot, Verus, Miri,
//!   Clippy, cargo-audit, cargo-deny)
//! - `evidence` - Evidence collection, storage, and retrieval
//! - `counterexamples` - Counterexample preservation and regression test generation
//!
//! # Usage
//!
//! ## Basic verification workflow
//!
//! ```
//! use phoenix_verification::{VerificationEngine, EngineConfig};
//! use std::path::Path;
//!
//! // Create engine with standard configuration
//! let config = EngineConfig::default();
//! let mut engine = VerificationEngine::new(config);
//!
//! // Verify a crate
//! let results = engine.verify_crate("crates/kernel/phoenix-core/Cargo.toml").await;
//! ```
//!
//! ## Risk-based quality gates
//!
//! ```
//! use phoenix_verification::{run_quality_gates, RiskLevel};
//! use std::path::Path;
//!
//! // Run all gates for high-risk code
//! let crate_path = Path::new("crates/test");
//! let risk = RiskLevel::High;
//! let gates = run_quality_gates(crate_path, &risk);
//! ```
//!
//! ## Integrity ratchet
//!
//! ```
//! use phoenix_verification::run_integrity_ratchet;
//! use std::path::Path;
//!
//! // Check integrity against baseline
//! let result = run_integrity_ratchet("C:\\Phoenix").await?;
//! let comparison = result.compare_to_baseline(&baseline);
//! ```

use crate::engine::VerificationEngine;
pub use crate::engine::VerificationStatus;

pub use crate::specifications::generate_for_critical_function;
pub use crate::specifications::CriticalityReason;
pub use crate::specifications::SpecificationCategory;

pub use crate::harness::{
    execute_tool, ToolConfig, ToolExecutionResult, QualityGate, QualityGateResult,
    RiskLevel, run_quality_gates, run_integrity_ratchet, IntegrityRatchetResult,
    save_baseline, load_baseline,
};

pub use crate::evidence::{
    VerificationEvidence, IntegrityEvidence, IntegrityCrateEvidence,
    EvidenceRepository, EvidenceStatistics, EvidenceReport, FailedProofInfo,
    RecentVerification, HealthSummary,
};

pub use crate::counterexamples::{
    Counterexample, CounterexampleRepository, CounterexampleStatistics,
    RegressionTest,
}

/// Convenience function to create a default verification engine.
pub fn default_engine() -> VerificationEngine {
    VerificationEngine::new(EngineConfig::default())
}

/// Convenience function to run integrity ratchet on the Phoenix project root.
pub async fn check_integrity_ratchet(
    root: &str,
) -> anyhow::Result<IntegrityRatchetResult> {
    run_integrity_ratchet(root).await
}

/// Convenience function to run quality gates for a given crate and risk level.
pub async fn check_quality_gates(
    crate_path: &std::path::Path,
    risk_level: &RiskLevel,
) -> Vec<QualityGate> {
    run_quality_gates(crate_path, risk_level).await
}

/// Generate a verification dashboard for the frontend.
pub async fn generate_dashboard(
    workspace_root: &str,
) -> anyhow::Result<VerificationDashboard> {
    generate_dashboard(workspace_root).await
}

/// Generate a status report JSON for the Phoenix frontend.
pub async fn generate_status_report(
    workspace_root: &str,
) -> anyhow::Result<serde_json::Value> {
    generate_status_report(workspace_root).await
}

mod engine;
mod specifications;
mod harness;
mod evidence;
mod counterexamples;
mod dashboard;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_engine_creation() {
        let engine = default_engine();
        // Just verify it creates successfully
        let _ = engine;
    }

    #[test]
    fn test_convenience_functions() {
        // These should compile without error
        let _ = check_integrity_ratchet;
        let _ = check_quality_gates;
    }
}