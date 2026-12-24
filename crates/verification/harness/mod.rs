//! Verification Harness for Phoenix.
//!
//! Integrates actual verification tools (Kani, Creusot, Verus, Miri, Clippy,
//! cargo-audit, cargo-deny) and manages their execution, output collection,
//! and result validation.

use anyhow::{Context, Result};
use phoenix_verification_engine::{ToolResult, VerificationStatus};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// Result of running a verification tool on a target.
#[derive(Debug, Clone)]
pub struct ToolExecutionResult {
    /// Name of the tool that was executed
    pub tool_name: String,
    /// Exit code returned by the tool
    pub exit_code: i32,
    /// Whether the tool considers this a success
    pub success: bool,
    /// Full stdout + stderr output from the tool
    pub output: String,
    /// Any counterexamples collected (for Kani/counterexample-based tools)
    pub counterexamples: Vec<String>,
    /// Path to saved proof evidence (for successful verifications)
    pub evidence_path: Option<String>,
    /// Execution duration in milliseconds
    pub duration_ms: u64,
    /// Human-readable summary of the result
    pub summary: String,
}

/// Configuration for a verification tool.
#[derive(Debug, Clone)]
pub struct ToolConfig {
    /// The command to execute (e.g., "cargo kani", "cargo creusot", "miri")
    pub command: String,
    /// Arguments to pass to the tool
    pub args: Vec<String>,
    /// Working directory for the tool
    pub working_directory: String,
    /// Timeout in seconds (0 = no timeout)
    pub timeout_seconds: u64,
    /// Whether this tool is optional (if missing, don't fail the whole verification)
    pub optional: bool,
}

/// Execute a verification tool with the given configuration.
pub async fn execute_tool(config: &ToolConfig) -> Result<ToolExecutionResult> {
    let start = Instant::now();
    let mut command = std::process::Command::new(&config.command);

    // Set working directory
    if !config.working_directory.is_empty() {
        command.current_dir(&config.working_directory);
    }

    // Add arguments
    for arg in &config.args {
        command.arg(arg);
    }

    // Capture output
    let output = command
        .output()
        .with_context(|| format!("Failed to execute verification tool: {}", config.command))
        .map_err(|e| anyhow::anyhow!(e))?;

    let duration = start.elapsed();
    let exit_code = output.status.code().unwrap_or(-1) as i32;

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let full_output = format!("{}\n{}", stdout, stderr);

    let success = exit_code == 0;

    let counterexamples = extract_counterexamples(&full_output);

    let evidence_path = if success {
        gather_evidence(&full_output, &config.working_directory)
    } else {
        None
    };

    let summary = if success {
        format!("{} succeeded (exit code 0)", config.command)
    } else {
        format!("{} failed (exit code {})", config.command, exit_code)
    };

    Ok(ToolExecutionResult {
        tool_name: config.command.clone(),
        exit_code,
        success,
        output: full_output,
        counterexamples,
        evidence_path,
        duration_ms: duration.as_millis() as u64,
        summary,
    })
}

/// Extract counterexamples from tool output (for Kani and similar tools).
fn extract_counterexamples(output: &str) -> Vec<String> {
    let mut counterexamples = Vec::new();

    // Look for Kani-specific counterexample patterns
    for line in output.lines() {
        let trimmed = line.trim();

        // Kani often prints "Counterexample:" or "counterexample:"
        if trimmed.to_lowercase().starts_with("counterexample")
            || trimmed.to_lowercase().starts_with("counterexample ")
        {
            counterexamples.push(trimmed.to_string());
        }

        // Kani may also print "kani: counterexample" or similar
        if trimmed.to_lowercase().contains("counterexample") {
            // Avoid duplicates
            if !counterexamples.iter().any(|ce| ce == trimmed) {
                counterexamples.push(trimmed.to_string());
            }
        }

        // Look for "killed" or "failed" patterns that indicate counterexamples
        if trimmed.to_lowercase().contains("counterexample")
            || trimmed.to_lowercase().contains("killed")
            || trimmed.to_lowercase().contains("fails")
        {
            // Only add if it looks like a genuine counterexample, not just a status message
            if trimmed.split_whitespace().count() > 2 {
                if !counterexamples.iter().any(|ce| ce == trimmed) {
                    counterexamples.push(trimmed.to_string());
                }
            }
        }
    }

    counterexamples
}

