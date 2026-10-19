//! Delta-driven turn-diff tracking.
//!
//! A turn's workspace mutations are accumulated from the committed [`AppliedPatch`] deltas
//! the `apply_patch` tool reports, without re-reading the filesystem: the first delta that
//! mentions a path captures the pre-turn baseline, and later deltas update its current
//! content. Rendering is git-style — `diff --git` headers, mode lines, blob SHA-1 `index`
//! lines and unified hunks with three lines of context — so the result can be attached to a
//! review or applied with `git apply`. An inexact delta (a pre-state that could not be read)
//! invalidates the whole turn diff instead of reporting content the tracker cannot vouch for;
//! once invalidated, the tracker stays invalid for the rest of the turn.

use std::collections::{HashMap, HashSet};

use phoenix_apply_patch::{AppliedChange, AppliedPatch};
use sha1::Digest as _;

const ZERO_OID: &str = "0000000000000000000000000000000000000000";
const DEV_NULL: &str = "/dev/null";
const REGULAR_FILE_MODE: &str = "100644";
/// Lines of context on each side of a hunk, like `git diff`.
const CONTEXT_LINES: usize = 3;
/// Above this many cells in the longest-common-subsequence table the renderer falls back to
/// a single coarse, content-exact replacement hunk instead of stalling on a pathological diff.
const MAX_DIFF_CELLS: usize = 4_000_000;

#[derive(Clone, Debug)]
struct TrackedContent {
    content: String,
    revision: u64,
}

impl TrackedContent {
    fn new(content: &str, revision: u64) -> Self {
        Self {
            content: content.to_string(),
            revision,
        }
    }
}

#[derive(Debug, Clone, Eq, Hash, PartialEq)]
struct DiffCacheKey {
    left_path: String,
    left_revision: Option<u64>,
    right_path: String,
    right_revision: Option<u64>,
}

/// Accumulates the net text diff for one turn from committed `apply_patch` deltas.
///
/// Paths are opaque, display-normalized strings supplied by the caller (the tool registry
/// resolves them through the path jail), so the tracker never touches the filesystem.
#[derive(Debug, Default, Clone)]
pub struct TurnDiffTracker {
    valid: bool,
    baseline_by_path: HashMap<String, TrackedContent>,
    current_by_path: HashMap<String, TrackedContent>,
    origin_by_current_path: HashMap<String, String>,
    next_revision: u64,
    rendered_diffs: HashMap<DiffCacheKey, Option<String>>,
    unified_diff: Option<String>,
    #[cfg(test)]
    rendered_diff_count: std::cell::Cell<usize>,
}

impl TurnDiffTracker {
    pub fn new() -> Self {
        Self {
            valid: true,
            ..Self::default()
        }
    }

    /// Record a committed patch delta.
    ///
    /// Returns what the caller should publish: `Some(diff)` when a turn diff exists (or
    /// existed) after this delta — an empty string means the diff was invalidated — and
    /// `None` when there is still nothing to say. Once invalid, later deltas are ignored.
    pub fn track_delta(&mut self, delta: &AppliedPatch) -> Option<String> {
        if !self.valid {
            return None;
        }
        let had_unified_diff = self.unified_diff.is_some();
        if !delta.exact {
            self.invalidate();
        } else {
            for change in &delta.changes {
                self.apply_change(change);
            }
            self.refresh_unified_diff();
        }
        if had_unified_diff || self.unified_diff.is_some() {
            Some(self.unified_diff.clone().unwrap_or_default())
        } else {
            None
        }
    }

    /// Permanently invalidate the turn diff for the rest of the run.
    pub fn invalidate(&mut self) {
        self.valid = false;
        self.rendered_diffs.clear();
        self.unified_diff = None;
    }

    /// The current git-style unified diff, if the turn has one.
    pub fn unified_diff(&self) -> Option<&str> {
        self.unified_diff.as_deref()
    }

    pub fn is_valid(&self) -> bool {
        self.valid
    }

