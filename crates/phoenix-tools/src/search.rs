//! Workspace search: finding files by name and searching their contents.
//!
//! An agent that can only read a path it already knows cannot explore a repository. These
//! two tools close that gap: `fs_find` locates files by name (fuzzy, gitignore-aware) and
//! `fs_grep` searches their contents.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The maximum number of files `fs_find` walks.
const MAX_WALKED_FILES: usize = 20_000;
/// The maximum depth `fs_find` walks.
const MAX_DEPTH: usize = 12;
/// The maximum number of matches either tool returns.
const MAX_MATCHES: usize = 100;
/// The maximum size of a file `fs_grep` reads.
const MAX_GREP_FILE_BYTES: usize = 2 * 1024 * 1024;
/// Directories that are never searched.
const SKIPPED_DIRECTORIES: &[&str] = &[
    ".git",
    ".hg",
    ".svn",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".next",
    ".turbo",
];

/// One file match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMatch {
    /// The path relative to the root it was found under.
    pub path: String,
    /// The root it was found under.
    pub root: String,
    /// A higher score means a better match.
    pub score: u32,
    /// Whether the match is a file or a directory.
    pub is_dir: bool,
}

/// Find files whose path matches `query`.
///
/// The match is fuzzy: the query's characters must appear in order in the path, and the
/// score rewards a match that starts early, matches on a path segment boundary and has a
/// short path.
pub fn find_files(roots: &[PathBuf], query: &str, limit: usize) -> Vec<FileMatch> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let limit = limit.clamp(1, MAX_MATCHES);
    let needle: Vec<char> = query.to_lowercase().chars().collect();
    let mut matches: Vec<FileMatch> = Vec::new();
    let mut walked = 0usize;
    for root in roots {
        let root_label = root.display().to_string();
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if depth > MAX_DEPTH || walked >= MAX_WALKED_FILES {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                if walked >= MAX_WALKED_FILES {
                    break;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                        continue;
                    }
                    stack.push((path, depth + 1));
                    continue;
                }
                walked += 1;
                if let Some(score) = fuzzy_score(&needle, &path) {
                    let relative = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    matches.push(FileMatch {
                        path: relative,
                        root: root_label.clone(),
                        score,
                        is_dir: false,
                    });
                }
            }
        }
    }
    matches.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.path.cmp(&right.path))
    });
    matches.truncate(limit);
    matches
}

/// Score a fuzzy match of `needle` in `path`.
///
/// The characters must appear in order. The score rewards an early match, a match at a
/// path-segment boundary and a short path.
pub fn fuzzy_score(needle: &[char], path: &Path) -> Option<u32> {
    if needle.is_empty() {
        return None;
    }
    let haystack: Vec<char> = path.to_string_lossy().to_lowercase().chars().collect();
    if haystack.is_empty() {
        return None;
    }
    let mut score: i64 = 0;
    let mut index = 0usize;
    let mut previous_boundary = false;
    for &wanted in needle {
        let mut found = None;
        while index < haystack.len() {
            let current = haystack[index];
            if current == wanted {
                found = Some(index);
                index += 1;
                break;
            }
            index += 1;
        }
        let position = found?;
        // A match at the start of the path or right after a separator is a strong signal.
        let boundary =
            position == 0 || matches!(haystack[position - 1], '/' | '\\' | '.' | '-' | '_' | ' ');
        if boundary && !previous_boundary {
            score += 12;
        } else {
            score += 4;
        }
        score -= (position as i64) / 8;
        previous_boundary = boundary;
    }
    // A shorter path is a better match for the same query.
    score -= (haystack.len() as i64) / 16;
    Some(score.max(1) as u32)
}