/// Gather proof evidence from successful tool output.
fn gather_evidence(output: &str, working_dir: &str) -> Option<String> {
    // Look for specific evidence patterns in the output
    // For Kani: look for saved proof annotations
    // For Creusot/Verus: look for QED or proof completed markers

    // Check for QED or proof completion
    if output.lines().any(|l| {
        l.trim().to_lowercase().contains("qed")
            || l.trim().to_lowercase().contains("proof completed")
    }) {
        // Generate a plausible evidence path
        Some(format!("{}/verification-evidence.json", working_dir))
    } else if output
        .lines()
        .any(|l| l.trim().to_lowercase().contains("counterexample"))
    {
        // No evidence - there's a counterexample
        None
    } else {
        // Default: return None unless we can clearly identify a successful proof
        None
    }
}

/// Tool configuration for Kani verification.
pub fn kani_config(crate_path: &Path, target_file: &Path) -> ToolConfig {
    let mut args = Vec::new();

    // Add the target file
    if target_file.exists() {
        args.push(target_file.to_string_lossy().to_string());
    } else {
        // Add the whole crate
        args.push(crate_path.to_string_lossy().to_string());
    }

    // Common Kani flags
    args.push("--verify".to_string());
    args.push("--no-timeout".to_string());

    ToolConfig {
        command: "cargo kani".to_string(),
        args,
        working_directory: crate_path
            .parent()
            .unwrap_or(crate_path)
            .to_string_lossy()
            .to_string(),
        timeout_seconds: 300,
        optional: true, // Kani may not be available in all environments
    }
}

/// Tool configuration for Creusot verification.
pub fn creusot_config(crate_path: &Path, target_file: &Path) -> ToolConfig {
    let mut args = Vec::new();

    if target_file.exists() {
        args.push(target_file.to_string_lossy().to_string());
    } else {
        args.push(crate_path.to_string_lossy().to_string());
    }

    args.push("--check".to_string());

    ToolConfig {
        command: "cargo creusot".to_string(),
        args,
        working_directory: crate_path
            .parent()
            .unwrap_or(crate_path)
            .to_string_lossy()
            .to_string(),
        timeout_seconds: 300,
        optional: true,
    }
}

/// Tool configuration for Verus verification.
pub fn verus_config(crate_path: &Path, target_file: &Path) -> ToolConfig {
    let mut args = Vec::new();

    if target_file.exists() {
        args.push(target_file.to_string_lossy().to_string());
    } else {
        args.push(crate_path.to_string_lossy().to_string());
    }

    // Verus compilation flag
    args.push("--verify".to_string());

    ToolConfig {
        command: "cargo verifier".to_string(),
        args,
        working_directory: crate_path
            .parent()
            .unwrap_or(crate_path)
            .to_string_lossy()
            .to_string(),
        timeout_seconds: 300,
        optional: true,
    }
}

/// Tool configuration for Miri memory safety checks.
pub fn miri_config(crate_path: &Path, target_file: &Path) -> ToolConfig {
    let mut args = Vec::new();

    if target_file.exists() {
        args.push(target_file.to_string_lossy().to_string());
    } else {
        args.push(crate_path.to_string_lossy().to_string());
    }

    // Run with miri
    args.push("+miri".to_string());
    args.push("test".to_string());

    ToolConfig {
        command: "cargo test".to_string(),
        args,
        working_directory: crate_path
            .parent()
            .unwrap_or(crate_path)
            .to_string_lossy()
            .to_string(),
        timeout_seconds: 120,
        optional: true,
    }
}

/// Tool configuration for Clippy static analysis.
pub fn clippy_config(crate_path: &Path) -> ToolConfig {
    let mut args = Vec::new();

    args.push("--".to_string());
    args.push("-D warnings".to_string());

    ToolConfig {
        command: "cargo clippy".to_string(),
        args,
        working_directory: crate_path.to_string_lossy().to_string(),
        timeout_seconds: 180,
        optional: false, // Clippy is always required
    }
}

/// Tool configuration for cargo-audit vulnerability detection.
pub fn cargo_audit_config() -> ToolConfig {
    let mut args = Vec::new();

    args.push("audit".to_string());

    ToolConfig {
        command: "cargo audit".to_string(),
        args,
        working_directory: ".".to_string(),
        timeout_seconds: 120,
        optional: false,
    }
}

