//! Phoenix-native implementation of the `apply_patch` file format.
//!
//! The engine is deliberately I/O-agnostic: callers provide a [`PatchFs`] implementation
//! (the tool registry supplies a path-jailed one; tests use in-memory variants). Application
//! runs in two phases. The prepare phase reads the pre-state and decides every change
//! without writing, so a hunk that does not match is reported before anything is touched.
//! The commit phase then writes, and a failed write rolls the already-committed changes
//! back, so the patch either lands whole or does not land at all. The accumulated
//! [`AppliedPatch`] delta reports what was actually committed — and marks itself inexact
//! when a pre-state could not be read or the rollback itself failed — so callers can keep
//! turn diffs honest.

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

/// Filesystem operations the engine needs. Paths are the exact strings spelled in the
/// patch; implementations decide how to resolve and contain them.
pub trait PatchFs {
    /// Read a UTF-8 text file. `Ok(None)` means the path does not exist; `Err` means it
    /// exists but cannot be read as text (binary, oversized, permission denied).
    fn read(&self, path: &str) -> Result<Option<String>, String>;
    /// Replace (or create) a UTF-8 text file, creating missing parents.
    fn write(&self, path: &str, contents: &str) -> Result<(), String>;
    /// Delete a file. Removing a missing path is an error.
    fn remove(&self, path: &str) -> Result<(), String>;
}

/// One committed file change, in application order.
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
    /// The path spelled in the patch for this change (update source for moves).
    pub fn path(&self) -> &str {
        match self {
            AppliedChange::Add { path, .. }
            | AppliedChange::Delete { path, .. }
            | AppliedChange::Update { path, .. } => path,
        }
    }

    /// Machine-readable kind: `add`, `delete`, or `update` (moves are updates with a
    /// `move_to` target).
    pub fn kind(&self) -> &'static str {
        match self {
            AppliedChange::Add { .. } => "add",
            AppliedChange::Delete { .. } => "delete",
            AppliedChange::Update { .. } => "update",
        }
    }
}

/// The textual mutations that were committed while applying a patch. `exact` is false when
/// a pre-state could not be read (binary/oversized/unreadable) or a write failed, meaning
/// the recorded old/new contents must not be trusted for diffing.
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

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Reference-format success report: `A`/`M`/`D` lines in application order.
    pub fn summary(&self) -> String {
        let mut out = String::from("Success. Updated the following files:\n");
        out.push_str(&self.summary_lines());
        out
    }

    /// Just the `A`/`M`/`D` lines (used when a failure must report partial progress).
    pub fn summary_lines(&self) -> String {
        let mut out = String::new();
        for path in &self.added {
            out.push_str(&format!("A {path}\n"));
        }
        for path in &self.modified {
            out.push_str(&format!("M {path}\n"));
        }
        for path in &self.deleted {
            out.push_str(&format!("D {path}\n"));
        }
        out
    }

    /// Rewrite every path with `map`, in place. Callers use this to hand downstream
    /// consumers (turn-diff tracking, structured payloads) display-normalized paths
    /// without re-reading the filesystem.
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

/// Why a patch could not be applied.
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

/// A failed application together with the changes that were committed before the failure.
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

/// Parse and apply `patch` in one step.
pub fn apply_patch(patch: &str, fs: &dyn PatchFs) -> Result<AppliedPatch, ApplyPatchFailure> {
    let parsed = parse_patch(patch)
        .map_err(|error| ApplyPatchFailure::without_delta(ApplyPatchError::Parse(error)))?;
    apply_parsed(&parsed, fs)
}

/// The workspace paths a patch touches, in first-seen order: every hunk target plus any
/// `*** Move to:` destination.
///
/// Session-scoped patch approvals are keyed per file (Codex parity), so this is the set of
/// paths one approval for this patch would cover.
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

/// One prepared file change: everything decided, nothing written yet.
///
/// The patch is applied in two phases. The *prepare* phase reads the pre-state and
/// computes what each file would become; the *commit* phase writes. Splitting them
/// means a patch whose later hunk does not apply — a context that does not match, a
/// file that cannot be read — never writes the earlier hunks at all.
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

