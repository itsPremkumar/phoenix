//! Phoenix's built-in rig tools.
//!
//! Each tool is a plain function wrapped by rig's `#[rig_tool]` attribute
//! macro (rig-core 0.46; the older `#[derive(Tool)]` shape is gone). The macro
//! generates a unit struct per function — `read_file` becomes `ReadFile` —
//! implementing `rig_core::tool::Tool`: `NAME`, `description()`,
//! `parameters()` (a JSON Schema built through schemars) and `call()`.
//!
//! Constructing these structs and reading their schema needs no provider, no
//! API key and no network, which is what the crate's tests assert.

use std::path::PathBuf;

use rig_core::rig_tool;
use rig_core::tool::{ToolErrorKind, ToolExecutionError};
use serde::Serialize;

/// The most bytes of file content one read returns before truncation.
const MAX_FILE_BYTES: usize = 64 * 1024;

/// One fuzzy file-search hit, as the tool reports it to the model.
#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    /// The matched path, relative to the search root.
    pub path: String,
    /// The searcher's relevance score; larger ranks better.
    pub score: u32,
    /// Whether the hit is a file or a directory.
    pub kind: String,
}

fn tool_error(message: impl Into<String>) -> ToolExecutionError {
    ToolExecutionError::new(ToolErrorKind::Other, message)
}

/// Read a UTF-8 text file and return its content, truncated at 64 KiB.
#[rig_tool(
    description = "Read a UTF-8 text file from disk and return its contents. Content beyond 64 KiB is truncated.",
    params(path = "Path of the file to read")
)]
pub fn read_file(path: String) -> Result<String, ToolExecutionError> {
    let bytes =
        std::fs::read(&path).map_err(|error| tool_error(format!("cannot read {path}: {error}")))?;
    let truncated = bytes.len() > MAX_FILE_BYTES;
    let mut content =
        String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_FILE_BYTES)]).into_owned();
    if truncated {
        content.push_str("\n... [truncated at 64 KiB]");
    }
    Ok(content)
}

/// List the entries of one directory, marking directories with a slash.
#[rig_tool(
    description = "List the entries of one directory. Directories are marked with a trailing slash.",
    params(path = "Path of the directory to list")
)]
pub fn list_dir(path: String) -> Result<Vec<String>, ToolExecutionError> {
    let entries = std::fs::read_dir(&path)
        .map_err(|error| tool_error(format!("cannot list {path}: {error}")))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| tool_error(format!("cannot list {path}: {error}")))?;
        let file_type = entry
            .file_type()
            .map_err(|error| tool_error(format!("cannot list {path}: {error}")))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if file_type.is_dir() {
            names.push(format!("{name}/"));
        } else {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Fuzzy-search file and directory names under a root, through Phoenix's
/// searcher (`phoenix-file-search`), honoring gitignore rules.
#[rig_tool(
    description = "Fuzzy-search file and directory names under a root directory, honoring gitignore rules. Returns ranked hits with relative paths.",
    params(
        pattern = "Fuzzy pattern to match path names against",
        root = "Directory to search under"
    )
)]
pub fn search_files(pattern: String, root: String) -> Result<Vec<SearchHit>, ToolExecutionError> {
    let results = phoenix_file_search::run(
        &pattern,
        vec![PathBuf::from(&root)],
        phoenix_file_search::FileSearchOptions::default(),
        None,
    )
    .map_err(|error| tool_error(format!("cannot search {root}: {error}")))?;
    Ok(results
        .matches
        .into_iter()
        .map(|hit| SearchHit {
            path: hit.path.to_string_lossy().into_owned(),
            score: hit.score,
            kind: match hit.match_type {
                phoenix_file_search::MatchType::File => "file".to_string(),
                phoenix_file_search::MatchType::Directory => "directory".to_string(),
            },
        })
        .collect())
}

/// Stable Phoenix-facing names for the generated tool structs.
pub use self::ListDir as ListDirTool;
pub use self::ReadFile as ReadFileTool;
pub use self::SearchFiles as SearchFilesTool;