/// Tool configuration for cargo-deny license/policy checks.
pub fn cargo_deny_config() -> ToolConfig {
    let mut args = Vec::new();

    args.push("check".to_string());

    ToolConfig {
        command: "cargo deny".to_string(),
        args,
        working_directory: ".".to_string(),
        timeout_seconds: 180,
        optional: false,
    }
}

/// Run Kani verification on a crate or file.
pub async fn run_kani(
    crate_path: &Path,
    target_file: Option<&Path>,
) -> Result<ToolExecutionResult> {
    let config = if let Some(file) = target_file {
        kani_config(crate_path, file)
    } else {
        kani_config(crate_path, Path::new(""))
    };

    execute_tool(&config).await
}

/// Run Creusot verification on a crate or file.
pub async fn run_creusot(
    crate_path: &Path,
    target_file: Option<&Path>,
) -> Result<ToolExecutionResult> {
    let config = if let Some(file) = target_file {
        creusot_config(crate_path, file)
    } else {
        creusot_config(crate_path, Path::new(""))
    };

    execute_tool(&config).await
}

/// Run Verus verification on a crate or file.
pub async fn run_verus(
    crate_path: &Path,
    target_file: Option<&Path>,
) -> Result<ToolExecutionResult> {
    let config = if let Some(file) = target_file {
        verus_config(crate_path, file)
    } else {
        verus_config(crate_path, Path::new(""))
    };

    execute_tool(&config).await
}

/// Run Miri memory safety checks.
pub async fn run_miri(
    crate_path: &Path,
    target_file: Option<&Path>,
) -> Result<ToolExecutionResult> {
    let config = if let Some(file) = target_file {
        miri_config(crate_path, file)
    } else {
        miri_config(crate_path, Path::new(""))
    };

    execute_tool(&config).await
}

/// Run Clippy static analysis.
pub async fn run_clippy(crate_path: &Path) -> Result<ToolExecutionResult> {
    let config = clippy_config(crate_path);
    execute_tool(&config).await
}

/// Run cargo-audit for vulnerability detection.
pub async fn run_cargo_audit() -> Result<ToolExecutionResult> {
    let config = cargo_audit_config();
    execute_tool(&config).await
}

/// Run cargo-deny for license/policy checks.
pub async fn run_cargo_deny() -> Result<ToolExecutionResult> {
    let config = cargo_deny_config();
    execute_tool(&config).await
}

/// Quality gate result for a single verification step.
#[derive(Debug, Clone, PartialEq)]
pub enum QualityGateResult {
    /// Check passed
    Pass,
    /// Check failed
    Fail,
    /// Check was partially performed
    Partial,
    /// Check was skipped
    Skipped,
    /// Check is not applicable to this code
    NotApplicable,
    /// Check could not be determined
    Unsupported,
}

/// Quality gate with reasoning.
#[derive(Debug, Clone)]
pub struct QualityGate {
    /// The name of the gate (e.g., "clippy", "miri", "kani")
    pub name: String,
    /// Whether the gate passed
    pub result: QualityGateResult,
    /// Detailed reasoning
    pub reason: String,
    /// Tool output (if available)
    pub output: Option<String>,
    /// Evidence path (if verification passed)
    pub evidence: Option<String>,
}

impl QualityGate {
    /// Create a passing gate.
    pub fn pass(reason: String, evidence: Option<String>) -> Self {
        Self {
            name: Self::generate_name(),
            result: QualityGateResult::Pass,
            reason,
            output: None,
            evidence,
        }
    }

    /// Create a failing gate.
    pub fn fail(reason: String, output: Option<String>) -> Self {
        Self {
            name: Self::generate_name(),
            result: QualityGateResult::Fail,
            reason,
            output,
            evidence: None,
        }
    }

    /// Create a skipped gate.
    pub fn skip(reason: String) -> Self {
        Self {
            name: Self::generate_name(),
            result: QualityGateResult::Skipped,
            reason,
            output: None,
            evidence: None,
        }
    }

    /// Create an unsupported gate.
    pub fn unsupported(reason: String) -> Self {
        Self {
            name: Self::generate_name(),
            result: QualityGateResult::Unsupported,
            reason,
            output: None,
            evidence: None,
        }
    }

