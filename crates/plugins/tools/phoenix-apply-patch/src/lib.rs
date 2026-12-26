#![forbid(unsafe_code)]
pub mod hashline;
pub mod parser;

mod seek;
mod text;

use std::fmt;

use parser::{Hunk, ParseError, ParsedPatch, UpdateFileChunk};
use seek::seek_sequence;
use text::{Replacement, SourceFile};

pub use parser::parse_patch;
pub use parser::BEGIN_PATCH_MARKER;
pub use parser::END_PATCH_MARKER;

pub trait PatchFs {
    /// # Errors
    ///
    /// Returns the file system's error message when the path cannot be read.
    fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// # Errors
    ///
    /// Returns the file system's error message when the write fails.
    fn write(&self, path: &str, contents: &str) -> Result<(), String>;
    /// # Errors
    ///
    /// Returns the file system's error message when the removal fails.
    fn remove(&self, path: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum AppliedChange {
    Add {
        path: String,
        content: String,
        overwritten: Option<String>,
    },
    Delete {
        path: String,
        content: String,
    },
    Update {
        path: String,
        move_to: Option<String>,
        old_content: String,
        new_content: String,
        overwritten_move: Option<String>,
    },
}

impl AppliedChange {
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            AppliedChange::Add { path, .. }
            | AppliedChange::Delete { path, .. }
            | AppliedChange::Update { path, .. } => path,
        }
    }

    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            AppliedChange::Add { .. } => "add",
            AppliedChange::Delete { .. } => "delete",
            AppliedChange::Update { .. } => "update",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AppliedPatch {
    pub changes: Vec<AppliedChange>,
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub exact: bool,
}

impl AppliedPatch {
    fn new() -> Self {
        Self {
            exact: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    #[must_use]
    pub fn summary(&self) -> String {
        let mut out = String::from("Success. Updated the following files:\n");
        out.push_str(&self.summary_lines());
        out
    }

    #[must_use]
    pub fn summary_lines(&self) -> String {
        let mut out = String::new();
        for path in &self.added {
            let line = format!("A {path}\n");
            out.push_str(&line);
        }
        for path in &self.modified {
            let line = format!("M {path}\n");
            out.push_str(&line);
        }
        for path in &self.deleted {
            let line = format!("D {path}\n");
            out.push_str(&line);
        }
        out
    }

    pub fn map_paths(&mut self, map: impl Fn(&str) -> String) {
        for change in &mut self.changes {
            match change {
                AppliedChange::Add { path, .. } | AppliedChange::Delete { path, .. } => {
                    *path = map(path);
                }
                AppliedChange::Update { path, move_to, .. } => {
                    *path = map(path);
                    if let Some(destination) = move_to {
                        *destination = map(destination);
                    }
                }
            }
        }
        self.added = self.added.iter().map(|path| map(path)).collect();
        self.modified = self.modified.iter().map(|path| map(path)).collect();
        self.deleted = self.deleted.iter().map(|path| map(path)).collect();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApplyPatchError {
    Parse(ParseError),
    DuplicateTarget(String),
    Read {
        path: String,
        message: String,
    },
    Write {
        path: String,
        message: String,
    },
    RemoveOriginal {
        path: String,
        message: String,
    },
    Delete {
        path: String,
        message: String,
    },
    ContextNotFound {
        path: String,
        context: String,
    },
    ExpectedLinesNotFound {
        path: String,
        old_lines: Vec<String>,
    },
    NoFilesModified,
}

impl fmt::Display for ApplyPatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApplyPatchError::Parse(error) => write!(formatter, "{error}"),
            ApplyPatchError::DuplicateTarget(path) => {
                write!(
                    formatter,
                    "invalid patch: multiple operations target {path}"
                )
            }
            ApplyPatchError::Read { path, message } => {
                write!(formatter, "Failed to read file to update {path}: {message}")
            }
            ApplyPatchError::Write { path, message } => {
                write!(formatter, "Failed to write file {path}: {message}")
            }
            ApplyPatchError::RemoveOriginal { path, message } => {
                write!(formatter, "Failed to remove original {path}: {message}")
            }
            ApplyPatchError::Delete { path, message } => {
                write!(formatter, "Failed to delete file {path}: {message}")
            }
            ApplyPatchError::ContextNotFound { path, context } => {
                write!(formatter, "Failed to find context '{context}' in {path}")
            }
            ApplyPatchError::ExpectedLinesNotFound { path, old_lines } => {
                write!(
                    formatter,
                    "Failed to find expected lines in {path}:\n{}",
                    old_lines.join("\n")
                )
            }
            ApplyPatchError::NoFilesModified => write!(formatter, "No files were modified."),
        }
    }
}

impl std::error::Error for ApplyPatchError {}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyPatchFailure {
    pub error: ApplyPatchError,
    pub applied: AppliedPatch,
}

impl ApplyPatchFailure {
    fn new(error: ApplyPatchError, applied: AppliedPatch) -> Self {
        Self { error, applied }
    }

