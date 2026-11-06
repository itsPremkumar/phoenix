//! Poll-based filesystem work source, with an injectable snapshotter and no
//! watcher dependency. Snapshots/cursors contain fingerprints and metadata,
//! never file contents. A first poll establishes a baseline; complete diffs
//! are bounded and only a successful round advances the cursor.
//!
//! A cursor generation distinguishes repeated A -> B -> A -> B changes while
//! keeping retries of one diff deterministic. Changed configuration resets
//! the baseline rather than inventing deletions outside the new scope.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::gate::Addressing;
use crate::ids;
use crate::mandate::{Capabilities, PathSpec};
use crate::sources::{
    EnvVar, PollCtx, PollResult, ScopeRule, SourceCfg, SourcePolicyPart, ThreadKey, Trigger, Trust,
    WorkSource,
};
use crate::tools::enforce::{glob_matches, CapabilityGuard};

const MAX_FILES: usize = 2_048;
const MAX_CHANGES: usize = 256;
const MAX_TEXT_CHARS: usize = 4_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSnapshot {
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified_ms: i64,
}

pub type FsSnapshot = BTreeMap<String, FileSnapshot>;

#[async_trait::async_trait]
pub trait FsSnapshotter: Send + Sync {
    /// Keys must be workdir-relative `/` paths, never absolute paths or
    /// traversal. A snapshot is complete; returning a truncated map would
    /// fabricate deletions and is not allowed.
    async fn snapshot(&self) -> Result<FsSnapshot, String>;
}

/// A real local metadata snapshotter over one approved root. The caller
/// chooses the root; this adapter cannot broaden it through source config.
/// Symlinks/reparse links are not followed. File content is never read.
pub struct LocalFsSnapshotter {
    root: PathBuf,
}

impl LocalFsSnapshotter {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn read_snapshot(root: &Path) -> Result<FsSnapshot, String> {
        let root = root
            .canonicalize()
            .map_err(|_| "filesystem watch root is unavailable".to_string())?;
        if !root.is_dir() {
            return Err("filesystem watch root must be a directory".into());
        }
        let mut pending = vec![root.clone()];
        let mut files = FsSnapshot::new();
        let mut entries = 0usize;
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory)
                .map_err(|_| "filesystem directory read failed".to_string())?
            {
                let entry = entry.map_err(|_| "filesystem entry read failed".to_string())?;
                entries += 1;
                if entries > MAX_FILES * 4 {
                    return Err("filesystem scan exceeds its entry bound".into());
                }
                let path = entry.path();
                let metadata = std::fs::symlink_metadata(&path)
                    .map_err(|_| "filesystem metadata read failed".to_string())?;
                if metadata.file_type().is_symlink() {
                    continue;
                }
                // Resolve each entry again before descending; do not traverse
                // outside the chosen root even if a parent was replaced.
                let resolved = path
                    .canonicalize()
                    .map_err(|_| "filesystem entry disappeared during snapshot".to_string())?;
                if !resolved.starts_with(&root) {
                    return Err("filesystem entry escaped the watch root".into());
                }
                if metadata.is_dir() {
                    // Repository internals hold credentials, locks, and
                    // high-churn metadata; they are not engineering inputs.
                    if entry.file_name() != ".git" {
                        pending.push(resolved);
                    }
                } else if metadata.is_file() {
                    if files.len() == MAX_FILES {
                        return Err("filesystem snapshot exceeds 2048 files".into());
                    }
                    let relative = path
                        .strip_prefix(&root)
                        .map_err(|_| "filesystem path escaped root".to_string())?;
                    let name = relative
                        .to_str()
                        .ok_or_else(|| "filesystem path is not UTF-8".to_string())?
                        .replace('\\', "/");
                    let modified_ms = metadata
                        .modified()
                        .ok()
                        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                        .and_then(|d| i64::try_from(d.as_millis()).ok())
                        .unwrap_or(0);
                    let fingerprint = ids::key(&[
                        "fs-metadata",
                        &metadata.len().to_string(),
                        &modified_ms.to_string(),
                    ]);
                    files.insert(
                        name,
                        FileSnapshot {
                            fingerprint,
                            size: metadata.len(),
                            modified_ms,
                        },
                    );
                }
            }
        }
        Ok(files)
    }
}