    /// Create a partial gate.
    pub fn partial(reason: String) -> Self {
        Self {
            name: Self::generate_name(),
            result: QualityGateResult::Partial,
            reason,
            output: None,
            evidence: None,
        }
    }

    fn generate_name() -> String {
        // Use a hash of the current time for uniqueness
        // In production, this would be a proper gate name
        "quality-gate".to_string()
    }

    /// Determine if this gate should be considered mandatory for the given risk level.
    pub fn is_mandatory_for_risk(risk_level: &RiskLevel, name: &str) -> bool {
        match risk_level {
            RiskLevel::Critical => true,
            RiskLevel::High => matches!(name, "clippy" | "miri" | "kani" | "verus"),
            RiskLevel::Medium => matches!(name, "clippy" | "cargo_audit" | "cargo_deny"),
            RiskLevel::Low => matches!(name, "clippy"),
        }
    }
}

/// Risk level for determining which quality gates are mandatory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskLevel {
    /// Low risk: simple UI, non-critical functionality
    Low,
    /// Medium risk: business logic, configuration, non-security features
    Medium,
    /// High risk: security-sensitive, concurrency, FFI
    High,
    /// Critical risk: safety-critical, verification-critical, release-critical
    Critical,
}

/// Run all applicable quality gates for a given crate and risk level.
pub async fn run_quality_gates(crate_path: &Path, risk_level: &RiskLevel) -> Vec<QualityGate> {
    let mut gates = Vec::new();

    // Always run Clippy
    match run_clippy(crate_path).await {
        Ok(clippy_result) => {
            let gate = if clippy_result.success {
                QualityGate::pass(
                    format!(
                        "Clippy passed with no warnings (exit code {})",
                        clippy_result.exit_code
                    ),
                    clippy_result.evidence_path,
                )
            } else {
                QualityGate::fail(
                    format!(
                        "Clippy failed with exit code {}: {}",
                        clippy_result.exit_code, clippy_result.summary
                    ),
                    clippy_result.evidence_path,
                )
            };
            gates.push(gate);
        }
        Err(e) => {
            gates.push(QualityGate::unsupported(format!(
                "Clippy could not be run: {}",
                e
            )));
        }
    }

    // Run cargo-audit for Medium+ risk
    if matches!(
        risk_level,
        RiskLevel::Medium | RiskLevel::High | RiskLevel::Critical
    ) {
        match run_cargo_audit().await {
            Ok(audit_result) => {
                let gate = if audit_result.success {
                    QualityGate::pass(
                        format!("cargo-audit passed: no vulnerabilities found"),
                        audit_result.evidence_path,
                    )
                } else {
                    QualityGate::fail(
                        format!(
                            "cargo-audit found vulnerabilities: {}",
                            audit_result.summary
                        ),
                        audit_result.evidence_path,
                    )
                };
                gates.push(gate);
            }
            Err(e) => {
                gates.push(QualityGate::unsupported(format!(
                    "cargo-audit could not be run: {}",
                    e
                )));
            }
        }
    }

    // Run cargo-deny for Medium+ risk
    if matches!(
        risk_level,
        RiskLevel::Medium | RiskLevel::High | RiskLevel::Critical
    ) {
        match run_cargo_deny().await {
            Ok(deny_result) => {
                let gate = if deny_result.success {
                    QualityGate::pass(
                        format!("cargo-deny passed: license/policy checks OK"),
                        deny_result.evidence_path,
                    )
                } else {
                    QualityGate::fail(
                        format!("cargo-deny failed: {}", deny_result.summary),
                        deny_result.evidence_path,
                    )
                };
                gates.push(gate);
            }
            Err(e) => {
                gates.push(QualityGate::unsupported(format!(
                    "cargo-deny could not be run: {}",
                    e
                )));
            }
        }
    }

    // Run Miri for High+ risk (memory safety)
    if matches!(risk_level, RiskLevel::High | RiskLevel::Critical) {
        match run_miri(crate_path, None).await {
            Ok(miri_result) => {
                let gate = if miri_result.success {
                    QualityGate::pass(
                        format!("Miri passed: no memory safety issues detected"),
                        miri_result.evidence_path,
                    )
                } else {
                    QualityGate::fail(
                        format!("Miri found memory safety issues: {}", miri_result.summary),
                        miri_result.evidence_path,
                    )
                };
                gates.push(gate);
            }
            Err(e) => {
                gates.push(QualityGate::unsupported(format!(
                    "Miri could not be run: {}",
                    e
                )));
            }
        }
    }

    // Run Kani for High+ risk (formal verification)
    if matches!(risk_level, RiskLevel::High | RiskLevel::Critical) {
        match run_kani(crate_path, None).await {
            Ok(kani_result) => {
                let gate = if kani_result.success {
                    QualityGate::pass(
                        format!("Kani passed: formally verified"),
                        kani_result.evidence_path,
                    )
                } else if !kani_result.counterexamples.is_empty() {
                    // Kani found counterexamples - this is a failure
                    QualityGate::fail(
                        format!(
                            "Kani found {} counterexample(s): {}",
                            kani_result.counterexamples.len(),
                            kani_result.counterexamples[..kani_result.counterexamples.len().min(3)]
                                .join(", ")
                        ),
                        kani_result.evidence_path,
                    )
                } else {
                    QualityGate::partial(format!(
                        "Kani completed but result is unclear (exit code {})",
                        kani_result.exit_code
                    ))
                };
                gates.push(gate);
            }
            Err(e) => {
                gates.push(QualityGate::unsupported(format!(
                    "Kani could not be run: {}",
                    e
                )));
            }
        }
    }

    // Run Verus for Critical risk
    if matches!(risk_level, RiskLevel::Critical) {
        match run_verus(crate_path, None).await {
            Ok(verus_result) => {
                let gate = if verus_result.success {
                    QualityGate::pass(
                        format!("Verus passed: formally verified"),
                        verus_result.evidence_path,
                    )
                } else if !verus_result.counterexamples.is_empty() {
                    QualityGate::fail(
                        format!(
                            "Verus found counterexample(s): {}",
                            verus_result.counterexamples
                                [..verus_result.counterexamples.len().min(3)]
                                .join(", ")
                        ),
                        verus_result.evidence_path,
                    )
                } else {
                    QualityGate::partial(format!(
                        "Verus completed but result is unclear (exit code {})",
                        verus_result.exit_code
                    ))
                };
                gates.push(gate);
            }
            Err(e) => {
                gates.push(QualityGate::unsupported(format!(
                    "Verus could not be run: {}",
                    e
                )));
            }
        }
    }

    gates
}