/// A prepared change and whether its pre-state was fully known.
///
/// `inexact` is true when a pre-state could not be read, so the rollback would not
/// know what to restore. The change is still prepared — it is the *guarantee* that is
/// lost, not the change itself.
#[derive(Debug, Clone, PartialEq)]
struct PreparedChange {
    change: Prepared,
    inexact: bool,
}

/// Apply an already-parsed patch. Callers that must inspect metadata (for example the
/// optional environment marker) parse first and use this entry point.
pub fn apply_parsed(
    parsed: &ParsedPatch,
    fs: &dyn PatchFs,
) -> Result<AppliedPatch, ApplyPatchFailure> {
    let mut applied = AppliedPatch::new();
    let mut seen: Vec<&str> = Vec::new();
    for hunk in &parsed.hunks {
        if seen.contains(&hunk.path()) {
            return Err(ApplyPatchFailure::new(
                ApplyPatchError::DuplicateTarget(hunk.path().to_string()),
                applied,
            ));
        }
        seen.push(hunk.path());
    }
    if parsed.hunks.is_empty() {
        return Err(ApplyPatchFailure::new(
            ApplyPatchError::NoFilesModified,
            applied,
        ));
    }

    // The prepare phase reads and decides; it never writes.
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

    // The commit phase writes. If a write fails, the changes already made are undone,
    // so the patch either lands whole or does not land at all.
    for (index, entry) in prepared.iter().enumerate() {
        if let Err(error) = commit_prepared(&entry.change, fs) {
            let undone = rollback(fs, &prepared[..index]);
            let mut failure = AppliedPatch::new();
            if undone.is_err() {
                // The rollback itself failed, so what is on disk is no longer the
                // original. The delta records what survived.
                failure.exact = false;
                for entry in &prepared[..index] {
                    if let Some(recorded) = record_prepared(&entry.change) {
                        failure.changes.push(recorded);
                    }
                }
            }
            return Err(ApplyPatchFailure::new(error, failure));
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

/// Read the pre-state and compute the change, without writing anything.
fn prepare_hunk(hunk: &Hunk, fs: &dyn PatchFs) -> Result<PreparedChange, ApplyPatchError> {
    match hunk {
        Hunk::AddFile { path, contents } => {
            let (overwritten, inexact) = match fs.read(path) {
                Ok(Some(text)) => (Some(text), false),
                Ok(None) => (None, false),
                // The pre-state could not be read, so the rollback would not know what
                // to restore.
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
                    move_to: move_path.clone(),
                    old_content: original,
                    new_content,
                    overwritten_move,
                },
                inexact,
            })
        }
    }
}

/// Write one prepared change.
fn commit_prepared(change: &Prepared, fs: &dyn PatchFs) -> Result<(), ApplyPatchError> {
    match change {
        Prepared::Add { path, content, .. } => {
            fs.write(path, content)
                .map_err(|message| ApplyPatchError::Write {
                    path: path.clone(),
                    message,
                })
        }
        Prepared::Delete { path, .. } => {
            fs.remove(path).map_err(|message| ApplyPatchError::Delete {
                path: path.clone(),
                message,
            })
        }
        Prepared::Update {
            path,
            move_to,
            new_content,
            overwritten_move,
            ..
        } => match move_to {
            Some(destination) => {
                fs.write(destination, new_content)
                    .map_err(|message| ApplyPatchError::Write {
                        path: destination.clone(),
                        message,
                    })?;
                if let Err(message) = fs.remove(path) {
                    // The destination write landed but the source removal did not, so
                    // the move is half-applied. Put the destination back: a move that
                    // leaves a duplicate behind is worse than one that did not happen.
                    let _ = undo_destination(fs, destination, overwritten_move);
                    return Err(ApplyPatchError::RemoveOriginal {
                        path: path.clone(),
                        message,
                    });
                }
                Ok(())
            }
            None => fs
                .write(path, new_content)
                .map_err(|message| ApplyPatchError::Write {
                    path: path.clone(),
                    message,
                }),
        },
    }
}

/// Restore a move destination to the state it was in before the move.
fn undo_destination(
    fs: &dyn PatchFs,
    destination: &str,
    overwritten_move: &Option<String>,
) -> Result<(), String> {
    match overwritten_move {
        Some(previous) => fs.write(destination, previous),
        None => {
            // The destination did not exist before the move.
            let _ = fs.remove(destination);
            Ok(())
        }
    }
}

/// Undo the changes that were already committed.
///
/// The pre-state of every change was captured during the prepare phase, so this is a
/// straight restore. The rollback is best-effort: every change is attempted even if an
/// earlier one could not be undone, so one stuck file does not strand the rest.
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

/// Undo one committed change.
fn undo(fs: &dyn PatchFs, change: &Prepared) -> Result<(), String> {
    match change {
        Prepared::Add {
            path, overwritten, ..
        } => match overwritten {
            Some(previous) => fs.write(path, previous),
            None => {
                // The file did not exist before, so it must not exist now.
                let _ = fs.remove(path);
                Ok(())
            }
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
                undo_destination(fs, destination, overwritten_move)?;
            }
            Ok(())
        }
    }
}

