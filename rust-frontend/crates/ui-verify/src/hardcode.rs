//! Hardcoded-value audit for view sources.
//!
//! Colors, endpoints and other literals that belong in configuration are
//! banned by regex patterns loaded from `[verification.hardcode]`. Allowlisted
//! path prefixes exempt generated or fixture sources.

use std::path::{Path, PathBuf};

use regex::Regex;

/// A configured pattern found in a scanned source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditFinding {
    /// Source file containing the match.
    pub path: PathBuf,
    /// One-based line number of the match.
    pub line: usize,
    /// Pattern that matched.
    pub pattern: String,
}

/// Scans `source` for `patterns`, skipping paths under an `allow` prefix.
///
/// `allow` entries are path prefixes: a path is exempt when it equals an entry
/// or is nested under it. `patterns` are regular expressions; a pattern that
/// does not compile is ignored here, so callers that load patterns from
/// configuration should validate them before calling this function.
#[must_use]
pub fn audit_source(
    path: &Path,
    source: &str,
    patterns: &[String],
    allow: &[String],
) -> Vec<AuditFinding> {
    if allow.iter().any(|prefix| path.starts_with(prefix)) {
        return Vec::new();
    }
    let mut compiled: Vec<(&str, Regex)> = Vec::new();
    for pattern in patterns {
        let Ok(regex) = Regex::new(pattern) else {
            continue;
        };
        compiled.push((pattern.as_str(), regex));
    }
    let mut findings = Vec::new();
    for (index, line) in source.lines().enumerate() {
        for (pattern, regex) in &compiled {
            if regex.is_match(line) {
                findings.push(AuditFinding {
                    path: path.to_path_buf(),
                    line: index + 1,
                    pattern: (*pattern).to_owned(),
                });
            }
        }
    }
    findings
}