    fn without_delta(error: ApplyPatchError) -> Self {
        Self::new(
            error,
            AppliedPatch {
                exact: true,
                ..AppliedPatch::default()
            },
        )
    }
}

impl fmt::Display for ApplyPatchFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.error)
    }
}

impl std::error::Error for ApplyPatchFailure {}

/// # Errors
///
/// Returns the failure with any changes that were applied before it.
#[expect(
    clippy::result_large_err,
    reason = "public API; boxing the failure ripples across the workspace and is tracked as a follow-up"
)]
pub fn apply_patch(patch: &str, fs: &dyn PatchFs) -> Result<AppliedPatch, ApplyPatchFailure> {
    let parsed = parse_patch(patch)
        .map_err(|error| ApplyPatchFailure::without_delta(ApplyPatchError::Parse(error)))?;
    apply_parsed(&parsed, fs)
}

/// # Errors
///
/// Returns the parse error when the patch text is malformed.
pub fn patch_paths(patch: &str) -> Result<Vec<String>, ParseError> {
    let parsed = parse_patch(patch)?;
    let mut paths: Vec<String> = Vec::new();
    let mut push = |path: &str| {
        if !paths.iter().any(|seen| seen == path) {
            paths.push(path.to_string());
        }
    };
    for hunk in &parsed.hunks {
        push(hunk.path());
        if let Hunk::UpdateFile {
            move_path: Some(target),
            ..
        } = hunk
        {
            push(target);
        }
    }
    Ok(paths)
}

#[derive(Debug, Clone, PartialEq)]
enum Prepared {
    Add {
        path: String,
        content: String,
        overwritten: Option<String>,
    },
    Delete {
        path: String,
        content: Option<String>,
    },
    Update {
        path: String,
        move_to: Option<String>,
        old_content: String,
        new_content: String,
        overwritten_move: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct PreparedChange {
    change: Prepared,
    inexact: bool,
}

#[derive(Debug)]
struct CommitFailure {
    error: ApplyPatchError,
    /// True when the partially applied change could not be undone and so
    /// remains on disk.
    residual: bool,
}

impl CommitFailure {
    fn new(error: ApplyPatchError) -> Self {
        Self {
            error,
            residual: false,
        }
    }
}

/// # Errors
///
/// Returns the failure with any changes that were applied before it.
#[expect(
    clippy::result_large_err,
    reason = "public API; boxing the failure ripples across the workspace and is tracked as a follow-up"
)]
pub fn apply_parsed(
    parsed: &ParsedPatch,
    fs: &dyn PatchFs,
) -> Result<AppliedPatch, ApplyPatchFailure> {
    let mut applied = AppliedPatch::new();
    let mut seen: Vec<(&str, bool)> = Vec::new();
    let mut move_destinations: Vec<&str> = Vec::new();
    for hunk in &parsed.hunks {
        let path = hunk.path();
        let destination = match hunk {
            Hunk::UpdateFile {
                move_path: Some(destination),
                ..
            } if destination.as_str() != path => Some(destination.as_str()),
            _ => None,
        };
        let mut conflict = if seen.iter().any(|(seen_path, _)| *seen_path == path)
            || move_destinations.contains(&path)
        {
            Some(path)
        } else {
            None
        };
        if let Some(destination) = destination {
            // A move may land on a path that was explicitly deleted earlier,
            // but not on one another hunk already reads, writes or moves to.
            let reusable = !move_destinations.contains(&destination)
                && seen
                    .iter()
                    .filter(|(seen_path, _)| *seen_path == destination)
                    .all(|(_, was_delete)| *was_delete);
            if reusable {
                move_destinations.push(destination);
            } else {
                conflict = conflict.or(Some(destination));
            }
        }
        if let Some(target) = conflict {
            return Err(ApplyPatchFailure::new(
                ApplyPatchError::DuplicateTarget(target.to_string()),
                applied,
            ));
        }
        seen.push((path, matches!(hunk, Hunk::DeleteFile { .. })));
    }
    if parsed.hunks.is_empty() {
        return Err(ApplyPatchFailure::new(
            ApplyPatchError::NoFilesModified,
            applied,
        ));
    }

    let mut prepared: Vec<PreparedChange> = Vec::with_capacity(parsed.hunks.len());
    for hunk in &parsed.hunks {
        match prepare_hunk(hunk, fs) {
            Ok(entry) => {
                if entry.inexact {
                    applied.exact = false;
                }
                prepared.push(entry);
            }
            Err(error) => {
                return Err(ApplyPatchFailure::new(error, applied));
            }
        }
    }

    for (index, entry) in prepared.iter().enumerate() {
        if let Err(commit_failure) = commit_prepared(&entry.change, fs) {
            let applied_before = prepared.get(..index).unwrap_or_default();
            let undone = rollback(fs, applied_before);
            let mut failure = AppliedPatch::new();
            let rollback_failed = undone.is_err();
            let residual = commit_failure.residual;
            if rollback_failed || residual {
                failure.exact = false;
                for entry in applied_before {
                    if let Some(recorded) = record_prepared(&entry.change) {
                        failure.changes.push(recorded);
                    }
                }
            }
            if residual {
                failure.changes.extend(record_prepared(&entry.change));
            }
            return Err(ApplyPatchFailure::new(commit_failure.error, failure));
        }
    }

    for entry in &prepared {
        match &entry.change {
            Prepared::Add {
                path,
                content,
                overwritten,
            } => {
                applied.changes.push(AppliedChange::Add {
                    path: path.clone(),
                    content: content.clone(),
                    overwritten: overwritten.clone(),
                });
                applied.added.push(path.clone());
            }
            Prepared::Delete { path, content } => {
                if let Some(content) = content {
                    applied.changes.push(AppliedChange::Delete {
                        path: path.clone(),
                        content: content.clone(),
                    });
                }
                applied.deleted.push(path.clone());
            }
            Prepared::Update {
                path,
                move_to,
                old_content,
                new_content,
                overwritten_move,
            } => {
                applied.changes.push(AppliedChange::Update {
                    path: path.clone(),
                    move_to: move_to.clone(),
                    old_content: old_content.clone(),
                    new_content: new_content.clone(),
                    overwritten_move: overwritten_move.clone(),
                });
                applied.modified.push(path.clone());
            }
        }
    }
    Ok(applied)
}