#[async_trait::async_trait]
impl FsSnapshotter for LocalFsSnapshotter {
    async fn snapshot(&self) -> Result<FsSnapshot, String> {
        let root = self.root.clone();
        tokio::task::spawn_blocking(move || Self::read_snapshot(&root))
            .await
            .map_err(|_| "filesystem snapshot task failed".to_string())?
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsWatchSourceCfg {
    #[serde(default = "default_paths")]
    pub paths: Vec<String>,
    /// Operator-written request carried on every change; event text cannot
    /// override it or manufacture a human grant.
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}
fn default_paths() -> Vec<String> {
    vec!["**".into()]
}
fn default_enabled() -> bool {
    true
}
impl Default for FsWatchSourceCfg {
    fn default() -> Self {
        Self {
            paths: default_paths(),
            prompt: String::new(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct FsCursor {
    #[serde(default)]
    version: u8,
    #[serde(default)]
    config_key: String,
    #[serde(default)]
    generation: u64,
    #[serde(default)]
    snapshot: FsSnapshot,
}

pub struct FsWatchSource {
    id: String,
    cfg: FsWatchSourceCfg,
    snapshotter: Arc<dyn FsSnapshotter>,
    config_key: String,
}

impl FsWatchSource {
    /// Include a host-selected snapshot root in the cursor identity. Changing
    /// roots establishes a new baseline, not false deletions in the old root.
    pub fn with_snapshot_identity(mut self, identity: &str) -> Self {
        self.config_key = ids::key(&["fs-watch-root", &self.config_key, identity]);
        self
    }

    pub fn new(
        id: impl Into<String>,
        snapshotter: Arc<dyn FsSnapshotter>,
        cfg: FsWatchSourceCfg,
    ) -> Result<Self, String> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err("filesystem source id is required".into());
        }
        if cfg.prompt.trim().is_empty() || cfg.prompt.chars().count() > MAX_TEXT_CHARS - 1_000 {
            return Err("filesystem prompt must contain 1..=3000 characters".into());
        }
        if cfg.paths.is_empty() || cfg.paths.iter().any(|p| !valid_glob(p)) {
            return Err("filesystem watch requires relative, traversal-free path globs".into());
        }
        let mut paths = cfg.paths.clone();
        paths.sort();
        paths.dedup();
        let config_key = ids::key(&["fs-watch-config", &id, &paths.join("\n"), &cfg.prompt]);
        Ok(Self {
            id,
            cfg,
            snapshotter,
            config_key,
        })
    }

    pub async fn poll_at(&self, cx: &PollCtx, now_ms: i64) -> PollResult {
        match self.poll_inner(cx, now_ms).await {
            Ok(result) => result,
            Err(error) => PollResult {
                poll_error: Some(error),
                ..PollResult::default()
            },
        }
    }

    async fn poll_inner(&self, cx: &PollCtx, now_ms: i64) -> Result<PollResult, String> {
        if !self.cfg.enabled {
            return Ok(PollResult::default());
        }
        let old = cx
            .cursor
            .as_deref()
            .map(serde_json::from_str::<FsCursor>)
            .transpose()
            .map_err(|_| "invalid filesystem cursor".to_string())?;
        if old.as_ref().is_some_and(|c| c.version != 1) {
            return Err("unsupported filesystem cursor version".into());
        }
        if old.as_ref().is_some_and(|c| c.snapshot.len() > MAX_FILES) {
            return Err("filesystem cursor exceeds its bound".into());
        }
        let raw = self
            .snapshotter
            .snapshot()
            .await
            .map_err(|_| "filesystem snapshot failed".to_string())?;
        if raw.len() > MAX_FILES {
            return Err("filesystem snapshot exceeds 2048 files".into());
        }
        let path_guard = CapabilityGuard::new(Capabilities {
            fs: vec![PathSpec {
                glob: "**".into(),
                write: false,
            }],
            ..Capabilities::default()
        });
        if raw.keys().any(|p| {
            p.len() > 256
                || p.contains('\\')
                || p.chars().any(char::is_control)
                || path_guard.check_path(p, false).is_err()
        }) {
            return Err("filesystem snapshot contains an invalid relative path".into());
        }
        let snapshot: FsSnapshot = raw
            .into_iter()
            .filter(|(path, _)| {
                let segments: Vec<_> = path.split('/').collect();
                self.cfg
                    .paths
                    .iter()
                    .any(|glob| glob_matches(glob, &segments))
            })
            .collect();
        let mut generation = old.as_ref().map(|c| c.generation).unwrap_or(0);
        let mut triggers = Vec::new();
        if let Some(old) = old.filter(|c| c.config_key == self.config_key) {
            let mut paths: Vec<_> = old
                .snapshot
                .keys()
                .chain(snapshot.keys())
                .cloned()
                .collect();
            paths.sort();
            paths.dedup();
            let changes: Vec<_> = paths
                .iter()
                .filter(|path| old.snapshot.get(*path) != snapshot.get(*path))
                .collect();
            if changes.len() > MAX_CHANGES {
                return Err("filesystem diff exceeds 256 changes; cursor retained".into());
            }
            if !changes.is_empty() {
                generation = generation
                    .checked_add(1)
                    .ok_or_else(|| "filesystem generation exhausted".to_string())?;
            }
            for path in changes {
                let before = old.snapshot.get(path);
                let after = snapshot.get(path);
                let kind = match (before, after) {
                    (None, Some(_)) => "created",
                    (Some(_), None) => "deleted",
                    _ => "modified",
                };
                let native_id = ids::key(&[
                    "fs-change",
                    &self.id,
                    path,
                    kind,
                    &generation.to_string(),
                    &serde_json::to_string(&before).map_err(|e| e.to_string())?,
                    &serde_json::to_string(&after).map_err(|e| e.to_string())?,
                ]);
                let text = format!("{}\nFile {path:?} was {kind}.", self.cfg.prompt);
                triggers.push(Trigger { id: ids::key(&["fs-watch", &self.id, &native_id]), source_id: self.id.clone(),
                    kind: "fs_watch".into(), actor: "fs-watch".into(), actor_is_bot: true,
                    addressed: Addressing::None, text, at: now_ms, thread_key: ThreadKey(format!("fs-watch:{}", self.id)),
                    native_id, trust: Trust::Machine, meta: json!({"path":path, "change":kind,
                        "before":before, "after":after, "generation":generation, "user_prompt":self.cfg.prompt}) });
            }
        }
        let cursor = FsCursor {
            version: 1,
            config_key: self.config_key.clone(),
            generation,
            snapshot,
        };
        Ok(PollResult {
            triggers,
            next_cursor: Some(serde_json::to_string(&cursor).map_err(|e| e.to_string())?),
            poll_error: None,
        })
    }
}

fn valid_glob(glob: &str) -> bool {
    !glob.is_empty()
        && !glob.starts_with('/')
        && !glob.contains(['\\', ':'])
        && !glob.chars().any(char::is_control)
        && !glob
            .split('/')
            .any(|s| s == ".." || s == "." || s.is_empty())
}

#[async_trait::async_trait]
impl WorkSource for FsWatchSource {
    fn id(&self) -> &str {
        &self.id
    }
    fn scope(&self, cfg: &SourceCfg) -> ScopeRule {
        let listened = serde_json::from_value::<FsWatchSourceCfg>(cfg.clone())
            .map(|c| {
                c.enabled
                    && !c.prompt.trim().is_empty()
                    && !c.paths.is_empty()
                    && c.paths.iter().all(|p| valid_glob(p))
            })
            .unwrap_or(false);
        ScopeRule {
            row: "fs_watch".into(),
            observes_all: true,
            listened: self.cfg.enabled && listened,
        }
    }
    async fn poll(&self, cx: &PollCtx) -> PollResult {
        self.poll_at(cx, chrono::Utc::now().timestamp_millis())
            .await
    }
    fn thread_of(&self, _: &Trigger) -> ThreadKey {
        ThreadKey(format!("fs-watch:{}", self.id))
    }
    fn policy_part(&self) -> Option<SourcePolicyPart> {
        Some(SourcePolicyPart {
            bots: vec!["fs-watch".into()],
            ..SourcePolicyPart::default()
        })
    }
    fn environment(&self) -> Vec<EnvVar> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    struct FakeSnapshotter {
        current: Mutex<Result<FsSnapshot, String>>,
    }
    #[async_trait::async_trait]
    impl FsSnapshotter for FakeSnapshotter {
        async fn snapshot(&self) -> Result<FsSnapshot, String> {
            self.current.lock().unwrap().clone()
        }
    }
    fn map(items: &[(&str, &str)]) -> FsSnapshot {
        items
            .iter()
            .map(|(p, f)| {
                (
                    p.to_string(),
                    FileSnapshot {
                        fingerprint: f.to_string(),
                        ..FileSnapshot::default()
                    },
                )
            })
            .collect()
    }
    fn fixture(items: &[(&str, &str)]) -> (FsWatchSource, Arc<FakeSnapshotter>) {
        let snapshotter = Arc::new(FakeSnapshotter {
            current: Mutex::new(Ok(map(items))),
        });
        let source = FsWatchSource::new(
            "repo",
            snapshotter.clone(),
            FsWatchSourceCfg {
                prompt: "Follow the user's test-only request. No deployment.".into(),
                ..FsWatchSourceCfg::default()
            },
        )
        .unwrap();
        (source, snapshotter)
    }
    async fn baseline(source: &FsWatchSource) -> PollCtx {
        let r = source.poll_at(&PollCtx::default(), 10).await;
        assert!(r.triggers.is_empty());
        assert!(r.poll_error.is_none());
        PollCtx {
            cursor: r.next_cursor,
        }
    }
    #[tokio::test]
    async fn first_snapshot_is_a_silent_baseline() {
        let (s, _) = fixture(&[("src/a.rs", "a")]);
        baseline(&s).await;
    }
    #[tokio::test]
    async fn unchanged_snapshot_emits_nothing_and_preserves_generation() {
        let (s, _) = fixture(&[("a", "1")]);
        let cx = baseline(&s).await;
        let r = s.poll_at(&cx, 20).await;
        assert!(r.triggers.is_empty());
        assert_eq!(r.next_cursor, cx.cursor);
    }
    #[tokio::test]
    async fn creates_modifies_and_deletes_are_diffed_in_path_order() {
        let (s, t) = fixture(&[("b", "old"), ("c", "old")]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "new"), ("b", "new")]));
        let r = s.poll_at(&cx, 20).await;
        assert_eq!(r.triggers.len(), 3);
        for (trigger, kind, path) in [
            (0, "created", "a"),
            (1, "modified", "b"),
            (2, "deleted", "c"),
        ] {
            assert_eq!(r.triggers[trigger].meta["change"], kind);
            assert_eq!(r.triggers[trigger].meta["path"], path);
        }
    }
    #[tokio::test]
    async fn machine_trust_and_original_user_prompt_are_preserved() {
        let (s, t) = fixture(&[]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "new")]));
        let r = s.poll_at(&cx, 20).await;
        let trigger = &r.triggers[0];
        assert!(trigger.actor_is_bot);
        assert_eq!(trigger.trust, Trust::Machine);
        assert_eq!(trigger.addressed, Addressing::None);
        assert!(trigger.text.starts_with(&s.cfg.prompt));
        assert_eq!(trigger.meta["user_prompt"], s.cfg.prompt);
    }
    #[tokio::test]
    async fn retries_have_stable_ids_independent_of_the_poll_clock() {
        let (s, t) = fixture(&[]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "new")]));
        assert_eq!(
            s.poll_at(&cx, 20).await.triggers[0].id,
            s.poll_at(&cx, 30).await.triggers[0].id
        );
    }
    #[tokio::test]
    async fn committed_cursor_suppresses_duplicate_delivery_after_restart() {
        let (s, t) = fixture(&[]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "new")]));
        let r = s.poll_at(&cx, 20).await;
        let restarted = FsWatchSource::new("repo", t, s.cfg.clone()).unwrap();
        assert!(restarted
            .poll_at(
                &PollCtx {
                    cursor: r.next_cursor
                },
                30
            )
            .await
            .triggers
            .is_empty());
    }
    #[tokio::test]
    async fn recurring_changes_get_new_ids_not_lost_as_duplicates() {
        let (s, t) = fixture(&[("a", "1")]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "2")]));
        let first = s.poll_at(&cx, 20).await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "1")]));
        let second = s
            .poll_at(
                &PollCtx {
                    cursor: first.next_cursor,
                },
                30,
            )
            .await;
        *t.current.lock().unwrap() = Ok(map(&[("a", "2")]));
        let third = s
            .poll_at(
                &PollCtx {
                    cursor: second.next_cursor,
                },
                40,
            )
            .await;
        assert_ne!(first.triggers[0].id, third.triggers[0].id);
    }
    #[tokio::test]
    async fn glob_filtering_is_segment_aware() {
        let (mut s, t) = fixture(&[]);
        s.cfg.paths = vec!["src/*.rs".into()];
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Ok(map(&[
            ("src/a.rs", "1"),
            ("src/nested/a.rs", "1"),
            ("docs/a.md", "1"),
        ]));
        let r = s.poll_at(&cx, 20).await;
        assert_eq!(r.triggers.len(), 1);
        assert_eq!(r.triggers[0].meta["path"], "src/a.rs");
    }
    #[tokio::test]
    async fn snapshot_failure_is_soft_and_retains_cursor() {
        let (s, t) = fixture(&[]);
        let cx = baseline(&s).await;
        *t.current.lock().unwrap() = Err("sensitive upstream path".into());
        let r = s.poll_at(&cx, 20).await;
        assert!(r.triggers.is_empty());
        assert!(r.next_cursor.is_none());
        assert_eq!(r.poll_error.as_deref(), Some("filesystem snapshot failed"));
    }
    #[tokio::test]
    async fn traversal_absolute_and_windows_paths_are_rejected() {
        for path in [
            "../secret",
            "/secret",
            "C:/secret",
            "src\\..\\secret",
            "src/../secret",
            "a\nsecret",
        ] {
            let (s, _) = fixture(&[(path, "1")]);
            let r = s.poll_at(&PollCtx::default(), 10).await;
            assert!(r.poll_error.is_some(), "{path}");
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn cursor_decode_failure_does_not_invent_a_fresh_baseline() {
        let (s, _) = fixture(&[]);
        for raw in ["invalid", "{}", "{\"version\":2}"] {
            let r = s
                .poll_at(
                    &PollCtx {
                        cursor: Some(raw.into()),
                    },
                    10,
                )
                .await;
            assert!(r.poll_error.is_some());
            assert!(r.next_cursor.is_none());
        }
    }
    #[tokio::test]
    async fn changed_configuration_resets_baseline_without_false_deletions() {
        let (s, t) = fixture(&[("a", "1")]);
        let cx = baseline(&s).await;
        let new = FsWatchSource::new(
            "repo",
            t,
            FsWatchSourceCfg {
                paths: vec!["src/**".into()],
                ..s.cfg
            },
        )
        .unwrap();
        assert!(new.poll_at(&cx, 20).await.triggers.is_empty());
    }
    #[tokio::test]
    async fn oversized_snapshot_and_diff_do_not_advance() {
        let (s, t) = fixture(&[]);
        let cx = baseline(&s).await;
        for size in [MAX_CHANGES + 1, MAX_FILES + 1] {
            *t.current.lock().unwrap() = Ok((0..size)
                .map(|i| (format!("f-{i}"), FileSnapshot::default()))
                .collect());
            let r = s.poll_at(&cx, 20).await;
            assert!(r.poll_error.is_some());
            assert!(r.next_cursor.is_none());
            assert!(r.triggers.is_empty());
        }
    }
    #[tokio::test]
    async fn disabled_source_never_takes_a_snapshot() {
        let (mut s, t) = fixture(&[]);
        s.cfg.enabled = false;
        *t.current.lock().unwrap() = Err("no I/O".into());
        assert_eq!(
            s.poll_at(&PollCtx::default(), 10).await,
            PollResult::default()
        );
    }
    #[test]
    fn configuration_is_defaulted_but_invalid_scope_cannot_activate() {
        let cfg: FsWatchSourceCfg = serde_json::from_value(json!({})).unwrap();
        assert_eq!(cfg, FsWatchSourceCfg::default());
        let (s, t) = fixture(&[]);
        assert!(!s.scope(&json!({})).listened);
        for path in ["../x", "C:/x", "/x", "a\\b", "a/./b"] {
            assert!(FsWatchSource::new(
                "x",
                t.clone(),
                FsWatchSourceCfg {
                    paths: vec![path.into()],
                    ..s.cfg.clone()
                }
            )
            .is_err());
        }
    }
    #[tokio::test]
    async fn local_snapshotter_reads_metadata_only_and_excludes_git_internals() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join(".git")).unwrap();
        std::fs::write(root.path().join(".git/config"), "private settings").unwrap();
        std::fs::write(root.path().join("visible.rs"), "three").unwrap();
        let snapshot = LocalFsSnapshotter::new(root.path())
            .snapshot()
            .await
            .unwrap();
        assert_eq!(snapshot.len(), 1);
        assert_eq!(snapshot["visible.rs"].size, 5);
        assert!(!serde_json::to_string(&snapshot).unwrap().contains("three"));
    }
    #[tokio::test]
    async fn missing_local_root_is_an_explicit_error() {
        let root = tempfile::tempdir().unwrap();
        assert!(LocalFsSnapshotter::new(root.path().join("missing"))
            .snapshot()
            .await
            .is_err());
    }
    #[test]
    fn thread_and_policy_have_no_human_authority() {
        let (s, _) = fixture(&[]);
        assert_eq!(s.thread_of(&Trigger::default()).as_str(), "fs-watch:repo");
        assert!(s.policy_part().unwrap().allowed.is_empty());
        assert!(s.environment().is_empty());
    }
}