    fn apply_change(&mut self, change: &AppliedChange) {
        match change {
            AppliedChange::Add {
                path,
                content,
                overwritten,
            } => self.apply_add(path.clone(), content, overwritten.as_deref()),
            AppliedChange::Delete { path, content } => {
                self.apply_delete(path.clone(), content);
            }
            AppliedChange::Update {
                path,
                move_to,
                old_content,
                new_content,
                overwritten_move,
            } => self.apply_update(
                path.clone(),
                move_to.clone(),
                old_content,
                new_content,
                overwritten_move.as_deref(),
            ),
        }
    }

    /// Additions do not create a baseline unless they overwrite existing content; an addition
    /// at a path that was a move destination resets its origin so the pair is not treated as
    /// a rename.
    fn apply_add(&mut self, path: String, content: &str, overwritten: Option<&str>) {
        self.origin_by_current_path.remove(&path);
        if !self.current_by_path.contains_key(&path) && !self.baseline_by_path.contains_key(&path) {
            if let Some(overwritten) = overwritten {
                let revision = self.next_revision();
                let tracked = TrackedContent::new(overwritten, revision);
                self.baseline_by_path.insert(path.clone(), tracked);
            }
        }
        let revision = self.next_revision();
        self.current_by_path
            .insert(path, TrackedContent::new(content, revision));
    }

    fn apply_delete(&mut self, path: String, content: &str) {
        if self.current_by_path.remove(&path).is_none()
            && !self.baseline_by_path.contains_key(&path)
        {
            let revision = self.next_revision();
            let tracked = TrackedContent::new(content, revision);
            self.baseline_by_path.insert(path.clone(), tracked);
        }
        self.origin_by_current_path.remove(&path);
    }

    /// Applies an update and records the rename origin. The move destination is handled first
    /// so a move over existing content and a delete of the source in the same patch stay
    /// ordered like the filesystem operations were.
    fn apply_update(
        &mut self,
        source_path: String,
        destination_path: Option<String>,
        old_content: &str,
        new_content: &str,
        overwritten_move: Option<&str>,
    ) {
        if !self.current_by_path.contains_key(&source_path)
            && !self.baseline_by_path.contains_key(&source_path)
        {
            let revision = self.next_revision();
            let tracked = TrackedContent::new(old_content, revision);
            self.baseline_by_path.insert(source_path.clone(), tracked);
        }

        match destination_path {
            Some(destination) => {
                if !self.current_by_path.contains_key(&destination)
                    && !self.baseline_by_path.contains_key(&destination)
                {
                    if let Some(overwritten_move) = overwritten_move {
                        let revision = self.next_revision();
                        let tracked = TrackedContent::new(overwritten_move, revision);
                        self.baseline_by_path.insert(destination.clone(), tracked);
                    }
                }
                let origin = self
                    .origin_by_current_path
                    .remove(&source_path)
                    .unwrap_or_else(|| source_path.clone());
                self.current_by_path.remove(&source_path);
                let revision = self.next_revision();
                self.current_by_path.insert(
                    destination.clone(),
                    TrackedContent::new(new_content, revision),
                );
                self.origin_by_current_path.remove(&destination);
                if destination != origin {
                    self.origin_by_current_path.insert(destination, origin);
                }
            }
            None => {
                let revision = self.next_revision();
                self.current_by_path
                    .insert(source_path, TrackedContent::new(new_content, revision));
            }
        }
    }

    fn next_revision(&mut self) -> u64 {
        let revision = self.next_revision;
        self.next_revision += 1;
        revision
    }

    /// Destinations whose original path still has a meaningful baseline and no longer exists
    /// are rendered as a single rename diff from the origin to the destination.
    fn rename_pairs(&self) -> HashMap<String, String> {
        self.origin_by_current_path
            .iter()
            .filter_map(|(destination, origin)| {
                if destination == origin
                    || self.current_by_path.contains_key(origin)
                    || !self.current_by_path.contains_key(destination)
                    || !self.baseline_by_path.contains_key(origin)
                    || self.baseline_by_path.contains_key(destination)
                {
                    None
                } else {
                    Some((origin.clone(), destination.clone()))
                }
            })
            .collect()
    }