fn prepare_hunk(hunk: &Hunk, fs: &dyn PatchFs) -> Result<PreparedChange, ApplyPatchError> {
    match hunk {
        Hunk::AddFile { path, contents } => {
            let (overwritten, inexact) = match fs.read(path) {
                Ok(Some(text)) => (Some(text), false),
                Ok(None) => (None, false),
                Err(_) => (None, true),
            };
            Ok(PreparedChange {
                change: Prepared::Add {
                    path: path.clone(),
                    content: contents.clone(),
                    overwritten,
                },
                inexact,
            })
        }
        Hunk::DeleteFile { path } => {
            let (content, inexact) = match fs.read(path) {
                Ok(Some(text)) => (Some(text), false),
                Ok(None) => (None, false),
                Err(_) => (None, true),
            };
            Ok(PreparedChange {
                change: Prepared::Delete {
                    path: path.clone(),
                    content,
                },
                inexact,
            })
        }
        Hunk::UpdateFile {
            path,
            move_path,
            chunks,
        } => {
            let original = match fs.read(path) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    return Err(ApplyPatchError::Read {
                        path: path.clone(),
                        message: "file does not exist".to_string(),
                    })
                }
                Err(message) => {
                    return Err(ApplyPatchError::Read {
                        path: path.clone(),
                        message,
                    })
                }
            };
            let mut source = SourceFile::parse(&original);
            let replacements = compute_replacements(&source.line_texts(), path, chunks)?;
            source.apply_replacements(&replacements);
            let new_content = source.into_contents();

            // Moving a file onto itself would write the new content and then
            // remove the very file that was just written; treat it as an
            // in-place update instead.
            let move_path = move_path
                .as_deref()
                .filter(|destination| *destination != path.as_str());

            let (overwritten_move, inexact) = match move_path {
                Some(destination) => match fs.read(destination) {
                    Ok(Some(text)) => (Some(text), false),
                    Ok(None) => (None, false),
                    Err(_) => (None, true),
                },
                None => (None, false),
            };
            Ok(PreparedChange {
                change: Prepared::Update {
                    path: path.clone(),
                    move_to: move_path.map(ToString::to_string),
                    old_content: original,
                    new_content,
                    overwritten_move,
                },
                inexact,
            })
        }
    }
}

