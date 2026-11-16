use std::path::PathBuf;

use rig_core::rig_tool;
use rig_core::tool::{ToolErrorKind, ToolExecutionError};
use serde::Serialize;

const MAX_FILE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub path: String,
    pub score: u32,
    pub kind: String,
}

fn tool_error(message: impl Into<String>) -> ToolExecutionError {
    ToolExecutionError::new(ToolErrorKind::Other, message)
}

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

pub use self::ListDir as ListDirTool;
pub use self::ReadFile as ReadFileTool;
pub use self::SearchFiles as SearchFilesTool;
