//! Fails when banned literals appear in the configured view sources.
//!
//! Scan paths, banned regex patterns and allowlisted path prefixes all come
//! from `[verification.hardcode]` in the UI configuration. Exit codes:
//! 0 clean, 1 findings, 2 configuration or environment error.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::Parser;
use regex::Regex;
use ui_core::config::{ConfigError, UiConfig};
use ui_verify::DEFAULT_CONFIG_PATH;
use ui_verify::hardcode::{AuditFinding, audit_source};

/// Scan configured source paths for banned literals.
#[derive(Debug, Parser)]
#[command(
    name = "hardcode-audit",
    about = "Fail when banned literals appear in configured view sources"
)]
struct Args {
    /// Path to the UI configuration file.
    #[arg(long, default_value = DEFAULT_CONFIG_PATH)]
    config: PathBuf,
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("hardcode-audit: {error}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let args = Args::parse();
    let config = UiConfig::load(&args.config)?;
    config.validate()?;
    let hardcode = &config.verification.hardcode;
    if hardcode.paths.is_empty() {
        return Err(ConfigError::Validation {
            field: "verification.hardcode.paths".to_owned(),
            message: "must not be empty".to_owned(),
        }
        .into());
    }
    validate_patterns(&hardcode.patterns)?;
    let root = repository_root()?;
    let mut findings: Vec<AuditFinding> = Vec::new();
    for configured in &hardcode.paths {
        let scan_path = root.join(configured);
        if !scan_path.exists() {
            return Err(ConfigError::Validation {
                field: "verification.hardcode.paths".to_owned(),
                message: format!("`{configured}` does not exist"),
            }
            .into());
        }
        let mut sources = Vec::new();
        collect_sources(&scan_path, &mut sources)?;
        for source_path in sources {
            let source = std::fs::read_to_string(&source_path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("failed to read `{}`: {error}", source_path.display()),
                )
            })?;
            let display_path = source_path
                .strip_prefix(&root)
                .map_or_else(|_| source_path.clone(), Path::to_path_buf);
            findings.extend(audit_source(
                &display_path,
                &source,
                &hardcode.patterns,
                &hardcode.allow,
            ));
        }
    }
    if findings.is_empty() {
        println!("hardcode-audit: clean");
        return Ok(ExitCode::SUCCESS);
    }
    for finding in &findings {
        println!(
            "{}:{}: {}",
            finding.path.display(),
            finding.line,
            finding.pattern
        );
    }
    eprintln!("hardcode-audit: {} finding(s)", findings.len());
    Ok(ExitCode::from(1))
}

/// Rejects configured patterns that are not valid regular expressions.
fn validate_patterns(patterns: &[String]) -> Result<(), ConfigError> {
    for pattern in patterns {
        if let Err(error) = Regex::new(pattern) {
            return Err(ConfigError::Validation {
                field: "verification.hardcode.patterns".to_owned(),
                message: format!("invalid regex `{pattern}`: {error}"),
            });
        }
    }
    Ok(())
}

/// Repository root reported by git for the current directory.
fn repository_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git rev-parse failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
        .into());
    }
    let root = String::from_utf8(output.stdout)?;
    Ok(PathBuf::from(root.trim()))
}

/// Collects Rust sources under `path`, sorted for deterministic output.
fn collect_sources(
    path: &Path,
    sources: &mut Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let metadata = std::fs::metadata(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("failed to inspect `{}`: {error}", path.display()),
        )
    })?;
    if metadata.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("failed to list `{}`: {error}", path.display()),
                )
            })?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()?;
        entries.sort();
        for entry in entries {
            collect_sources(&entry, sources)?;
        }
    } else if metadata.is_file() && path.extension() == Some(OsStr::new("rs")) {
        sources.push(path.to_path_buf());
    }
    Ok(())
}