    fn refresh_unified_diff(&mut self) {
        let rename_pairs = self.rename_pairs();
        let paired_destinations: HashSet<String> = rename_pairs.values().cloned().collect();
        let mut handled = HashSet::new();
        let mut paths: Vec<String> = self
            .baseline_by_path
            .keys()
            .chain(self.current_by_path.keys())
            .cloned()
            .collect();
        paths.sort();
        paths.dedup();

        let mut previous_diffs = std::mem::take(&mut self.rendered_diffs);
        let mut rendered_diffs = HashMap::new();
        let mut aggregated = String::new();

        for path in paths {
            if !handled.insert(path.clone()) {
                continue;
            }
            let (left_path, right_path) = if paired_destinations.contains(&path) {
                continue;
            } else if let Some(destination) = rename_pairs.get(&path) {
                handled.insert(destination.clone());
                (path.clone(), destination.clone())
            } else {
                (path.clone(), path.clone())
            };

            let left_content = self.baseline_by_path.get(&left_path);
            let right_content = self.current_by_path.get(&right_path);
            let key = DiffCacheKey {
                left_path: left_path.clone(),
                left_revision: left_content.map(|tracked| tracked.revision),
                right_path: right_path.clone(),
                right_revision: right_content.map(|tracked| tracked.revision),
            };
            let rendered = previous_diffs.remove(&key).unwrap_or_else(|| {
                #[cfg(test)]
                self.rendered_diff_count
                    .set(self.rendered_diff_count.get() + 1);
                render_diff(
                    &left_path,
                    left_content.map(|tracked| tracked.content.as_str()),
                    &right_path,
                    right_content.map(|tracked| tracked.content.as_str()),
                )
            });
            if let Some(diff) = rendered.as_deref() {
                aggregated.push_str(diff);
                if !aggregated.ends_with('\n') {
                    aggregated.push('\n');
                }
            }
            rendered_diffs.insert(key, rendered);
        }

        self.rendered_diffs = rendered_diffs;
        self.unified_diff = (!aggregated.is_empty()).then_some(aggregated);
    }

    #[cfg(test)]
    fn rendered_diff_count(&self) -> usize {
        self.rendered_diff_count.get()
    }
}

/// Renders one file pair as a git-style diff, or `None` when both sides are equal.
fn render_diff(
    left_path: &str,
    left_content: Option<&str>,
    right_path: &str,
    right_content: Option<&str>,
) -> Option<String> {
    if left_content == right_content {
        return None;
    }
    let left_display = left_path.replace('\\', "/");
    let right_display = right_path.replace('\\', "/");

    let left_oid = left_content.map_or_else(
        || ZERO_OID.to_string(),
        |content| git_blob_oid(content.as_bytes()),
    );
    let right_oid = right_content.map_or_else(
        || ZERO_OID.to_string(),
        |content| git_blob_oid(content.as_bytes()),
    );

    let mut diff = format!("diff --git a/{left_display} b/{right_display}\n");
    match (left_content, right_content) {
        (None, Some(_)) => {
            diff.push_str(&format!("new file mode {REGULAR_FILE_MODE}\n"));
        }
        (Some(_), None) => {
            diff.push_str(&format!("deleted file mode {REGULAR_FILE_MODE}\n"));
        }
        (Some(_), Some(_)) => {}
        (None, None) => return None,
    }
    diff.push_str(&format!("index {left_oid}..{right_oid}\n"));

    let hunks = render_unified_hunks(
        left_content.unwrap_or_default(),
        right_content.unwrap_or_default(),
    );
    if hunks.is_empty() {
        // Empty content on both sides (for example adding an empty file): git emits the mode
        // and index lines without `---`/`+++` headers or hunks.
        return Some(diff);
    }
    let old_header = if left_content.is_some() {
        format!("a/{left_display}")
    } else {
        DEV_NULL.to_string()
    };
    let new_header = if right_content.is_some() {
        format!("b/{right_display}")
    } else {
        DEV_NULL.to_string()
    };
    diff.push_str(&format!("--- {old_header}\n+++ {new_header}\n{hunks}"));
    Some(diff)
}

/// A maximal run of changed lines, in 0-based half-open line coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChangeBlock {
    old_start: usize,
    old_len: usize,
    new_start: usize,
    new_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Context,
    Removed,
    Added,
}

