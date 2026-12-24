#![forbid(unsafe_code)]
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
//! ```no_run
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
//! ```no_run
//! use phoenix_verification::run_integrity_ratchet;
//! use std::path::Path;
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! // Check integrity against baseline
//! let result = run_integrity_ratchet(Path::new(".")).await?;
//! # Ok(())
//! # }
//! ```
pub mod dashboard;

pub use dashboard::{generate_dashboard, generate_status_report, VerificationDashboard};
pub use phoenix_verification_counterexamples::{
    Counterexample, CounterexampleRepository, CounterexampleStatistics, RegressionTest,
};
pub use phoenix_verification_engine::{EngineConfig, VerificationEngine, VerificationStatus};
pub use phoenix_verification_evidence::{
    EvidenceReport, EvidenceRepository, EvidenceStatistics, FailedProofInfo, HealthSummary,
    IntegrityCrateEvidence, IntegrityEvidence, RecentVerification, VerificationEvidence,
};
pub use phoenix_verification_harness::{
    execute_tool, load_baseline, run_integrity_ratchet, run_quality_gates, save_baseline,
    IntegrityRatchetResult, QualityGate, QualityGateResult, RiskLevel, ToolConfig,
    ToolExecutionResult,
};
pub use phoenix_verification_specifications::{
    generate_for_critical_function, CriticalityReason, SpecificationCategory,
};

/// Convenience function to create a default verification engine.
pub fn default_engine() -> VerificationEngine {
    VerificationEngine::new(EngineConfig::default())
}

/// Convenience function to run integrity ratchet on the Phoenix project root.
pub async fn check_integrity_ratchet(root: &str) -> anyhow::Result<IntegrityRatchetResult> {
    run_integrity_ratchet(root).await
}

/// Convenience function to run quality gates for a given crate and risk level.
pub async fn check_quality_gates(
    crate_path: &std::path::Path,
    risk_level: &RiskLevel,
) -> Vec<QualityGate> {
    run_quality_gates(crate_path, risk_level).await
}