fn commit_prepared(change: &Prepared, fs: &dyn PatchFs) -> Result<(), CommitFailure> {
    match change {
        Prepared::Add { path, content, .. } => fs.write(path, content).map_err(|message| {
            CommitFailure::new(ApplyPatchError::Write {
                path: path.clone(),
                message,
            })
        }),
        Prepared::Delete { path, .. } => fs.remove(path).map_err(|message| {
            CommitFailure::new(ApplyPatchError::Delete {
                path: path.clone(),
                message,
            })
        }),
        Prepared::Update {
            path,
            move_to,
            new_content,
            overwritten_move,
            ..
        } => match move_to {
            Some(destination) => {
                fs.write(destination, new_content).map_err(|message| {
                    CommitFailure::new(ApplyPatchError::Write {
                        path: destination.clone(),
                        message,
                    })
                })?;
                if let Err(message) = fs.remove(path) {
                    let residual =
                        undo_destination(fs, destination, overwritten_move.as_ref()).is_err();
                    return Err(CommitFailure {
                        error: ApplyPatchError::RemoveOriginal {
                            path: path.clone(),
                            message,
                        },
                        residual,
                    });
                }
                Ok(())
            }
            None => fs.write(path, new_content).map_err(|message| {
                CommitFailure::new(ApplyPatchError::Write {
                    path: path.clone(),
                    message,
                })
            }),
        },
    }
}

fn undo_destination(
    fs: &dyn PatchFs,
    destination: &str,
    overwritten_move: Option<&String>,
) -> Result<(), String> {
    match overwritten_move {
        Some(previous) => fs.write(destination, previous),
        None => fs.remove(destination),
    }
}

fn rollback(fs: &dyn PatchFs, committed: &[PreparedChange]) -> Result<(), String> {
    let mut first_error: Option<String> = None;
    for entry in committed.iter().rev() {
        if let Err(message) = undo(fs, &entry.change) {
            if first_error.is_none() {
                first_error = Some(message);
            }
        }
    }
    match first_error {
        Some(message) => Err(message),
        None => Ok(()),
    }
}

fn undo(fs: &dyn PatchFs, change: &Prepared) -> Result<(), String> {
    match change {
        Prepared::Add {
            path, overwritten, ..
        } => match overwritten {
            Some(previous) => fs.write(path, previous),
            None => fs.remove(path),
        },
        Prepared::Delete { path, content, .. } => match content {
            Some(previous) => fs.write(path, previous),
            None => Ok(()),
        },
        Prepared::Update {
            path,
            move_to,
            old_content,
            overwritten_move,
            ..
        } => {
            fs.write(path, old_content)?;
            if let Some(destination) = move_to {
                undo_destination(fs, destination, overwritten_move.as_ref())?;
            }
            Ok(())
        }
    }
}

fn record_prepared(change: &Prepared) -> Option<AppliedChange> {
    match change {
        Prepared::Add {
            path,
            content,
            overwritten,
        } => Some(AppliedChange::Add {
            path: path.clone(),
            content: content.clone(),
            overwritten: overwritten.clone(),
        }),
        Prepared::Delete { path, content } => {
            content.as_ref().map(|content| AppliedChange::Delete {
                path: path.clone(),
                content: content.clone(),
            })
        }
        Prepared::Update {
            path,
            move_to,
            old_content,
            new_content,
            overwritten_move,
        } => Some(AppliedChange::Update {
            path: path.clone(),
            move_to: move_to.clone(),
            old_content: old_content.clone(),
            new_content: new_content.clone(),
            overwritten_move: overwritten_move.clone(),
        }),
    }
}