/// Renders unified hunks for `old` against `new`, including `\ No newline at end of file`
/// markers where git would emit them.
fn render_unified_hunks(old: &str, new: &str) -> String {
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let blocks = change_blocks(&old_lines, &new_lines);
    if blocks.is_empty() {
        return String::new();
    }

    // Merge blocks that are separated by at most twice the context radius; git grows a single
    // hunk while the unchanging gap fits inside both context windows.
    let mut groups: Vec<Vec<ChangeBlock>> = Vec::new();
    for block in blocks {
        let merges = groups
            .last()
            .and_then(|group| group.last())
            .is_some_and(|last| {
                block
                    .old_start
                    .saturating_sub(last.old_start + last.old_len)
                    <= 2 * CONTEXT_LINES
            });
        if merges {
            groups.last_mut().expect("group exists").push(block);
        } else {
            groups.push(vec![block]);
        }
    }

    let mut out = String::new();
    for group in groups {
        let first = group.first().expect("group is not empty");
        let last = group.last().expect("group is not empty");
        let old_start = first.old_start.saturating_sub(CONTEXT_LINES);
        let lead = first.old_start - old_start;
        let new_start = first.new_start - lead;

        let mut old_index = old_start;
        let mut new_index = new_start;
        let mut body = String::new();
        for block in &group {
            while old_index < block.old_start {
                push_line(&mut body, LineKind::Context, old_lines[old_index]);
                old_index += 1;
            }
            for line in &old_lines[block.old_start..block.old_start + block.old_len] {
                push_line(&mut body, LineKind::Removed, line);
            }
            for line in &new_lines[block.new_start..block.new_start + block.new_len] {
                push_line(&mut body, LineKind::Added, line);
            }
            old_index = block.old_start + block.old_len;
            new_index = block.new_start + block.new_len;
        }
        let trailing = CONTEXT_LINES
            .min(old_lines.len() - (last.old_start + last.old_len))
            .min(new_lines.len() - (last.new_start + last.new_len));
        for _ in 0..trailing {
            push_line(&mut body, LineKind::Context, old_lines[old_index]);
            old_index += 1;
            new_index += 1;
        }

        out.push_str(&hunk_header(
            old_start,
            old_index - old_start,
            new_start,
            new_index - new_start,
        ));
        out.push_str(&body);
    }
    out
}

fn push_line(out: &mut String, kind: LineKind, line: &str) {
    out.push(match kind {
        LineKind::Context => ' ',
        LineKind::Removed => '-',
        LineKind::Added => '+',
    });
    out.push_str(line);
    if !line.ends_with('\n') {
        out.push('\n');
        out.push_str("\\ No newline at end of file\n");
    }
}

fn hunk_header(old_start: usize, old_len: usize, new_start: usize, new_len: usize) -> String {
    format!(
        "@@ -{} +{} @@\n",
        format_range(old_start, old_len),
        format_range(new_start, new_len)
    )
}

fn format_range(start: usize, len: usize) -> String {
    if len == 0 {
        // An empty side shows the zero-based index of the line before the change.
        return format!("{start},0");
    }
    let display_start = start + 1;
    if len == 1 {
        format!("{display_start}")
    } else {
        format!("{display_start},{len}")
    }
}

/// Computes the changed line runs between `old` and `new`.
///
/// Common prefix and suffix lines are trimmed first, then a longest-common-subsequence pass
/// derives the edit script (minimal runs). Files whose remaining product exceeds
/// [`MAX_DIFF_CELLS`] fall back to a single coarse replacement block, which stays exact and
/// applies cleanly even though it is not minimal.
fn change_blocks(old: &[&str], new: &[&str]) -> Vec<ChangeBlock> {
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];
    if old_middle.is_empty() && new_middle.is_empty() {
        return Vec::new();
    }
    if old_middle.len().saturating_mul(new_middle.len()) > MAX_DIFF_CELLS {
        return vec![ChangeBlock {
            old_start: prefix,
            old_len: old_middle.len(),
            new_start: prefix,
            new_len: new_middle.len(),
        }];
    }

    let matches = lcs_matches(old_middle, new_middle);
    let mut blocks = Vec::new();
    let mut old_index = 0;
    let mut new_index = 0;
    for (match_old, match_new) in matches {
        if match_old > old_index || match_new > new_index {
            blocks.push(ChangeBlock {
                old_start: prefix + old_index,
                old_len: match_old - old_index,
                new_start: prefix + new_index,
                new_len: match_new - new_index,
            });
        }
        old_index = match_old + 1;
        new_index = match_new + 1;
    }
    if old_index < old_middle.len() || new_index < new_middle.len() {
        blocks.push(ChangeBlock {
            old_start: prefix + old_index,
            old_len: old_middle.len() - old_index,
            new_start: prefix + new_index,
            new_len: new_middle.len() - new_index,
        });
    }
    blocks
}