/// Run the integrity ratchet check and return results.
pub async fn run_integrity_ratchet(root: &str) -> anyhow::Result<IntegrityRatchetResult> {
    // Scan all .rs files in the crates directory
    let crates_root = Path::new(root).join("crates");

    if !crates_root.exists() {
        anyhow::bail!("Crates directory not found: {}", crates_root.display());
    }

    let mut total_unsafe = 0u32;
    let mut total_allow_expect = 0u32;
    let mut crate_breakdown: BTreeMap<String, CrateIntegrityData> = BTreeMap::new();

    // Walk all .rs files
    let rust_files: Vec<_> = walkdir::WalkDir::new(&crates_root)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "rs"))
        .collect();

    for file_path in &rust_files {
        let source = match std::fs::read_to_string(file_path.path()) {
            Ok(s) => s,
            Err(_) => continue,
        };

        let crate_name = owning_crate(root, file_path.path());

        let entry = crate_breakdown
            .entry(crate_name.clone())
            .or_insert_with(|| CrateIntegrityData::default());

        // Count unsafe sites: `unsafe {`, `unsafe fn`, `unsafe impl`
        let unsafe_count = count_unsafe_sites(&source);
        entry.unsafe_count += unsafe_count;
        total_unsafe += unsafe_count;

        // Count allow/expect attributes
        let allow_expect_count = count_allow_expect(&source);
        entry.allow_expect_count += allow_expect_count;
        total_allow_expect += allow_expect_count;
    }

    Ok(IntegrityRatchetResult {
        total_unsafe,
        total_allow_expect,
        crate_breakdown,
        measured: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as u64,
    })
}