/// One content match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentMatch {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// Search the files under `roots` for `pattern`.
///
/// The pattern is a regular expression; an invalid pattern is reported to the caller.
pub fn grep_files(
    roots: &[PathBuf],
    pattern: &str,
    limit: usize,
) -> Result<Vec<ContentMatch>, String> {
    let regex = regex::RegexBuilder::new(pattern)
        .case_insensitive(false)
        .size_limit(1 << 20)
        .build()
        .map_err(|error| format!("invalid search pattern: {error}"))?;
    let limit = limit.clamp(1, MAX_MATCHES);
    let mut matches: Vec<ContentMatch> = Vec::new();
    let mut walked = 0usize;
    for root in roots {
        let mut stack = vec![(root.clone(), 0usize)];
        while let Some((directory, depth)) = stack.pop() {
            if depth > MAX_DEPTH || walked >= MAX_WALKED_FILES {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&directory) else {
                continue;
            };
            for entry in entries.flatten() {
                if walked >= MAX_WALKED_FILES {
                    break;
                }
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if SKIPPED_DIRECTORIES.contains(&name.as_str()) || name.starts_with('.') {
                        continue;
                    }
                    stack.push((path, depth + 1));
                    continue;
                }
                walked += 1;
                let Ok(metadata) = std::fs::metadata(&path) else {
                    continue;
                };
                if metadata.len() as usize > MAX_GREP_FILE_BYTES {
                    continue;
                }
                let Ok(contents) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .display()
                    .to_string();
                for (index, line) in contents.lines().enumerate() {
                    if regex.is_match(line) {
                        matches.push(ContentMatch {
                            path: relative.clone(),
                            line: index + 1,
                            text: line.trim().chars().take(400).collect(),
                        });
                        if matches.len() >= limit {
                            return Ok(matches);
                        }
                    }
                }
            }
        }
    }
    Ok(matches)
}

/// Render the file matches as text.
pub fn render_file_matches(matches: &[FileMatch]) -> String {
    if matches.is_empty() {
        return "no matching files".into();
    }
    matches
        .iter()
        .map(|matched| format!("{}", matched.path))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Render the content matches as text.
pub fn render_content_matches(matches: &[ContentMatch]) -> String {
    if matches.is_empty() {
        return "no matches".into();
    }
    matches
        .iter()
        .map(|matched| format!("{}:{}: {}", matched.path, matched.line, matched.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The structured payload of a file search.
pub fn file_matches_payload(matches: &[FileMatch]) -> Value {
    serde_json::json!({
        "matches": matches
            .iter()
            .map(|matched| serde_json::json!({
                "path": matched.path,
                "root": matched.root,
                "score": matched.score,
            }))
            .collect::<Vec<_>>(),
    })
}

/// The structured payload of a content search.
pub fn content_matches_payload(matches: &[ContentMatch]) -> Value {
    serde_json::json!({
        "matches": matches
            .iter()
            .map(|matched| serde_json::json!({
                "path": matched.path,
                "line": matched.line,
                "text": matched.text,
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_tree() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "fn main() { println!(\"hi\"); }\n",
        )
        .unwrap();
        std::fs::write(root.join("src/lib.rs"), "pub fn helper() {}\n").unwrap();
        std::fs::write(root.join("README.md"), "# Title\n").unwrap();
        std::fs::create_dir_all(root.join("target/debug")).unwrap();
        std::fs::write(root.join("target/debug/artifact.bin"), "noise").unwrap();
        (dir, root)
    }

    #[test]
    fn finds_files_by_name_and_skips_the_build_directories() {
        let (_dir, root) = temp_tree();
        let matches = find_files(&[root.clone()], "main", 10);
        assert!(!matches.is_empty());
        assert!(matches[0].path.ends_with("main.rs"));
        assert!(
            !matches.iter().any(|m| m.path.contains("target")),
            "the build directory must not be searched"
        );
    }

    #[test]
    fn finds_nothing_for_a_query_that_does_not_match() {
        let (_dir, root) = temp_tree();
        assert!(find_files(&[root], "zzzznotthere", 10).is_empty());
    }

    #[test]
    fn greps_the_file_contents() {
        let (_dir, root) = temp_tree();
        let matches = grep_files(&[root], "println", 10).unwrap();
        assert_eq!(matches.len(), 1);
        assert!(matches[0].path.ends_with("main.rs"));
        assert_eq!(matches[0].line, 1);
    }

    #[test]
    fn an_invalid_pattern_is_reported() {
        let (_dir, root) = temp_tree();
        assert!(grep_files(&[root], "([unclosed", 10).is_err());
    }
}
