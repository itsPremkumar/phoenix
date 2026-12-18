//! Read-only guard policy for the reference frontend.
//!
//! The guard compares `git status --porcelain` entries under the configured
//! read-only paths against a baseline snapshot captured at kickoff. Baseline
//! entries are pre-existing operator changes and never fail; only entries that
//! are absent from the baseline are violations.

use std::collections::HashSet;
use std::path::Path;

/// Outcome of a read-only check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadonlyCheck {
    /// Nothing under the guarded paths changed since the baseline.
    Clean,
    /// Paths changed since the baseline, one entry per porcelain line.
    Violations(Vec<String>),
}

/// A parsed `git status --porcelain` entry.
#[derive(Debug)]
struct StatusEntry {
    /// Normalized comparison key: two status characters plus the path.
    key: String,
    /// Path reported to the user (the destination for renames).
    path: String,
}

/// Compares `porcelain` against `baseline` for entries under `paths`.
///
/// Entries are normalized to their two status characters plus path; for
/// renames the destination path is used. Entries outside `paths` are ignored.
/// A path exactly equal to, or nested under, a guarded path counts as guarded.
#[must_use]
pub fn evaluate_status(paths: &[String], porcelain: &str, baseline: &str) -> ReadonlyCheck {
    let baseline_keys: HashSet<String> = baseline
        .lines()
        .filter_map(parse_entry)
        .map(|entry| entry.key)
        .collect();
    let mut violations = Vec::new();
    for entry in porcelain.lines().filter_map(parse_entry) {
        if !is_guarded(&entry.path, paths) {
            continue;
        }
        if !baseline_keys.contains(&entry.key) {
            violations.push(entry.path);
        }
    }
    if violations.is_empty() {
        ReadonlyCheck::Clean
    } else {
        ReadonlyCheck::Violations(violations)
    }
}

/// Whether `path` is a guarded path or lives under one.
fn is_guarded(path: &str, paths: &[String]) -> bool {
    paths
        .iter()
        .any(|guarded| Path::new(path).starts_with(guarded))
}

/// Parses one porcelain line into a comparison key and a display path.
///
/// Lines shorter than `XY path` are ignored. Quoted paths (git quotes names
/// with unusual characters) are unquoted before comparison so the guard sees
/// the real path.
fn parse_entry(line: &str) -> Option<StatusEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.len() < 4 {
        return None;
    }
    let (status, rest) = line.split_at(2);
    let raw_path = rest.strip_prefix(' ').unwrap_or(rest);
    if raw_path.is_empty() {
        return None;
    }
    let path = if status.contains(['R', 'C']) {
        raw_path
            .rsplit_once(" -> ")
            .map_or(raw_path, |(_, destination)| destination)
    } else {
        raw_path
    };
    let path = unquote(path);
    Some(StatusEntry {
        key: format!("{status} {path}"),
        path,
    })
}

/// Removes the double quotes git adds around unusual file names.
fn unquote(path: &str) -> String {
    let unquoted = path
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    unquoted.unwrap_or(path).to_owned()
}