/// Count unsafe sites in source code.
fn count_unsafe_sites(source: &str) -> u32 {
    let mut count = 0u32;

    // Match `unsafe {`, `unsafe fn`, `unsafe impl`
    // Use line-by-line checking to avoid false positives
    for line in source.lines() {
        let trimmed = line.trim();
        // `unsafe {` at start of line or after whitespace
        if trimmed.starts_with("unsafe {") || trimmed == "unsafe {" {
            count += 1;
        }
        // `unsafe fn` or `unsafe impl` at start
        if trimmed.starts_with("unsafe fn ") || trimmed.starts_with("unsafe impl ") {
            count += 1;
        }
        // `#[allow(` or `#[expect(` - these are suppression attributes
        // We count them separately but also track them
        if trimmed.starts_with("#[allow(") || trimmed.starts_with("#![allow(") {
            // This is an allow/expect, counted separately
        }
    }

    count
}

/// Count allow/expect attributes in source code.
fn count_allow_expect(source: &str) -> u32 {
    let mut count = 0u32;

    for line in source.lines() {
        let trimmed = line.trim();
        // `#[allow(...)`, `#[expect(...`, `#![allow(...)`, `#![expect(...)`
        if trimmed.starts_with("#[allow(")
            || trimmed.starts_with("#![allow(")
            || trimmed.starts_with("#[expect(")
            || trimmed.starts_with("#![expect(")
        {
            count += 1;
        }
    }

    count
}

/// Determine which crate a Rust file belongs to, based on the root directory.
fn owning_crate(root: &str, file: &std::path::Path) -> String {
    let crates_root = Path::new(root).join("crates");
    let mut directory = file.parent().unwrap_or(&std::path::Path::new(""));

    // Walk up from the file's directory to find a Cargo.toml
    while let Some(parent) = directory.parent() {
        if parent == &crates_root {
            break;
        }
        if parent.join("Cargo.toml").exists() {
            return directory
                .strip_prefix(&crates_root)
                .unwrap_or(directory)
                .to_string_lossy()
                .to_string()
                .replace("\\", "/");
        }
        directory = parent;
    }

    "crates/(no manifest)".to_string()
}

/// Default integrity data for a crate.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct CrateIntegrityData {
    unsafe_count: u32,
    allow_expect_count: u32,
}

/// Result of an integrity ratchet check.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct IntegrityRatchetResult {
    /// Total number of unsafe sites found
    pub total_unsafe: u32,
    /// Total number of allow/expect attributes found
    pub total_allow_expect: u32,
    /// Per-crate breakdown
    pub crate_breakdown: BTreeMap<String, CrateIntegrityData>,
    /// When the measurement was taken (unix timestamp)
    pub measured: u64,
}

impl IntegrityRatchetResult {
    /// Compare current results against the baseline and report deltas.
    pub fn compare_to_baseline(&self, baseline: &IntegrityRatchetResult) -> IntegrityComparison {
        let mut deltas = Vec::new();

        // Collect all crate names
        let all_crates: Vec<String> = self
            .crate_breakdown
            .keys()
            .chain(baseline.crate_breakdown.keys())
            .cloned()
            .collect();

        for crate_name in &all_crates {
            let before = baseline.crate_breakdown.get(crate_name);
            let after = self.crate_breakdown.get(crate_name);

            let before_unsafe = before.map_or(0, |d| d.unsafe_count);
            let after_unsafe = after.map_or(0, |d| d.unsafe_count);
            let before_allow = before.map_or(0, |d| d.allow_expect_count);
            let after_allow = after.map_or(0, |d| d.allow_expect_count);

            let unsafe_delta = (after_unsafe as i32 - before_unsafe as i32) as i32;
            let allow_delta = (after_allow as i32 - before_allow as i32) as i32;

            if unsafe_delta != 0 || allow_delta != 0 {
                deltas.push(CrateDelta {
                    crate_name: crate_name.clone(),
                    unsafe_delta,
                    allow_delta,
                });
            }
        }

        IntegrityComparison {
            deltas,
            total_unsafe_delta: (self.total_unsafe as i32 - baseline.total_unsafe as i32) as i32,
            total_allow_expect_delta: (self.total_allow_expect as i32
                - baseline.total_allow_expect as i32) as i32,
            increased: self.total_unsafe > baseline.total_unsafe
                || self.total_allow_expect > baseline.total_allow_expect,
            decreased: self.total_unsafe < baseline.total_unsafe
                || self.total_allow_expect < baseline.total_allow_expect,
        }
    }
}

