//! The decision cache inside the tool registry.
//!
//! A cached answer is only safe when re-deriving it would produce the same result, so
//! the cache only holds the calls that are both **deterministic** and **side-effect
//! free**, and each entry carries a **fingerprint** of the inputs it depends on.
//!
//! Only two of Phoenix's tools qualify:
//!
//! * `fs_read` — the fingerprint is the file's size and modification time.
//! * `fs_list_dir` — the fingerprint is the directory's modification time.
//!
//! The other read-only tools are deliberately excluded. `fs_find` and `fs_grep` walk the
//! whole tree, and a tree's *root* modification time does not change when a file deeper
//! in it changes, so a cheap fingerprint would be a lie. `code_index` depends on the
//! sources. A cache that returns a stale answer is worse than no cache at all.
//!
//! # The approval flow is not bypassed
//!
//! The cache sits **after** the policy decision and the approval decision. A call that
//! needed an approval still needs one, whether or not its answer happens to be cached.
//! The registry's `invoke` path runs the policy and the approval before the body, and
//! the cache is consulted inside the body dispatch.

use std::sync::{Arc, Mutex};

use crate::{DecisionCache, DecisionKey, DecisionMode, Lookup};
use phoenix_core::ToolOutput;

/// The tools whose answers may be reused.
pub fn is_cacheable(tool: &str) -> bool {
    matches!(tool, "fs_read" | "fs_list_dir")
}

/// The fingerprint of a call's inputs.
///
/// A fingerprint that cannot be computed is `None`, and a call with no fingerprint is
/// never cached: an unfingerprintable call is an uncacheable one.
pub fn fingerprint(tool: &str, path: &std::path::Path) -> Option<String> {
    if !is_cacheable(tool) {
        return None;
    }
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()
        .and_then(|value| value.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_nanos())
        .unwrap_or_default();
    Some(format!("{}:{modified}", metadata.len()))
}

/// The decision cache shared by every clone of a registry.
pub type SharedCache = Arc<Mutex<DecisionCache>>;

/// Look a call up and, on a miss, run the work and record the result.
///
/// The function is only reached for a cacheable tool whose fingerprint is known.
pub async fn resolve<F, Fut>(
    cache: &SharedCache,
    tool: &str,
    arguments: &serde_json::Value,
    fingerprint: &str,
    work: F,
) -> ToolOutput
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ToolOutput>,
{
    let key = DecisionKey::derive(tool, arguments, fingerprint);
    // The lock is never held across the await: the work runs without it, and the
    // result is recorded afterwards.
    let served = {
        let mut guard = match cache.lock() {
            Ok(guard) => guard,
            // A poisoned lock must not stop the tool. The work still runs; the cache is
            // simply skipped for this call.
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.lookup(&key) {
            Lookup::Serve(decision) => Some(decision.to_output()),
            // In shadow mode the work is still done: that is the point of shadow mode.
            Lookup::ShadowHit(_) => None,
            Lookup::Miss => None,
        }
    };
    if let Some(output) = served {
        return output;
    }
    let output = work().await;
    {
        let mut guard = match cache.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.store(key, &output.content, output.is_error, 0);
    }
    output
}

/// Build a cache with the given mode.
pub fn new_cache(mode: DecisionMode) -> SharedCache {
    Arc::new(Mutex::new(DecisionCache::new(
        mode,
        crate::DEFAULT_CAPACITY,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_two_file_reads_are_cacheable() {
        assert!(is_cacheable("fs_read"));
        assert!(is_cacheable("fs_list_dir"));
        assert!(!is_cacheable("fs_write"));
        assert!(!is_cacheable("shell_exec"));
        assert!(!is_cacheable("fs_grep"));
        assert!(!is_cacheable("fs_find"));
    }

    #[test]
    fn a_missing_file_has_no_fingerprint() {
        let path = std::path::Path::new("this-file-does-not-exist-12345");
        assert!(fingerprint("fs_read", path).is_none());
    }

    #[test]
    fn a_file_has_a_fingerprint_that_changes_with_its_size() {
        let dir = std::env::temp_dir().join(format!(
            "phoenix-decision-fingerprint-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "one").unwrap();
        let first = fingerprint("fs_read", &path).expect("fingerprint");
        std::fs::write(&path, "one two three").unwrap();
        let second = fingerprint("fs_read", &path).expect("fingerprint");
        assert_ne!(first, second);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_cache_serves_a_repeated_read_in_live_mode() {
        let cache = new_cache(DecisionMode::Live);
        let arguments = json!({"path": "a.txt"});
        let output = resolve(&cache, "fs_read", &arguments, "fp", || async {
            ToolOutput::ok("the contents")
        })
        .await;
        assert_eq!(output.content, "the contents");
        let second = resolve(&cache, "fs_read", &arguments, "fp", || async {
            panic!("the work must not run again")
        })
        .await;
        assert_eq!(second.content, "the contents");
    }

    #[tokio::test]
    async fn the_cache_does_the_work_again_in_shadow_mode() {
        let cache = new_cache(DecisionMode::Shadow);
        let arguments = json!({"path": "a.txt"});
        resolve(&cache, "fs_read", &arguments, "fp", || async {
            ToolOutput::ok("first")
        })
        .await;
        let second = resolve(&cache, "fs_read", &arguments, "fp", || async {
            ToolOutput::ok("second")
        })
        .await;
        assert_eq!(second.content, "second");
    }

    #[tokio::test]
    async fn a_different_fingerprint_is_a_miss() {
        let cache = new_cache(DecisionMode::Live);
        let arguments = json!({"path": "a.txt"});
        resolve(&cache, "fs_read", &arguments, "fp-1", || async {
            ToolOutput::ok("first")
        })
        .await;
        let second = resolve(&cache, "fs_read", &arguments, "fp-2", || async {
            ToolOutput::ok("second")
        })
        .await;
        assert_eq!(second.content, "second");
    }
}