/// The delta entry a prepared change would produce, for the failure report.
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

/// Locate each chunk in the original lines and produce non-overlapping replacements.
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
            replacements.push((original_lines.len(), 0, chunk.new_lines.clone()));
            continue;
        }

        // The last element of `old_lines` is frequently an empty string that represents
        // the terminating newline of the region; retry without it when the direct search
        // fails so end-of-file edits still locate their context.
        let mut pattern: &[String] = &chunk.old_lines;
        let mut new_slice: &[String] = &chunk.new_lines;
        let mut found = seek_sequence(original_lines, pattern, line_index, chunk.is_end_of_file);
        if found.is_none() && pattern.last().is_some_and(String::is_empty) {
            pattern = &pattern[..pattern.len() - 1];
            if new_slice.last().is_some_and(String::is_empty) {
                new_slice = &new_slice[..new_slice.len() - 1];
            }
            found = seek_sequence(original_lines, pattern, line_index, chunk.is_end_of_file);
        }

        let Some(start_index) = found else {
            return Err(ApplyPatchError::ExpectedLinesNotFound {
                path: path.to_string(),
                old_lines: chunk.old_lines.clone(),
            });
        };

        // Context lines appear on both sides of the patch; keep the original lines in
        // place so their exact spelling and terminators survive mixed-ending files.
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
                    new_slice[new_start..new_context].to_vec(),
                ));
            }
            old_start = old_context + 1;
            new_start = new_context + 1;
        }
        if old_start != pattern.len() || new_start != new_slice.len() {
            replacements.push((
                start_index + old_start,
                pattern.len() - old_start,
                new_slice[new_start..].to_vec(),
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

        /// Make every write to `path` fail, so the rollback path can be exercised.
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
        // The patch is atomic: the hunk that could not be prepared is discovered
        // before anything is written, so the earlier add never happened.
        assert!(failure.applied.is_empty());
        assert!(fs.contents("added.txt").is_none());
        assert_eq!(fs.contents("second.txt").as_deref(), Some("content\n"));
    }

    #[test]
    fn a_failed_write_rolls_back_the_earlier_changes() {
        let mut fs = MemoryFs::with_files(&[("first.txt", "old\n"), ("second.txt", "content\n")]);
        // The write of `second.txt` fails; the add of `first.txt` has already landed.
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
        // The rollback restored the file the add had overwritten.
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
        // Nothing was written, so there is no delta to distrust.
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
        // The move is undone: the source is where it was and the destination does not
        // exist. Leaving a duplicate behind would be a half-applied move.
        assert_eq!(fs.contents("source.txt").as_deref(), Some("content\n"));
        assert!(fs.contents("dest.txt").is_none());
        assert!(failure.applied.changes.is_empty());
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