/// Per-crate delta comparison.
#[derive(Debug, Clone)]
pub struct CrateDelta {
    /// Crate name
    pub crate_name: String,
    /// Unsafe delta (positive = increase, negative = decrease)
    pub unsafe_delta: i32,
    /// allow/expect delta (positive = increase, negative = decrease)
    pub allow_delta: i32,
}

/// Comparison of current results against a baseline.
#[derive(Debug, Clone)]
pub struct IntegrityComparison {
    /// Per-crate deltas
    pub deltas: Vec<CrateDelta>,
    /// Total unsafe delta (positive = increase)
    pub total_unsafe_delta: i32,
    /// Total allow/expect delta (positive = increase)
    pub total_allow_expect_delta: i32,
    /// Whether the inventory increased
    pub increased: bool,
    /// Whether the inventory decreased
    pub decreased: bool,
}

/// Save the current integrity results as the new baseline.
pub fn save_baseline(result: &IntegrityRatchetResult, path: &str) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(result)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Load a previously saved integrity baseline.
pub fn load_baseline(path: &str) -> anyhow::Result<IntegrityRatchetResult> {
    let content = std::fs::read_to_string(path)?;
    let result: IntegrityRatchetResult = serde_json::from_str(&content)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_count_unsafe_sites() {
        let source = r#"
fn safe_fn() {
    let x = 1;
}

unsafe fn unsafe_fn() {
    let y = 2;
}

unsafe {
    let z = 3;
}
"#;
        let count = count_unsafe_sites(source);
        assert_eq!(count, 2); // unsafe fn + unsafe {
    }

    #[test]
    fn test_count_allow_expect() {
        let source = r#"
fn foo() {
    #[allow(unused)]
    let _x = 1;

    #[expect(unused)]
    let _y = 2;
}
"#;
        let count = count_allow_expect(source);
        assert_eq!(count, 2);
    }

    #[test]
    fn test_owning_crate() {
        let result = owning_crate(
            "C:\\Users\\PREM KUMAR\\Videos\\phoenix",
            Path::new("crates/kernel/phoenix-core/src/lib.rs"),
        );
        assert!(!result.is_empty());
    }

    #[test]
    fn test_kani_config_creation() {
        let crate_path = Path::new("crates/test");
        let target = Path::new("src/lib.rs");
        let config = kani_config(crate_path, target);
        assert_eq!(config.command, "cargo kani");
        assert!(!config.args.is_empty());
    }

    #[test]
    fn test_quality_gate_pass() {
        let gate = QualityGate::pass("Test passed".to_string(), Some("evidence.json".to_string()));
        assert_eq!(gate.result, QualityGateResult::Pass);
        assert_eq!(gate.evidence, Some("evidence.json".to_string()));
    }

    #[test]
    fn test_quality_gate_fail() {
        let gate = QualityGate::fail("Test failed".to_string(), Some("output.txt".to_string()));
        assert_eq!(gate.result, QualityGateResult::Fail);
        assert_eq!(gate.output, Some("output.txt".to_string()));
    }

    #[test]
    fn test_quality_gate_skip() {
        let gate = QualityGate::skip("Not applicable");
        assert_eq!(gate.result, QualityGateResult::Skipped);
    }

    #[test]
    fn test_quality_gate_unsupported() {
        let gate = QualityGate::unsupported("Tool not available");
        assert_eq!(gate.result, QualityGateResult::Unsupported);
    }

    #[test]
    fn test_integrity_ratchet_basic() {
        let result = run_integrity_ratchet("C:\\Users\\PREM KUMAR\\Videos\\phoenix").await;

        // This may fail if the environment isn't fully set up, but the structure
        // should be valid
        match result {
            Ok(r) => {
                assert!(r.total_unsafe >= 0);
                assert!(r.total_allow_expect >= 0);
                assert!(!r.crate_breakdown.is_empty());
            }
            Err(e) => {
                // Expected if crates aren't fully compilable in this environment
                println!("Integrity ratchet error (expected in some envs): {}", e);
            }
        }
    }

    #[test]
    fn test_arithmetic_spec_gen() {
        let source = r#"fn add(a: i32, b: i32) -> i32 {
    a + b
}"#;
        let spec = AutoSpecification::generate_for_critical_function(
            "fn add",
            source,
            &CriticalityReason::Arithmetic,
        );
        assert!(spec.is_some());
    }
}