fn compute_replacements(
    original_lines: &[String],
    path: &str,
    chunks: &[UpdateFileChunk],
) -> Result<Vec<Replacement>, ApplyPatchError> {
    let mut replacements: Vec<Replacement> = Vec::new();
    let mut line_index = 0usize;

    for chunk in chunks {
        if let Some(context) = &chunk.change_context {
            match seek_sequence(
                original_lines,
                std::slice::from_ref(context),
                line_index,
                false,
            ) {
                Some(index) => line_index = index + 1,
                None => {
                    return Err(ApplyPatchError::ContextNotFound {
                        path: path.to_string(),
                        context: context.clone(),
                    })
                }
            }
        }

        if chunk.old_lines.is_empty() {
            // A pure insertion without an anchor appends to the file; when a
            // `@@ context` anchor located a line, the insertion belongs right
            // after it instead of at the end of the file.
            let insertion_index = if chunk.change_context.is_some() {
                line_index
            } else {
                original_lines.len()
            };
            replacements.push((insertion_index, 0, chunk.new_lines.clone()));
            continue;
        }

        let mut pattern: &[String] = &chunk.old_lines;
        let mut new_slice: &[String] = &chunk.new_lines;
        let mut found = seek_sequence(original_lines, pattern, line_index, chunk.is_end_of_file);
        if found.is_none() && pattern.last().is_some_and(String::is_empty) {
            pattern = pattern.get(..pattern.len() - 1).unwrap_or_default();
            if new_slice.last().is_some_and(String::is_empty) {
                new_slice = new_slice.get(..new_slice.len() - 1).unwrap_or_default();
            }
            found = seek_sequence(original_lines, pattern, line_index, chunk.is_end_of_file);
        }

        let Some(start_index) = found else {
            return Err(ApplyPatchError::ExpectedLinesNotFound {
                path: path.to_string(),
                old_lines: chunk.old_lines.clone(),
            });
        };

        let mut old_start = 0usize;
        let mut new_start = 0usize;
        for &(old_context, new_context) in &chunk.context_line_indices {
            if old_context >= pattern.len() || new_context >= new_slice.len() {
                break;
            }
            if old_start != old_context || new_start != new_context {
                replacements.push((
                    start_index + old_start,
                    old_context - old_start,
                    new_slice
                        .get(new_start..new_context)
                        .unwrap_or_default()
                        .to_vec(),
                ));
            }
            old_start = old_context + 1;
            new_start = new_context + 1;
        }
        if old_start != pattern.len() || new_start != new_slice.len() {
            replacements.push((
                start_index + old_start,
                pattern.len() - old_start,
                new_slice.get(new_start..).unwrap_or_default().to_vec(),
            ));
        }
        line_index = start_index + pattern.len();
    }

    replacements.sort_by_key(|(index, _, _)| *index);
    Ok(replacements)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemoryFs {
        files: Mutex<HashMap<String, String>>,
        unreadable: HashSet<String>,
        failing_writes: HashSet<String>,
        failing_removes: HashSet<String>,
    }

    impl MemoryFs {
        fn with_files(entries: &[(&str, &str)]) -> Self {
            let fs = Self::default();
            {
                let mut files = fs.files.lock().unwrap();
                for (path, contents) in entries {
                    files.insert((*path).to_string(), (*contents).to_string());
                }
            }
            fs
        }

        fn contents(&self, path: &str) -> Option<String> {
            self.files.lock().unwrap().get(path).cloned()
        }

        fn fail_writes_for(&mut self, path: &str) {
            self.failing_writes.insert(path.to_string());
        }
    }

    #[test]
    fn patch_paths_lists_hunk_targets_and_move_destinations() {
        let patch = "*** Begin Patch\n*** Add File: src/new.rs\n+hello\n*** Update File: src/old.rs\n*** Move to: src/moved.rs\n-old\n+new\n*** Delete File: docs/gone.md\n*** End Patch\n";
        assert_eq!(
            patch_paths(patch).unwrap(),
            vec![
                "src/new.rs".to_string(),
                "src/old.rs".to_string(),
                "src/moved.rs".to_string(),
                "docs/gone.md".to_string()
            ]
        );
        assert!(patch_paths("not a patch").is_err());
    }

    impl PatchFs for MemoryFs {
        fn read(&self, path: &str) -> Result<Option<String>, String> {
            if self.unreadable.contains(path) {
                return Err("permission denied".to_string());
            }
            Ok(self.files.lock().unwrap().get(path).cloned())
        }

        fn write(&self, path: &str, contents: &str) -> Result<(), String> {
            if self.failing_writes.contains(path) {
                return Err("disk full".to_string());
            }
            self.files
                .lock()
                .unwrap()
                .insert(path.to_string(), contents.to_string());
            Ok(())
        }

        fn remove(&self, path: &str) -> Result<(), String> {
            if self.failing_removes.contains(path) {
                return Err("file is locked".to_string());
            }
            match self.files.lock().unwrap().remove(path) {
                Some(_) => Ok(()),
                None => Err("file does not exist".to_string()),
            }
        }
    }

    #[test]
    fn applies_add_update_delete_and_move_in_order() {
        let fs = MemoryFs::with_files(&[
            ("update.txt", "keep\nold\nkeep\n"),
            ("move.txt", "move me\n"),
            ("delete.txt", "bye\n"),
            ("occupied.txt", "previous\n"),
        ]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: added.txt\n",
            "+new file\n",
            "*** Update File: update.txt\n",
            "@@\n",
            " keep\n",
            "-old\n",
            "+new\n",
            " keep\n",
            "*** Delete File: delete.txt\n",
            "*** Update File: move.txt\n",
            "*** Move to: moved/file.txt\n",
            "@@\n",
            "-move me\n",
            "+moved content\n",
            "*** Add File: occupied.txt\n",
            "+replaced\n",
            "*** End Patch"
        );
        let applied = apply_patch(patch, &fs).unwrap();
        assert!(applied.exact);
        assert_eq!(fs.contents("added.txt").as_deref(), Some("new file\n"));
        assert_eq!(
            fs.contents("update.txt").as_deref(),
            Some("keep\nnew\nkeep\n")
        );
        assert_eq!(fs.contents("delete.txt"), None);
        assert_eq!(fs.contents("move.txt"), None);
        assert_eq!(
            fs.contents("moved/file.txt").as_deref(),
            Some("moved content\n")
        );
        assert_eq!(fs.contents("occupied.txt").as_deref(), Some("replaced\n"));
        assert_eq!(applied.added, vec!["added.txt", "occupied.txt"]);
        assert_eq!(applied.modified, vec!["update.txt", "move.txt"]);
        assert_eq!(applied.deleted, vec!["delete.txt"]);
        assert_eq!(
            applied.summary(),
            "Success. Updated the following files:\n\
             A added.txt\nA occupied.txt\nM update.txt\nM move.txt\nD delete.txt\n"
        );

        let move_change = applied
            .changes
            .iter()
            .find(|change| change.path() == "move.txt")
            .unwrap();
        let AppliedChange::Update {
            move_to,
            overwritten_move,
            ..
        } = move_change
        else {
            panic!("expected move update");
        };
        assert_eq!(move_to.as_deref(), Some("moved/file.txt"));
        assert_eq!(overwritten_move, &None);
    }

    #[test]
    fn crlf_endings_survive_updates() {
        let fs = MemoryFs::with_files(&[("win.txt", "one\r\ntwo\r\nthree\r\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: win.txt\n",
            "@@\n",
            " one\n",
            "-two\n",
            "+TWO\n",
            " three\n",
            "*** End Patch"
        );
        apply_patch(patch, &fs).unwrap();
        assert_eq!(
            fs.contents("win.txt").as_deref(),
            Some("one\r\nTWO\r\nthree\r\n")
        );
    }

    #[test]
    fn update_appends_a_trailing_newline() {
        let fs = MemoryFs::with_files(&[("a.txt", "single line")]);
        let patch = "*** Begin Patch\n*** Update File: a.txt\n@@\n-single line\n+updated line\n*** End Patch";
        apply_patch(patch, &fs).unwrap();
        assert_eq!(fs.contents("a.txt").as_deref(), Some("updated line\n"));
    }

    #[test]
    fn a_pure_insertion_lands_after_its_context_line() {
        let fs = MemoryFs::with_files(&[("a.txt", "alpha\nbeta\ngamma\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@ beta\n",
            "+inserted\n",
            "*** End Patch"
        );
        apply_patch(patch, &fs).unwrap();
        assert_eq!(
            fs.contents("a.txt").as_deref(),
            Some("alpha\nbeta\ninserted\ngamma\n")
        );
    }

    #[test]
    fn a_pure_insertion_without_context_appends_at_the_end() {
        let fs = MemoryFs::with_files(&[("a.txt", "alpha\nbeta\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@\n",
            "+inserted\n",
            "*** End Patch"
        );
        apply_patch(patch, &fs).unwrap();
        assert_eq!(
            fs.contents("a.txt").as_deref(),
            Some("alpha\nbeta\ninserted\n")
        );
    }

    #[test]
    fn end_of_file_marker_anchors_to_the_end() {
        let fs = MemoryFs::with_files(&[("dup.txt", "same\nmiddle\nsame\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: dup.txt\n",
            "@@\n",
            " same\n",
            "*** End of File\n",
            "*** End Patch"
        );
        apply_patch(patch, &fs).unwrap();
        assert_eq!(
            fs.contents("dup.txt").as_deref(),
            Some("same\nmiddle\nsame\n")
        );
    }

    #[test]
    fn duplicate_targets_are_rejected_before_any_write() {
        let fs = MemoryFs::with_files(&[("a.txt", "a\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: a.txt\n",
            "+first\n",
            "*** Delete File: a.txt\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert_eq!(
            failure.error,
            ApplyPatchError::DuplicateTarget("a.txt".into())
        );
        assert!(failure.applied.is_empty());
        assert_eq!(fs.contents("a.txt").as_deref(), Some("a\n"));
    }

    #[test]
    fn a_move_destination_cannot_be_targeted_again() {
        let fs = MemoryFs::with_files(&[("a.txt", "old\n"), ("b.txt", "existing\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "*** Move to: b.txt\n",
            "@@\n",
            "-old\n",
            "+moved\n",
            "*** Update File: b.txt\n",
            "@@\n",
            "-existing\n",
            "+second\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert_eq!(
            failure.error,
            ApplyPatchError::DuplicateTarget("b.txt".into())
        );
        assert!(failure.applied.is_empty());
        assert_eq!(fs.contents("a.txt").as_deref(), Some("old\n"));
        assert_eq!(fs.contents("b.txt").as_deref(), Some("existing\n"));

        let reversed = concat!(
            "*** Begin Patch\n",
            "*** Update File: b.txt\n",
            "@@\n",
            "-existing\n",
            "+second\n",
            "*** Update File: a.txt\n",
            "*** Move to: b.txt\n",
            "@@\n",
            "-old\n",
            "+moved\n",
            "*** End Patch"
        );
        let failure = apply_patch(reversed, &fs).unwrap_err();
        assert_eq!(
            failure.error,
            ApplyPatchError::DuplicateTarget("b.txt".into())
        );
        assert_eq!(fs.contents("a.txt").as_deref(), Some("old\n"));
        assert_eq!(fs.contents("b.txt").as_deref(), Some("existing\n"));
    }

    #[test]
    fn a_move_may_reuse_a_deleted_path() {
        let fs = MemoryFs::with_files(&[("a.txt", "from\n"), ("b.txt", "existing\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Delete File: b.txt\n",
            "*** Update File: a.txt\n",
            "*** Move to: b.txt\n",
            "@@\n",
            "-from\n",
            "+new\n",
            "*** End Patch"
        );
        let applied = apply_patch(patch, &fs).unwrap();
        assert_eq!(fs.contents("a.txt"), None);
        assert_eq!(fs.contents("b.txt").as_deref(), Some("new\n"));
        assert_eq!(applied.deleted, vec!["b.txt"]);
        assert_eq!(applied.modified, vec!["a.txt"]);
    }

    #[test]
    fn a_move_to_the_same_path_is_a_plain_update() {
        let fs = MemoryFs::with_files(&[("a.txt", "old\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "*** Move to: a.txt\n",
            "@@\n",
            "-old\n",
            "+new\n",
            "*** End Patch"
        );
        let applied = apply_patch(patch, &fs).unwrap();
        assert_eq!(fs.contents("a.txt").as_deref(), Some("new\n"));
        assert_eq!(applied.modified, vec!["a.txt"]);
        let AppliedChange::Update { move_to, .. } = &applied.changes[0] else {
            panic!("expected update change");
        };
        assert!(move_to.is_none());
    }

    #[test]
    fn a_failed_hunk_leaves_nothing_behind() {
        let fs = MemoryFs::with_files(&[("first.txt", "old\n"), ("second.txt", "content\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: added.txt\n",
            "+ok\n",
            "*** Update File: second.txt\n",
            "@@\n",
            "-missing context\n",
            "+never\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(
            failure.error,
            ApplyPatchError::ExpectedLinesNotFound { .. }
        ));
        assert!(failure.applied.is_empty());
        assert!(fs.contents("added.txt").is_none());
        assert_eq!(fs.contents("second.txt").as_deref(), Some("content\n"));
    }

    #[test]
    fn a_failed_write_rolls_back_the_earlier_changes() {
        let mut fs = MemoryFs::with_files(&[("first.txt", "old\n"), ("second.txt", "content\n")]);
        fs.fail_writes_for("second.txt");
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: first.txt\n",
            "+new\n",
            "*** Update File: second.txt\n",
            "@@\n",
            "-content\n",
            "+replaced\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(failure.error, ApplyPatchError::Write { .. }));
        assert_eq!(fs.contents("first.txt").as_deref(), Some("old\n"));
        assert_eq!(fs.contents("second.txt").as_deref(), Some("content\n"));
    }

    #[test]
    fn missing_context_line_reports_the_context() {
        let fs = MemoryFs::with_files(&[("a.txt", "body\n")]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: a.txt\n",
            "@@ nowhere\n",
            "-body\n",
            "+new\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert_eq!(
            failure.error.to_string(),
            "Failed to find context 'nowhere' in a.txt"
        );
    }

    #[test]
    fn update_of_missing_file_fails_as_read() {
        let fs = MemoryFs::default();
        let patch = "*** Begin Patch\n*** Update File: ghost.txt\n@@\n-a\n+b\n*** End Patch";
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert_eq!(
            failure.error,
            ApplyPatchError::Read {
                path: "ghost.txt".into(),
                message: "file does not exist".into(),
            }
        );
    }

    #[test]
    fn delete_of_missing_file_fails() {
        let fs = MemoryFs::default();
        let patch = "*** Begin Patch\n*** Delete File: ghost.txt\n*** End Patch";
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(failure.error, ApplyPatchError::Delete { .. }));
        assert!(failure.applied.is_empty());
    }

    #[test]
    fn empty_patch_is_rejected() {
        let fs = MemoryFs::default();
        let failure = apply_patch("*** Begin Patch\n*** End Patch", &fs).unwrap_err();
        assert_eq!(failure.error.to_string(), "No files were modified.");
    }

    #[test]
    fn unreadable_pre_state_marks_the_delta_inexact() {
        let mut fs = MemoryFs::with_files(&[("secret.bin", "binary")]);
        fs.unreadable.insert("secret.bin".to_string());
        let patch = "*** Begin Patch\n*** Add File: secret.bin\n+new text\n*** End Patch";
        let applied = apply_patch(patch, &fs).unwrap();
        assert!(!applied.exact);
        assert_eq!(fs.contents("secret.bin").as_deref(), Some("new text\n"));
    }

    #[test]
    fn a_failed_move_removal_rolls_back_the_destination_write() {
        let mut fs = MemoryFs::with_files(&[("source.txt", "content\n")]);
        fs.failing_removes.insert("source.txt".to_string());
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: source.txt\n",
            "*** Move to: dest.txt\n",
            "@@\n",
            "-content\n",
            "+content\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(
            failure.error,
            ApplyPatchError::RemoveOriginal { .. }
        ));
        assert_eq!(fs.contents("source.txt").as_deref(), Some("content\n"));
        assert!(fs.contents("dest.txt").is_none());
        assert_eq!(failure.applied.changes.len(), 0);
    }

    #[test]
    fn a_failed_rollback_is_reported_as_inexact() {
        let mut fs = MemoryFs::with_files(&[("second.txt", "content\n")]);
        fs.failing_removes.insert("added.txt".to_string());
        fs.fail_writes_for("second.txt");
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: added.txt\n",
            "+ok\n",
            "*** Update File: second.txt\n",
            "@@\n",
            "-content\n",
            "+replaced\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(failure.error, ApplyPatchError::Write { .. }));
        assert!(!failure.applied.exact);
        assert_eq!(
            failure.applied.changes,
            vec![AppliedChange::Add {
                path: "added.txt".into(),
                content: "ok\n".into(),
                overwritten: None,
            }]
        );
        assert_eq!(fs.contents("added.txt").as_deref(), Some("ok\n"));
        assert_eq!(fs.contents("second.txt").as_deref(), Some("content\n"));
    }

    #[test]
    fn a_failed_move_undo_is_reported_as_inexact() {
        let mut fs = MemoryFs::with_files(&[("source.txt", "content\n")]);
        fs.failing_removes.insert("source.txt".to_string());
        fs.failing_removes.insert("dest.txt".to_string());
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Update File: source.txt\n",
            "*** Move to: dest.txt\n",
            "@@\n",
            "-content\n",
            "+content\n",
            "*** End Patch"
        );
        let failure = apply_patch(patch, &fs).unwrap_err();
        assert!(matches!(
            failure.error,
            ApplyPatchError::RemoveOriginal { .. }
        ));
        assert!(!failure.applied.exact);
        assert_eq!(failure.applied.changes.len(), 1);
        assert_eq!(fs.contents("source.txt").as_deref(), Some("content\n"));
        assert_eq!(fs.contents("dest.txt").as_deref(), Some("content\n"));
    }

    #[test]
    fn map_paths_rewrites_changes_and_summary_lists() {
        let fs = MemoryFs::with_files(&[
            ("update.txt", "old\n"),
            ("move.txt", "move me\n"),
            ("delete.txt", "bye\n"),
        ]);
        let patch = concat!(
            "*** Begin Patch\n",
            "*** Add File: added.txt\n",
            "+new file\n",
            "*** Update File: update.txt\n",
            "@@\n",
            "-old\n",
            "+new\n",
            "*** Delete File: delete.txt\n",
            "*** Update File: move.txt\n",
            "*** Move to: moved/file.txt\n",
            "@@\n",
            "-move me\n",
            "+moved content\n",
            "*** End Patch"
        );
        let mut applied = apply_patch(patch, &fs).unwrap();
        applied.map_paths(|path| format!("workspace/{path}"));

        assert_eq!(applied.added, vec!["workspace/added.txt"]);
        assert_eq!(
            applied.modified,
            vec!["workspace/update.txt", "workspace/move.txt"]
        );
        assert_eq!(applied.deleted, vec!["workspace/delete.txt"]);
        assert_eq!(
            applied.summary_lines(),
            "A workspace/added.txt\nM workspace/update.txt\nM workspace/move.txt\nD workspace/delete.txt\n"
        );
        let AppliedChange::Update {
            path,
            move_to: Some(destination),
            old_content,
            new_content,
            ..
        } = applied
            .changes
            .iter()
            .find(|change| change.path() == "workspace/move.txt")
            .expect("moved update present")
        else {
            panic!("expected the move to be mapped");
        };
        assert_eq!(path, "workspace/move.txt");
        assert_eq!(destination, "workspace/moved/file.txt");
        assert_eq!(old_content, "move me\n");
        assert_eq!(new_content, "moved content\n");
    }
}
