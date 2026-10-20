//! The panic ratchet.
//!
//! `unwrap`, `expect` and `panic!` in a library are not style problems. They are places
//! where the process dies for a reason the caller never learns, and in an agent serving
//! a request, the death takes the run with it.
//!
//! The gate is a **ratchet**. The baseline records how many panics each file already
//! has. A file that gains one fails. A file that loses one is reported so the baseline
//! can be lowered. The count is per file rather than per line, so moving code around
//! does not produce a false failure.

use std::collections::BTreeMap;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// The recorded baseline.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PanicBaseline {
    /// The number of panics in each file.
    pub files: BTreeMap<String, u64>,
}

/// One panic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanicSite {
    pub file: String,
    pub line: u64,
    pub text: String,
}

/// A file whose panic count changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanicFinding {
    pub file: String,
    pub baseline: u64,
    pub current: u64,
}

impl PanicFinding {
    /// Whether the file gained a panic.
    pub fn is_worse(&self) -> bool {
        self.current > self.baseline
    }
}

fn patterns() -> Vec<Regex> {
    [
        r"\.unwrap\(\)",
        r"\.expect\(",
        r"panic!\s*\(",
        r"unreachable!\s*\(",
        r"todo!\s*\(",
        r"unimplemented!\s*\(",
    ]
    .iter()
    .map(|pattern| Regex::new(pattern).expect("the panic pattern is valid"))
    .collect()
}

/// Whether a file is exempt from the scan.
pub fn is_exempt(relative_path: &str) -> bool {
    relative_path.contains("/tests/")
        || relative_path.starts_with("tests/")
        || relative_path.ends_with("_test.rs")
        || relative_path.contains("/benches/")
        || relative_path.contains("arch-tests")
}

/// The panics in one file.
pub fn scan_file(absolute_path: &Path, relative_path: &str) -> Vec<PanicSite> {
    let Ok(contents) = std::fs::read_to_string(absolute_path) else {
        return Vec::new();
    };
    let patterns = patterns();
    let mut found = Vec::new();
    let mut in_block_comment = false;
    for (index, raw) in contents.lines().enumerate() {
        let line = raw.trim();
        if in_block_comment {
            if line.contains("*/") {
                in_block_comment = false;
            }
            continue;
        }
        if line.starts_with("/*") {
            if !line.contains("*/") {
                in_block_comment = true;
            }
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if patterns.iter().any(|pattern| pattern.is_match(line)) {
            found.push(PanicSite {
                file: relative_path.to_string(),
                line: (index + 1) as u64,
                text: line.chars().take(160).collect(),
            });
        }
    }
    found
}

/// The panic counts across the workspace crates.
pub fn measure_crates(crates_dir: &Path) -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for entry in walkdir::WalkDir::new(crates_dir)
        .into_iter()
        .filter_map(Result::ok)
    {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("rs") {
            continue;
        }
        if path
            .components()
            .any(|component| component.as_os_str() == "target")
        {
            continue;
        }
        let relative = path
            .strip_prefix(crates_dir)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_exempt(&relative) {
            continue;
        }
        let sites = scan_file(path, &relative);
        if !sites.is_empty() {
            counts.insert(relative, sites.len() as u64);
        }
    }
    counts
}

/// The files whose panic count changed.
pub fn findings(
    baseline: &PanicBaseline,
    measured: &BTreeMap<String, u64>,
) -> Vec<PanicFinding> {
    let mut found: Vec<PanicFinding> = Vec::new();
    for (file, current) in measured {
        let recorded = baseline.files.get(file).copied().unwrap_or(0);
        if current != &recorded {
            found.push(PanicFinding {
                file: file.clone(),
                baseline: recorded,
                current: *current,
            });
        }
    }
    for (file, recorded) in &baseline.files {
        if !measured.contains_key(file) {
            found.push(PanicFinding {
                file: file.clone(),
                baseline: *recorded,
                current: 0,
            });
        }
    }
    found.sort_by(|left, right| left.file.cmp(&right.file));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_a_panic_is_counted() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(
            &path,
            "fn one() { let x = None; x.unwrap(); }\nfn two() { panic!(\"no\"); }\n",
        )
        .unwrap();
        let sites = scan_file(&path, "crates/x/src/sample.rs");
        assert_eq!(sites.len(), 2);
        assert_eq!(sites[0].line, 1);
    }

    #[test]
    fn a_panic_in_a_comment_is_not_counted() {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("sample.rs");
        std::fs::write(&path, "// x.unwrap() is fine here\nfn one() {}\n").unwrap();
        assert!(scan_file(&path, "crates/x/src/sample.rs").is_empty());
    }

    #[test]
    fn a_test_file_is_exempt() {
        assert!(is_exempt("crates/x/tests/gates.rs"));
        assert!(is_exempt("crates/x/src/foo_test.rs"));
        assert!(!is_exempt("crates/x/src/lib.rs"));
    }

    #[test]
    fn a_gained_panic_is_worse_and_a_fixed_one_is_better() {
        let baseline = PanicBaseline {
            files: BTreeMap::from([
                ("a.rs".to_string(), 1u64),
                ("b.rs".to_string(), 2u64),
            ]),
        };
        let measured = BTreeMap::from([
            ("a.rs".to_string(), 3u64),
            ("b.rs".to_string(), 1u64),
        ]);
        let found = findings(&baseline, &measured);
        assert_eq!(found.len(), 2);
        let a = found.iter().find(|entry| entry.file == "a.rs").unwrap();
        assert!(a.is_worse());
        let b = found.iter().find(|entry| entry.file == "b.rs").unwrap();
        assert!(!b.is_worse());
    }
}
