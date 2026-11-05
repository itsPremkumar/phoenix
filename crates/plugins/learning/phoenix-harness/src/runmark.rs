//! Trial identity: was this rollout finished, and by this configuration?
//!
//! Completion is recorded explicitly by the code that observed the run return; the presence of
//! an output directory is not enough. The marker also fingerprints the harness that produced
//! the rollout, so a rollout from a different configuration is never reused as if it were one
//! of ours.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The marker file written beside a finished rollout's artefacts.
pub const MARK: &str = ".adapt_complete";

/// The marker schema version. A marker with a different version is not reusable.
pub const VERSION: u32 = 1;

/// The recorded completion of one rollout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mark {
    /// The marker schema version.
    pub version: u32,
    /// The run id the marker was written for.
    pub run_id: String,
    /// When the run finished, as a unix timestamp.
    pub at: f64,
    /// The fingerprint of the harness that produced the rollout.
    pub harness: String,
    /// Anything the adapter recorded alongside the completion.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub extra: serde_json::Value,
}

/// The fingerprint of the harness that produced a rollout; `None` means a base rollout on the
/// inherited harness, which digests to the shared value `base`.
pub fn harness_identity(harness_dir: Option<&Path>) -> String {
    match harness_dir {
        None => "base".to_string(),
        Some(dir) if !dir.is_dir() => "absent".to_string(),
        Some(dir) => crate::report::harness_fingerprint(dir),
    }
}

/// Record that `run_id` finished at `where`. Call only after the runner returned normally.
///
/// The write is atomic: a partial marker must never look like a completion.
pub fn mark_complete(
    where_: &Path,
    run_id: &str,
    harness_dir: Option<&Path>,
    extra: Option<serde_json::Value>,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(where_)?;
    let payload = Mark {
        version: VERSION,
        run_id: run_id.to_string(),
        at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|since| since.as_secs_f64())
            .unwrap_or_default(),
        harness: harness_identity(harness_dir),
        extra: extra.unwrap_or(serde_json::Value::Null),
    };
    let mut temporary = tempfile_name(where_);
    {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(
            serde_json::to_string_pretty(&payload)
                .unwrap_or_default()
                .as_bytes(),
        )?;
        file.flush()?;
    }
    let final_ = where_.join(MARK);
    std::fs::rename(&temporary, &final_)?;
    Ok(final_)
}

fn tempfile_name(where_: &Path) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.subsec_nanos())
        .unwrap_or(0);
    where_.join(format!("{MARK}.{unique}.tmp"))
}

/// The recorded completion of the rollout at `where`, when there is one.
pub fn read_mark(where_: &Path) -> Option<Mark> {
    let body = std::fs::read_to_string(where_.join(MARK)).ok()?;
    serde_json::from_str(&body).ok()
}

/// Whether the artefacts at `where` may be reused: a current marker naming the same harness.
///
/// `harness_dir = None` checks against the shared base identity, because that is what the
/// caller believes produced the run.
pub fn is_complete(where_: &Path, harness_dir: Option<&Path>) -> bool {
    let Some(mark) = read_mark(where_) else {
        return false;
    };
    if mark.version != VERSION {
        return false;
    }
    mark.harness == harness_identity(harness_dir)
}

/// A sentence for a log line explaining why `where` is or is not reusable.
pub fn why_not(where_: &Path, harness_dir: Option<&Path>) -> String {
    let Some(mark) = read_mark(where_) else {
        return format!("no {MARK} -- never finished, or finished before completion was recorded");
    };
    if mark.version != VERSION {
        return format!("marker version {} != {VERSION}", mark.version);
    }
    let want = harness_identity(harness_dir);
    if mark.harness != want {
        return format!(
            "harness fingerprint {} != {want} -- produced by a different configuration",
            mark.harness
        );
    }
    "reusable".to_string()
}

/// Whether a path is a harness byproduct that must not change its identity.
pub fn is_byproduct(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str() == "__pycache__")
        || path.extension().map(|ext| ext == "pyc").unwrap_or(false)
        || path
            .file_name()
            .map(|name| name == std::ffi::OsStr::new(".DS_Store"))
            .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_completion_is_reusable_and_a_tampered_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let run_dir = dir.path().join("run");
        std::fs::create_dir_all(&run_dir).unwrap();
        std::fs::write(run_dir.join("deliverable.md"), "body").unwrap();

        assert!(!is_complete(&run_dir, None));
        mark_complete(&run_dir, "ns/task/base1", None, None).unwrap();
        assert!(is_complete(&run_dir, None));
        assert_eq!(why_not(&run_dir, None), "reusable");

        // A different configuration's fingerprint is not this marker's fingerprint.
        let other = dir.path().join("other-harness");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("systemprompt.md"), "different").unwrap();
        assert!(!is_complete(&run_dir, Some(&other)));
        assert!(why_not(&run_dir, Some(&other)).contains("different configuration"));
    }

    #[test]
    fn a_partial_marker_is_never_written() {
        let dir = tempfile::tempdir().unwrap();
        // The temporary file is renamed into place; nothing partial is left readable.
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(entries.is_empty());
        mark_complete(dir.path(), "run", None, None).unwrap();
        let entries: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec![MARK.to_string()]);
    }

    #[test]
    fn a_base_rollout_and_a_harnessed_rollout_have_different_identities() {
        assert_eq!(harness_identity(None), "base");
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            harness_identity(Some(&dir.path().join("missing"))),
            "absent"
        );
        std::fs::write(dir.path().join("guardrails.md"), "rule").unwrap();
        assert_ne!(harness_identity(Some(dir.path())), "base");
        assert!(is_byproduct(&dir.path().join("notes.pyc")));
        assert!(is_byproduct(&dir.path().join("__pycache__/x.pyc")));
        assert!(!is_byproduct(&dir.path().join("systemprompt.md")));
    }
}