/// One longest common subsequence of `old` and `new`, as index pairs.
fn lcs_matches(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let columns = new.len() + 1;
    let mut table = vec![0u32; (old.len() + 1) * columns];
    for old_index in (0..old.len()).rev() {
        for new_index in (0..new.len()).rev() {
            table[old_index * columns + new_index] = if old[old_index] == new[new_index] {
                table[(old_index + 1) * columns + new_index + 1] + 1
            } else {
                table[(old_index + 1) * columns + new_index]
                    .max(table[old_index * columns + new_index + 1])
            };
        }
    }

    let mut matches = Vec::new();
    let mut old_index = 0;
    let mut new_index = 0;
    while old_index < old.len() && new_index < new.len() {
        if old[old_index] == new[new_index] {
            matches.push((old_index, new_index));
            old_index += 1;
            new_index += 1;
        } else if table[(old_index + 1) * columns + new_index]
            >= table[old_index * columns + new_index + 1]
        {
            old_index += 1;
        } else {
            new_index += 1;
        }
    }
    matches
}

/// Splits text into lines that keep their terminator; a final line without `\n` is kept as
/// written so the no-newline marker can be rendered.
fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split_inclusive('\n').collect()
    }
}

/// The git blob object id for `data` (SHA-1 over the `blob <len>\0` header and the bytes).
fn git_blob_oid(data: &[u8]) -> String {
    let mut hasher = sha1::Sha1::new();
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::apply_git_patch;
    use phoenix_apply_patch::{apply_patch, PatchFs};
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Instant;
    use tempfile::tempdir;

    /// Root-relative filesystem used to produce real committed deltas for the tracker.
    struct TempFs {
        root: PathBuf,
    }

    impl PatchFs for TempFs {
        fn read(&self, path: &str) -> Result<Option<String>, String> {
            match std::fs::read_to_string(self.root.join(path)) {
                Ok(contents) => Ok(Some(contents)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        }

        fn write(&self, path: &str, contents: &str) -> Result<(), String> {
            let full = self.root.join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            std::fs::write(full, contents).map_err(|error| error.to_string())
        }

        fn remove(&self, path: &str) -> Result<(), String> {
            std::fs::remove_file(self.root.join(path)).map_err(|error| error.to_string())
        }
    }

    fn seed(root: &Path, name: &str, content: &str) {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn apply_in(root: &Path, patch: &str) -> AppliedPatch {
        apply_patch(
            patch,
            &TempFs {
                root: root.to_path_buf(),
            },
        )
        .expect("patch applies")
    }

    fn blob(content: &str) -> String {
        git_blob_oid(content.as_bytes())
    }

    fn hunks_of(diff: &str) -> String {
        diff.find("@@")
            .map(|index| diff[index..].to_string())
            .expect("diff has hunks")
    }

    /// A patch that rewrites `f.txt` from `old` to `new` line by line.
    fn rewrite_patch(old: &str, new: &str) -> String {
        let mut patch = String::from("*** Begin Patch\n*** Update File: f.txt\n@@\n");
        for line in old.lines() {
            patch.push('-');
            patch.push_str(line);
            patch.push('\n');
        }
        for line in new.lines() {
            patch.push('+');
            patch.push_str(line);
            patch.push('\n');
        }
        patch.push_str("*** End Patch");
        patch
    }

    /// Runs the full tracker on a rewrite of `f.txt` from `old` to `new`.
    fn tracker_rewrite_diff(old: &str, new: &str) -> String {
        let dir = tempdir().unwrap();
        seed(dir.path(), "f.txt", old);
        let delta = apply_in(dir.path(), &rewrite_patch(old, new));
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&delta);
        assert!(tracker.is_valid());
        tracker.unified_diff().expect("diff exists").to_string()
    }

    /// The hunk section of `git diff --no-index` for the same contents.
    fn git_hunks(old: &str, new: &str) -> String {
        let dir = tempdir().unwrap();
        let old_dir = dir.path().join("old");
        let new_dir = dir.path().join("new");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_dir).unwrap();
        std::fs::write(old_dir.join("f.txt"), old).unwrap();
        std::fs::write(new_dir.join("f.txt"), new).unwrap();
        let output = Command::new("git")
            .args([
                "diff",
                "--no-index",
                "--no-color",
                "--",
                "old/f.txt",
                "new/f.txt",
            ])
            .current_dir(dir.path())
            .output()
            .expect("git is required for turn-diff comparison tests");
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        // git appends the closest preceding "function" line to hunk headers; the Codex-style
        // renderer (and this tracker) never emits that heading, so strip it before comparing.
        let normalized: Vec<String> = text
            .lines()
            .map(|line| {
                if line.starts_with("@@") {
                    if let Some(end) = line.rfind(" @@") {
                        return line[..end + 3].to_string();
                    }
                }
                line.to_string()
            })
            .collect();
        hunks_of(&format!("{}\n", normalized.join("\n")))
    }

    #[test]
    fn blob_oid_matches_known_git_answers() {
        assert_eq!(
            git_blob_oid(b""),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            git_blob_oid(b"foo\n"),
            "257cc5642cb1a054f08cc83f2d943e56fd3ebe99"
        );
        assert_eq!(
            git_blob_oid(b"hello world\n"),
            "3b18e512dba79e4c8300dd08aeb37f8e728b8dad"
        );
    }

    #[test]
    fn accumulates_add_then_update_as_single_add() {
        let dir = tempdir().unwrap();
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: a.txt\n+foo\n*** End Patch",
        ));
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Update File: a.txt\n@@\n foo\n+bar\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/a.txt b/a.txt\nnew file mode {REGULAR_FILE_MODE}\nindex {ZERO_OID}..{}\n--- {DEV_NULL}\n+++ b/a.txt\n@@ -0,0 +1,2 @@\n+foo\n+bar\n",
            blob("foo\nbar\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn invalidated_tracker_suppresses_existing_diff() {
        let dir = tempdir().unwrap();
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: a.txt\n+foo\n*** End Patch",
        ));
        tracker.invalidate();
        assert_eq!(tracker.unified_diff(), None);
        assert!(!tracker.is_valid());
    }

    #[test]
    fn accumulates_delete() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "b.txt", "x\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Delete File: b.txt\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/b.txt b/b.txt\ndeleted file mode {REGULAR_FILE_MODE}\nindex {}..{ZERO_OID}\n--- a/b.txt\n+++ {DEV_NULL}\n@@ -1 +0,0 @@\n-x\n",
            blob("x\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn accumulates_move_and_update() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "src.txt", "line\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Update File: src.txt\n*** Move to: dst.txt\n@@\n-line\n+line2\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/src.txt b/dst.txt\nindex {}..{}\n--- a/src.txt\n+++ b/dst.txt\n@@ -1 +1 @@\n-line\n+line2\n",
            blob("line\n"),
            blob("line2\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn pure_rename_yields_no_diff() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "old.txt", "same\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Update File: old.txt\n*** Move to: new.txt\n@@\n same\n*** End Patch",
        ));
        assert_eq!(tracker.unified_diff(), None);
    }

    #[test]
    fn add_over_existing_file_becomes_update() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "dup.txt", "before\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: dup.txt\n+after\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/dup.txt b/dup.txt\nindex {}..{}\n--- a/dup.txt\n+++ b/dup.txt\n@@ -1 +1 @@\n-before\n+after\n",
            blob("before\n"),
            blob("after\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn delete_then_readd_same_path_becomes_update() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "cycle.txt", "before\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Delete File: cycle.txt\n*** End Patch",
        ));
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: cycle.txt\n+after\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/cycle.txt b/cycle.txt\nindex {}..{}\n--- a/cycle.txt\n+++ b/cycle.txt\n@@ -1 +1 @@\n-before\n+after\n",
            blob("before\n"),
            blob("after\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn move_over_existing_destination_without_content_change_deletes_source_only() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "a.txt", "same\n");
        seed(dir.path(), "b.txt", "same\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n same\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/a.txt b/a.txt\ndeleted file mode {REGULAR_FILE_MODE}\nindex {}..{ZERO_OID}\n--- a/a.txt\n+++ {DEV_NULL}\n@@ -1 +0,0 @@\n-same\n",
            blob("same\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn move_over_existing_destination_with_content_change_deletes_source_and_updates_destination() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "a.txt", "from\n");
        seed(dir.path(), "b.txt", "existing\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-from\n+new\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/a.txt b/a.txt\ndeleted file mode {REGULAR_FILE_MODE}\nindex {}..{ZERO_OID}\n--- a/a.txt\n+++ {DEV_NULL}\n@@ -1 +0,0 @@\n-from\ndiff --git a/b.txt b/b.txt\nindex {}..{}\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-existing\n+new\n",
            blob("from\n"),
            blob("existing\n"),
            blob("new\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn preserves_committed_change_order_with_delete_then_move_overwrite() {
        let dir = tempdir().unwrap();
        seed(dir.path(), "a.txt", "from\n");
        seed(dir.path(), "b.txt", "existing\n");
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Delete File: b.txt\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-from\n+new\n*** End Patch",
        ));

        let expected = format!(
            "diff --git a/a.txt b/a.txt\ndeleted file mode {REGULAR_FILE_MODE}\nindex {}..{ZERO_OID}\n--- a/a.txt\n+++ {DEV_NULL}\n@@ -1 +0,0 @@\n-from\ndiff --git a/b.txt b/b.txt\nindex {}..{}\n--- a/b.txt\n+++ b/b.txt\n@@ -1 +1 @@\n-existing\n+new\n",
            blob("from\n"),
            blob("existing\n"),
            blob("new\n")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn reuses_rendered_diffs_for_unchanged_paths() {
        let dir = tempdir().unwrap();
        let mut tracker = TurnDiffTracker::new();

        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: a.txt\n+one\n*** End Patch",
        ));
        assert_eq!(tracker.rendered_diff_count(), 1);

        tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: b.txt\n+two\n*** End Patch",
        ));
        assert_eq!(tracker.rendered_diff_count(), 2);

        let _ = tracker.unified_diff();
        assert_eq!(tracker.rendered_diff_count(), 2);
    }

    #[test]
    fn repeated_updates_only_rerender_the_touched_path() {
        let dir = tempdir().unwrap();
        let mut tracker = TurnDiffTracker::new();
        for patch in [
            "*** Begin Patch\n*** Add File: stable.txt\n+stable\n*** End Patch",
            "*** Begin Patch\n*** Add File: hot.txt\n+value 0\n*** End Patch",
        ] {
            tracker.track_delta(&apply_in(dir.path(), patch));
        }

        for value in 1..=40 {
            tracker.track_delta(&apply_in(
                dir.path(),
                &format!(
                    "*** Begin Patch\n*** Update File: hot.txt\n@@\n-value {}\n+value {value}\n*** End Patch",
                    value - 1
                ),
            ));
        }

        assert_eq!(tracker.rendered_diff_count(), 42);
    }

    #[test]
    fn merged_and_split_hunks_match_git() {
        let base: String = (1..=14).map(|line| format!("line {line:02}\n")).collect();

        let merged = base
            .replace("line 03\n", "changed 03\n")
            .replace("line 06\n", "changed 06\n");
        assert_eq!(
            hunks_of(&tracker_rewrite_diff(&base, &merged)),
            git_hunks(&base, &merged)
        );

        let split = base
            .replace("line 02\n", "changed 02\n")
            .replace("line 11\n", "changed 11\n");
        assert_eq!(
            hunks_of(&tracker_rewrite_diff(&base, &split)),
            git_hunks(&base, &split)
        );

        let inserted = base.replace("line 07\n", "line 07\ninserted\n");
        assert_eq!(
            hunks_of(&tracker_rewrite_diff(&base, &inserted)),
            git_hunks(&base, &inserted)
        );

        let removed = base.replace("line 09\n", "").replace("line 10\n", "");
        assert_eq!(
            hunks_of(&tracker_rewrite_diff(&base, &removed)),
            git_hunks(&base, &removed)
        );

        let rewritten: String = (1..=14).map(|line| format!("other {line:02}\n")).collect();
        assert_eq!(
            hunks_of(&tracker_rewrite_diff(&base, &rewritten)),
            git_hunks(&base, &rewritten)
        );
    }

    #[test]
    fn no_trailing_newline_markers_match_git() {
        let old = "alpha\nbeta";
        let new = "alpha\ngamma";
        let delta = AppliedPatch {
            changes: vec![AppliedChange::Update {
                path: "f.txt".to_string(),
                move_to: None,
                old_content: old.to_string(),
                new_content: new.to_string(),
                overwritten_move: None,
            }],
            modified: vec!["f.txt".to_string()],
            exact: true,
            ..Default::default()
        };
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&delta);
        let diff = tracker.unified_diff().expect("diff exists");
        assert_eq!(hunks_of(diff), git_hunks(old, new));
    }

    #[test]
    fn adding_an_empty_file_has_no_hunks() {
        let delta = AppliedPatch {
            changes: vec![AppliedChange::Add {
                path: "empty.txt".to_string(),
                content: String::new(),
                overwritten: None,
            }],
            added: vec!["empty.txt".to_string()],
            exact: true,
            ..Default::default()
        };
        let mut tracker = TurnDiffTracker::new();
        tracker.track_delta(&delta);
        let expected = format!(
            "diff --git a/empty.txt b/empty.txt\nnew file mode {REGULAR_FILE_MODE}\nindex {ZERO_OID}..{}\n",
            git_blob_oid(b"")
        );
        assert_eq!(tracker.unified_diff(), Some(expected.as_str()));
    }

    #[test]
    fn first_delta_publishes_and_inexact_delta_after_a_diff_publishes_invalidation() {
        let dir = tempdir().unwrap();
        let mut tracker = TurnDiffTracker::new();
        let published = tracker.track_delta(&apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: a.txt\n+foo\n*** End Patch",
        ));
        assert!(
            published
                .as_deref()
                .is_some_and(|diff| diff.contains("diff --git a/a.txt b/a.txt")),
            "first tracked delta publishes the new diff"
        );

        let mut inexact = apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: b.txt\n+bar\n*** End Patch",
        );
        inexact.exact = false;
        assert_eq!(tracker.track_delta(&inexact), Some(String::new()));
        assert!(tracker.unified_diff().is_none());
        assert!(!tracker.is_valid());

        let later = apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: c.txt\n+baz\n*** End Patch",
        );
        assert_eq!(tracker.track_delta(&later), None);
    }

    #[test]
    fn first_inexact_delta_publishes_nothing() {
        let dir = tempdir().unwrap();
        let mut inexact = apply_in(
            dir.path(),
            "*** Begin Patch\n*** Add File: a.txt\n+foo\n*** End Patch",
        );
        inexact.exact = false;
        let mut tracker = TurnDiffTracker::new();
        assert_eq!(tracker.track_delta(&inexact), None);
        assert!(tracker.unified_diff().is_none());
    }

    #[test]
    fn large_rewrite_renders_promptly_and_applies_exactly() {
        let dir = tempdir().unwrap();
        assert!(Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(dir.path())
            .status()
            .expect("git is required for the large rewrite test")
            .success());
        for args in [
            ["config", "core.autocrlf", "false"],
            ["config", "user.email", "phoenix@example.invalid"],
            ["config", "user.name", "Phoenix Tests"],
        ] {
            assert!(Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .expect("git config")
                .success());
        }

        let old_content: String = (0..48_000)
            .map(|line| format!("old line {line:05}\n"))
            .collect();
        let new_content: String = (0..48_000)
            .map(|line| format!("new line {line:05}\n"))
            .collect();
        let path = dir.path().join("large.txt");
        std::fs::write(&path, &old_content).unwrap();
        assert!(Command::new("git")
            .args(["add", "large.txt"])
            .current_dir(dir.path())
            .status()
            .expect("git add")
            .success());

        let started = Instant::now();
        let diff = render_diff(
            "large.txt",
            Some(&old_content),
            "large.txt",
            Some(&new_content),
        )
        .expect("complete rewrite renders a diff");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "large rewrite took {:?}",
            started.elapsed()
        );

        let result = apply_git_patch(dir.path(), &diff).expect("run git apply");
        assert_eq!(result.exit_code, 0, "{}", result.stderr);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new_content);
    }
}
