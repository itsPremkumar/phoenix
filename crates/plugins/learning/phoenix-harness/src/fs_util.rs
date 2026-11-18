//! Shared filesystem helpers for the harness's workspace operations.

use crate::error::Result;
use std::path::Path;

/// Recursively copy every regular file from `src` into `dst`, preserving
/// relative paths. Hidden and empty directories are ignored; entries that
/// cannot be read or stripped of their source prefix are skipped.
pub(crate) fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in walkdir::WalkDir::new(src).sort_by_file_name() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(rel) = entry.path().strip_prefix(src) else {
            continue;
        };
        let target = dst.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(entry.path(), &target)?;
    }
    Ok(())
}
